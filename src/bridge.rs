use crate::cache::MetadataCache;
use crate::config::AppConfig;
use crate::models::{ConnectionState, CoreEvent, Track, UiCommand};
use crate::spotify::api::{PlaylistPageOutcome, SpotifyWebApi};
use crate::spotify::auth;
use crate::spotify::player::{fetch_playlist_via_librespot, NativePlayer};
use async_channel::{Receiver as EventReceiver, Sender as EventSender};
use librespot::core::session::Session;
use reqwest::Client;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::thread;
use std::time::Duration;
use tokio::sync::{
    mpsc::{self, UnboundedReceiver, UnboundedSender},
    Semaphore,
};
use tracing::{error, info, warn};

type SharedCache = Arc<StdMutex<Option<MetadataCache>>>;
const MAX_CACHED_COVER_FILES: usize = 280;

/// Bridge connecting the GPUI main UI thread with the background Tokio runtime.
#[derive(Clone)]
pub struct CoreBridge {
    cmd_tx: UnboundedSender<UiCommand>,
    event_rx: EventReceiver<CoreEvent>,
}

impl CoreBridge {
    pub fn spawn(config: AppConfig) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (event_tx, event_rx) = async_channel::unbounded();

        thread::Builder::new()
            .name("spotiflow-core".to_string())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2) // Keep OS thread count minimal for low RAM/CPU
                    .enable_all()
                    .build()
                    .expect("Failed to start Tokio runtime");

                rt.block_on(run_core_loop(config, cmd_rx, event_tx));
            })
            .expect("Failed to spawn spotiflow-core thread");

        Self { cmd_tx, event_rx }
    }

    pub fn send(&self, cmd: UiCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn events(&self) -> EventReceiver<CoreEvent> {
        self.event_rx.clone()
    }
}

async fn run_core_loop(
    config: AppConfig,
    mut cmd_rx: UnboundedReceiver<UiCommand>,
    event_tx: EventSender<CoreEvent>,
) {
    let cache: SharedCache = Arc::new(StdMutex::new(match MetadataCache::open(&config.db_path()) {
        Ok(c) => Some(c),
        Err(e) => {
            warn!("SQLite cache unavailable: {e}");
            None
        }
    }));

    let cover_http = Client::builder()
        .user_agent("Spotiflow/0.1")
        .build()
        .expect("Failed to build cover HTTP client");
    let cover_sem = Arc::new(Semaphore::new(6));
    let in_flight_covers: Arc<StdMutex<HashSet<String>>> = Arc::new(StdMutex::new(HashSet::new()));

    // Hydrate cached playlists & liked songs immediately for instant 0ms UI startup
    if let Ok(guard) = cache.lock() {
        if let Some(ref c) = *guard {
            if let Ok(playlists) = c.load_playlists() {
                if !playlists.is_empty() {
                    let urls: Vec<String> = playlists
                        .iter()
                        .filter_map(|p| p.cover_url.clone())
                        .collect();
                    spawn_cover_prefetch(
                        urls,
                        config.covers_cache_dir(),
                        cover_http.clone(),
                        cover_sem.clone(),
                        in_flight_covers.clone(),
                        event_tx.clone(),
                    );
                    let _ = event_tx.send(CoreEvent::PlaylistsLoaded(playlists)).await;
                }
            }
            if let Ok(liked) = c.load_tracks("liked") {
                if !liked.is_empty() {
                    let total = liked.len();
                    let _ = event_tx
                        .send(CoreEvent::LikedSongsLoaded {
                            tracks: liked,
                            total,
                        })
                        .await;
                }
            }
        }
    }

    let mut player: Option<NativePlayer> = None;
    let mut web_api: Option<SpotifyWebApi> = None;

    let liked_gen = Arc::new(AtomicU64::new(0));
    let playlist_gen = Arc::new(AtomicU64::new(0));

    // Auto-connect cached librespot credentials if already present
    let creds_file = config.librespot_cache_dir().join("credentials.json");
    if creds_file.exists() {
        match NativePlayer::connect(&config, event_tx.clone()).await {
            Ok(p) => {
                info!("Auto-connected librespot as {}", p.username());
                player = Some(p);
            }
            Err(e) => {
                warn!("Cached librespot auto-connect failed: {e}");
                let _ = event_tx
                    .send(CoreEvent::PlayerConnectionChanged(
                        ConnectionState::Disconnected,
                    ))
                    .await;
            }
        }
    }

    // Auto-connect Web API if client_id + cached/refreshable token exist
    if let Some(ref client_id) = config.client_id {
        match auth::get_or_refresh_token(client_id, &config.web_api_token_path()).await {
            Ok(Some(token)) => {
                let api = SpotifyWebApi::new(token);
                if let Ok(name) = api.current_user_name().await {
                    let _ = event_tx
                        .send(CoreEvent::WebApiConnected { display_name: name })
                        .await;
                    spawn_playlists_refresh(
                        api.clone(),
                        cache.clone(),
                        config.covers_cache_dir(),
                        cover_http.clone(),
                        cover_sem.clone(),
                        in_flight_covers.clone(),
                        event_tx.clone(),
                    );
                    spawn_liked_pagination(
                        api.clone(),
                        cache.clone(),
                        event_tx.clone(),
                        liked_gen.clone(),
                    );
                    web_api = Some(api);
                } else {
                    let _ = event_tx
                        .send(CoreEvent::WebApiAuthRequired { has_client_id: true })
                        .await;
                }
            }
            _ => {
                let _ = event_tx
                    .send(CoreEvent::WebApiAuthRequired { has_client_id: true })
                    .await;
            }
        }
    } else {
        let _ = event_tx
            .send(CoreEvent::WebApiAuthRequired {
                has_client_id: false,
            })
            .await;
    }

    while let Some(cmd) = cmd_rx.recv().await {
        match cmd {
            UiCommand::ConnectPlayer => {
                if let Some(old) = player.take() {
                    old.shutdown();
                }
                match NativePlayer::connect(&config, event_tx.clone()).await {
                    Ok(p) => {
                        let _ = event_tx
                            .send(CoreEvent::StatusMessage(format!(
                                "{} · connected as {}",
                                config.device_name,
                                p.username()
                            )))
                            .await;
                        player = Some(p);
                    }
                    Err(e) => {
                        error!("ConnectPlayer failed: {e}");
                        let _ = event_tx
                            .send(CoreEvent::PlayerConnectionChanged(ConnectionState::Error(
                                e.to_string(),
                            )))
                            .await;
                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                    }
                }
            }

            UiCommand::StopPlayer => {
                if let Some(old) = player.take() {
                    old.shutdown();
                    let _ = event_tx
                        .send(CoreEvent::PlayerConnectionChanged(
                            ConnectionState::Disconnected,
                        ))
                        .await;
                    let _ = event_tx
                        .send(CoreEvent::StatusMessage("Player stopped.".to_string()))
                        .await;
                }
            }

            UiCommand::ConnectWebApi => {
                let Some(ref client_id) = config.client_id else {
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(
                            "SPOTIFY_CLIENT_ID missing in .env (see .env.example).".to_string(),
                        ))
                        .await;
                    continue;
                };

                let _ = event_tx
                    .send(CoreEvent::StatusMessage(
                        "Opening browser for Spotify OAuth PKCE...".to_string(),
                    ))
                    .await;

                match auth::authorize_pkce_interactive(
                    client_id,
                    &config.redirect_uri,
                    &config.web_api_token_path(),
                )
                .await
                {
                    Ok(token) => {
                        let api = SpotifyWebApi::new(token);
                        match api.current_user_name().await {
                            Ok(name) => {
                                let _ = event_tx
                                    .send(CoreEvent::WebApiConnected {
                                        display_name: name.clone(),
                                    })
                                    .await;
                                let _ = event_tx
                                    .send(CoreEvent::StatusMessage(format!(
                                        "Spotify OAuth connected ({name})"
                                    )))
                                    .await;
                                spawn_playlists_refresh(
                                    api.clone(),
                                    cache.clone(),
                                    config.covers_cache_dir(),
                                    cover_http.clone(),
                                    cover_sem.clone(),
                                    in_flight_covers.clone(),
                                    event_tx.clone(),
                                );
                                spawn_liked_pagination(
                                    api.clone(),
                                    cache.clone(),
                                    event_tx.clone(),
                                    liked_gen.clone(),
                                );
                                web_api = Some(api);
                            }
                            Err(e) => {
                                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    }
                    Err(e) => {
                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                    }
                }
            }

            UiCommand::PlayTracks {
                tracks,
                start_index,
                context_uri,
                shuffle,
            } => {
                if let Some(ref p) = player {
                    if let Err(e) = p
                        .play_tracks(tracks, start_index, context_uri, shuffle)
                        .await
                    {
                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                    }
                } else {
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(
                            "Connect built-in player first (:player start or click device pill)."
                                .to_string(),
                        ))
                        .await;
                }
            }

            UiCommand::PlayUri(uri) => {
                if let Some(ref p) = player {
                    if let Err(e) = p.play_uri(&uri) {
                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                    }
                } else {
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(
                            "Connect built-in player first (:player start).".to_string(),
                        ))
                        .await;
                }
            }

            UiCommand::TogglePlayPause => {
                if let Some(ref p) = player {
                    if let Err(e) = p.toggle_play_pause() {
                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                    }
                }
            }

            UiCommand::NextTrack => {
                if let Some(ref p) = player {
                    if let Err(e) = p.next() {
                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                    }
                }
            }

            UiCommand::PrevTrack => {
                if let Some(ref p) = player {
                    if let Err(e) = p.prev() {
                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                    }
                }
            }

            UiCommand::SeekMs(ms) => {
                if let Some(ref p) = player {
                    if let Err(e) = p.seek_ms(ms) {
                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                    }
                }
            }

            UiCommand::SetVolume(vol) => {
                if let Some(ref p) = player {
                    if let Err(e) = p.set_volume(vol).await {
                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                    }
                }
            }

            UiCommand::SetShuffle(shuffle) => {
                if let Some(ref p) = player {
                    if let Err(e) = p.set_shuffle(shuffle).await {
                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                    }
                }
            }

            UiCommand::SetRepeat(mode) => {
                if let Some(ref p) = player {
                    if let Err(e) = p.set_repeat(mode).await {
                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                    }
                }
            }

            UiCommand::QueueSimilar { seed, count } => {
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match api_clone.similar_tracks(&seed, count).await {
                            Ok(tracks) if !tracks.is_empty() => {
                                let _ = tx
                                    .send(CoreEvent::SimilarTracksReady {
                                        seed_name: seed.name,
                                        tracks,
                                    })
                                    .await;
                            }
                            Ok(_) => {
                                let _ = tx
                                    .send(CoreEvent::ErrorMessage(format!(
                                        "No similar tracks found for '{}'",
                                        seed.name
                                    )))
                                    .await;
                            }
                            Err(e) => {
                                let _ = tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    });
                }
            }

            UiCommand::ToggleLikeTrack { uri, save } => {
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match api_clone.set_track_liked(&uri, save).await {
                            Ok(()) => {
                                let _ = tx
                                    .send(CoreEvent::TrackLikeUpdated { uri, liked: save })
                                    .await;
                            }
                            Err(e) => {
                                let _ = tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    });
                }
            }

            UiCommand::LoadLikedSongs => {
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    spawn_liked_pagination(
                        api.clone(),
                        cache.clone(),
                        event_tx.clone(),
                        liked_gen.clone(),
                    );
                }
            }

            UiCommand::LoadRecentTracks => {
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match api_clone.recently_played(50).await {
                            Ok(tracks) => {
                                let _ = tx.send(CoreEvent::RecentTracksLoaded(tracks)).await;
                            }
                            Err(e) => {
                                let _ = tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    });
                }
            }

            UiCommand::LoadTopTracks => {
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match api_clone.top_tracks(50).await {
                            Ok(tracks) => {
                                let _ = tx.send(CoreEvent::TopTracksLoaded(tracks)).await;
                            }
                            Err(e) => {
                                let _ = tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    });
                }
            }

            UiCommand::LoadPlaylists => {
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    spawn_playlists_refresh(
                        api.clone(),
                        cache.clone(),
                        config.covers_cache_dir(),
                        cover_http.clone(),
                        cover_sem.clone(),
                        in_flight_covers.clone(),
                        event_tx.clone(),
                    );
                }
            }

            UiCommand::LoadPlaylistTracks(playlist_id) => {
                let cache_key = format!("playlist:{playlist_id}");
                if let Ok(guard) = cache.lock() {
                    if let Some(ref c) = *guard {
                        if let Ok(cached_tracks) = c.load_tracks(&cache_key) {
                            if !cached_tracks.is_empty() {
                                let total = cached_tracks.len();
                                let _ = event_tx
                                    .send(CoreEvent::PlaylistTracksLoaded {
                                        playlist_id: playlist_id.clone(),
                                        tracks: cached_tracks,
                                        total,
                                    })
                                    .await;
                            }
                        }
                    }
                }

                let session_opt = player.as_ref().map(|p| p.session());
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    spawn_playlist_tracks_pagination(
                        playlist_id,
                        Some(api.clone()),
                        session_opt,
                        cache.clone(),
                        event_tx.clone(),
                        playlist_gen.clone(),
                    );
                } else if session_opt.is_some() {
                    spawn_playlist_tracks_pagination(
                        playlist_id,
                        None,
                        session_opt,
                        cache.clone(),
                        event_tx.clone(),
                        playlist_gen.clone(),
                    );
                }
            }

            UiCommand::Search(query) => {
                let trimmed = query.trim().to_string();
                if trimmed.is_empty() {
                    let _ = event_tx
                        .send(CoreEvent::SearchResultsLoaded {
                            query: String::new(),
                            tracks: Vec::new(),
                        })
                        .await;
                    continue;
                }
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match api_clone.search(&trimmed).await {
                            Ok(tracks) => {
                                let _ = tx
                                    .send(CoreEvent::SearchResultsLoaded {
                                        query: trimmed,
                                        tracks,
                                    })
                                    .await;
                            }
                            Err(e) => {
                                let _ = tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    });
                } else {
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(
                            "Connect Spotify Web API first (⚙ Settings).".to_string(),
                        ))
                        .await;
                }
            }

            UiCommand::PrefetchCovers(urls) => {
                spawn_cover_prefetch(
                    urls,
                    config.covers_cache_dir(),
                    cover_http.clone(),
                    cover_sem.clone(),
                    in_flight_covers.clone(),
                    event_tx.clone(),
                );
            }

            UiCommand::Shutdown => {
                liked_gen.fetch_add(1, Ordering::Relaxed);
                playlist_gen.fetch_add(1, Ordering::Relaxed);
                if let Some(p) = player.take() {
                    p.shutdown();
                }
                break;
            }
        }
    }
}

async fn ensure_fresh_token(config: &AppConfig, api: &mut SpotifyWebApi) {
    if let Some(ref client_id) = config.client_id {
        if let Ok(Some(token)) =
            auth::get_or_refresh_token(client_id, &config.web_api_token_path()).await
        {
            if token != api.token() {
                api.set_token(token);
            }
        }
    }
}

fn spawn_playlists_refresh(
    api: SpotifyWebApi,
    cache: SharedCache,
    covers_dir: PathBuf,
    http: Client,
    sem: Arc<Semaphore>,
    in_flight: Arc<StdMutex<HashSet<String>>>,
    event_tx: EventSender<CoreEvent>,
) {
    tokio::spawn(async move {
        match api.playlists().await {
            Ok(playlists) => {
                if let Ok(mut guard) = cache.lock() {
                    if let Some(ref mut c) = *guard {
                        let _ = c.save_playlists(&playlists);
                    }
                }
                let urls: Vec<String> = playlists
                    .iter()
                    .filter_map(|p| p.cover_url.clone())
                    .collect();
                spawn_cover_prefetch(urls, covers_dir, http, sem, in_flight, event_tx.clone());
                let _ = event_tx.send(CoreEvent::PlaylistsLoaded(playlists)).await;
            }
            Err(e) => {
                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
            }
        }
    });
}

fn spawn_cover_prefetch(
    urls: Vec<String>,
    covers_dir: PathBuf,
    http: Client,
    sem: Arc<Semaphore>,
    in_flight: Arc<StdMutex<HashSet<String>>>,
    event_tx: EventSender<CoreEvent>,
) {
    if urls.is_empty() {
        return;
    }

    tokio::spawn(async move {
        let mut immediate = Vec::new();
        let mut to_download = Vec::new();

        for url in urls {
            if url.is_empty() {
                continue;
            }
            let file_path = cover_path_for_url(&covers_dir, &url);
            if file_path.exists() {
                immediate.push((url, file_path));
                continue;
            }
            if let Ok(mut guard) = in_flight.lock() {
                if guard.insert(url.clone()) {
                    to_download.push((url, file_path));
                }
            }
        }

        if !immediate.is_empty() {
            let _ = event_tx.send(CoreEvent::CoversCached(immediate)).await;
        }

        if to_download.is_empty() {
            return;
        }

        let mut handles = Vec::with_capacity(to_download.len());
        for (url, path) in to_download {
            let http_c = http.clone();
            let sem_c = sem.clone();
            let inflight_c = in_flight.clone();
            let tx_c = event_tx.clone();
            handles.push(tokio::spawn(async move {
                let _permit = sem_c.acquire().await.ok();
                if let Ok(resp) = http_c.get(&url).send().await {
                    if resp.status().is_success() {
                        if let Ok(bytes) = resp.bytes().await {
                            if std::fs::write(&path, &bytes).is_ok() {
                                let _ = tx_c
                                    .send(CoreEvent::CoversCached(vec![(url.clone(), path)]))
                                    .await;
                            }
                        }
                    }
                }
                if let Ok(mut guard) = inflight_c.lock() {
                    guard.remove(&url);
                }
            }));
        }

        for h in handles {
            let _ = h.await;
        }

        prune_cover_disk_cache(&covers_dir);
    });
}

fn cover_path_for_url(dir: &Path, url: &str) -> PathBuf {
    let digest = Sha256::digest(url.as_bytes());
    let mut hex = String::with_capacity(24);
    for b in &digest[..12] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    dir.join(format!("{hex}.jpg"))
}

fn prune_cover_disk_cache(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, std::time::SystemTime)> = entries
        .filter_map(|e| {
            let entry = e.ok()?;
            let path = entry.path();
            let mtime = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH);
            Some((path, mtime))
        })
        .collect();

    if files.len() <= MAX_CACHED_COVER_FILES {
        return;
    }
    files.sort_by_key(|(_, t)| *t);
    let remove_count = files.len() - MAX_CACHED_COVER_FILES;
    for (path, _) in files.into_iter().take(remove_count) {
        let _ = std::fs::remove_file(path);
    }
}

fn spawn_liked_pagination(
    api: SpotifyWebApi,
    cache: SharedCache,
    event_tx: EventSender<CoreEvent>,
    liked_gen: Arc<AtomicU64>,
) {
    let my_gen = liked_gen.fetch_add(1, Ordering::Relaxed) + 1;

    tokio::spawn(async move {
        let (first_batch, total) = match api.liked_songs_page(50, 0).await {
            Ok(res) => res,
            Err(e) => {
                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                return;
            }
        };

        if liked_gen.load(Ordering::Relaxed) != my_gen {
            return;
        }

        let mut all_tracks = Vec::with_capacity(total);
        all_tracks.extend(first_batch.clone());

        let _ = event_tx
            .send(CoreEvent::LikedSongsLoaded {
                tracks: first_batch,
                total,
            })
            .await;

        let mut offset = all_tracks.len();
        while offset < total {
            if liked_gen.load(Ordering::Relaxed) != my_gen {
                return;
            }
            tokio::time::sleep(Duration::from_millis(35)).await;

            match api.liked_songs_page(50, offset).await {
                Ok((batch, new_total)) => {
                    if batch.is_empty() {
                        break;
                    }
                    offset += batch.len();
                    all_tracks.extend(batch.clone());
                    if liked_gen.load(Ordering::Relaxed) != my_gen {
                        return;
                    }
                    let _ = event_tx
                        .send(CoreEvent::LikedSongsAppended {
                            tracks: batch,
                            total: new_total,
                        })
                        .await;
                }
                Err(e) => {
                    warn!("Liked songs pagination stopped at offset {offset}: {e}");
                    break;
                }
            }
        }

        if liked_gen.load(Ordering::Relaxed) == my_gen && !all_tracks.is_empty() {
            save_cached_tracks(&cache, "liked", &all_tracks);
        }
    });
}

fn spawn_playlist_tracks_pagination(
    playlist_id: String,
    api_opt: Option<SpotifyWebApi>,
    session_opt: Option<Session>,
    cache: SharedCache,
    event_tx: EventSender<CoreEvent>,
    playlist_gen: Arc<AtomicU64>,
) {
    let my_gen = playlist_gen.fetch_add(1, Ordering::Relaxed) + 1;

    tokio::spawn(async move {
        let cache_key = format!("playlist:{playlist_id}");

        if let Some(ref api) = api_opt {
            match api.playlist_items_page(&playlist_id, 100, 0).await {
                Ok(PlaylistPageOutcome::Page {
                    tracks: first_batch,
                    total,
                }) => {
                    if playlist_gen.load(Ordering::Relaxed) != my_gen {
                        return;
                    }
                    let mut all_tracks = Vec::with_capacity(total);
                    all_tracks.extend(first_batch.clone());

                    let _ = event_tx
                        .send(CoreEvent::PlaylistTracksLoaded {
                            playlist_id: playlist_id.clone(),
                            tracks: first_batch,
                            total,
                        })
                        .await;

                    let mut offset = all_tracks.len();
                    while offset < total {
                        if playlist_gen.load(Ordering::Relaxed) != my_gen {
                            return;
                        }
                        tokio::time::sleep(Duration::from_millis(35)).await;

                        match api.playlist_items_page(&playlist_id, 100, offset).await {
                            Ok(PlaylistPageOutcome::Page {
                                tracks: batch,
                                total: new_total,
                            }) => {
                                if batch.is_empty() {
                                    break;
                                }
                                offset += batch.len();
                                all_tracks.extend(batch.clone());
                                if playlist_gen.load(Ordering::Relaxed) != my_gen {
                                    return;
                                }
                                let _ = event_tx
                                    .send(CoreEvent::PlaylistTracksAppended {
                                        playlist_id: playlist_id.clone(),
                                        tracks: batch,
                                        total: new_total,
                                    })
                                    .await;
                            }
                            _ => break,
                        }
                    }

                    if playlist_gen.load(Ordering::Relaxed) == my_gen && !all_tracks.is_empty() {
                        save_cached_tracks(&cache, &cache_key, &all_tracks);
                    }
                    return;
                }
                Ok(PlaylistPageOutcome::Restricted) => {
                    info!(
                        "Playlist {playlist_id} restricted in Web API Dev Mode (403/404); falling back to librespot / embed"
                    );
                }
                Err(e) => {
                    warn!("Web API playlist_items_page error for {playlist_id}: {e}");
                }
            }
        }

        if let Some(session) = session_opt {
            match fetch_playlist_via_librespot(
                session,
                &playlist_id,
                &event_tx,
                &playlist_gen,
                my_gen,
            )
            .await
            {
                Ok(tracks) if !tracks.is_empty() => {
                    if playlist_gen.load(Ordering::Relaxed) == my_gen {
                        save_cached_tracks(&cache, &cache_key, &tracks);
                    }
                    return;
                }
                Ok(_) => {}
                Err(e) => {
                    warn!("librespot playlist fallback failed for {playlist_id}: {e}");
                }
            }
        }

        if let Some(ref api) = api_opt {
            if let Ok(tracks) = api.fetch_embed_playlist_tracks(&playlist_id).await {
                if !tracks.is_empty() && playlist_gen.load(Ordering::Relaxed) == my_gen {
                    let total = tracks.len();
                    save_cached_tracks(&cache, &cache_key, &tracks);
                    let _ = event_tx
                        .send(CoreEvent::PlaylistTracksLoaded {
                            playlist_id,
                            tracks,
                            total,
                        })
                        .await;
                    return;
                }
            }
        }

        if playlist_gen.load(Ordering::Relaxed) == my_gen {
            let fallback = vec![Track {
                id: playlist_id.clone(),
                uri: format!("spotify:playlist:{playlist_id}"),
                name: "▶ Play Full Playlist (Spotify Connect)".to_string(),
                artists: "Connect built-in player to stream full tracklist".to_string(),
                album: "Spotify Playlist".to_string(),
                duration_ms: 0,
                cover_url: None,
            }];
            let _ = event_tx
                .send(CoreEvent::PlaylistTracksLoaded {
                    playlist_id,
                    tracks: fallback,
                    total: 1,
                })
                .await;
        }
    });
}

fn save_cached_tracks(cache: &SharedCache, key: &str, tracks: &[Track]) {
    if let Ok(mut guard) = cache.lock() {
        if let Some(ref mut c) = *guard {
            let _ = c.save_tracks(key, tracks);
        }
    }
}
