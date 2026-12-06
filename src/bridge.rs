use crate::audio_viz::AudioVizTap;
use crate::cache::MetadataCache;
use crate::config::AppConfig;
use crate::models::{
    ConnectionState, CoreEvent, HomeMix, HomeMixSource, PlaybackSnapshot, RepeatMode, Track,
    UiCommand,
};
use crate::spotify::api::{PlaylistPageOutcome, SpotifyWebApi};
use crate::spotify::auth;
use crate::spotify::player::{
    fetch_playlist_via_librespot, is_recoverable_player_error, resolve_artist_radio_via_librespot,
    resolve_radio_mix_via_librespot, NativePlayer,
};
use async_channel::{Receiver as EventReceiver, Sender as EventSender};
use librespot::core::session::Session;
use rand::seq::SliceRandom;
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
    viz_tap: Arc<AudioVizTap>,
}

impl CoreBridge {
    pub fn spawn(config: AppConfig) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (event_tx, event_rx) = async_channel::unbounded();
        let viz_tap = Arc::new(AudioVizTap::new());
        let tap_for_core = viz_tap.clone();

        thread::Builder::new()
            .name("spotiflow-core".to_string())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2) // Keep OS thread count minimal for low RAM/CPU
                    .enable_all()
                    .build()
                    .expect("Failed to start Tokio runtime");

                rt.block_on(run_core_loop(config, cmd_rx, event_tx, tap_for_core));
            })
            .expect("Failed to spawn spotiflow-core thread");

        Self {
            cmd_tx,
            event_rx,
            viz_tap,
        }
    }

    pub fn send(&self, cmd: UiCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn events(&self) -> EventReceiver<CoreEvent> {
        self.event_rx.clone()
    }

    pub fn viz_tap(&self) -> Arc<AudioVizTap> {
        self.viz_tap.clone()
    }
}

async fn run_core_loop(
    config: AppConfig,
    mut cmd_rx: UnboundedReceiver<UiCommand>,
    event_tx: EventSender<CoreEvent>,
    viz_tap: Arc<AudioVizTap>,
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

    // Hydrate cached playlists, home mixes & liked songs immediately for instant 0ms UI startup
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut home_cache_fresh = false;

    if let Ok(guard) = cache.lock() {
        if let Some(ref c) = *guard {
            if let Ok((mixes, Some(updated_at))) = c.load_home_mixes() {
                if !mixes.is_empty() {
                    home_cache_fresh = (now_unix - updated_at) < 14_400; // 4h TTL
                    let urls: Vec<String> =
                        mixes.iter().filter_map(|m| m.cover_url.clone()).collect();
                    spawn_cover_prefetch(
                        urls,
                        config.covers_cache_dir(),
                        cover_http.clone(),
                        cover_sem.clone(),
                        in_flight_covers.clone(),
                        event_tx.clone(),
                    );
                    let _ = event_tx
                        .send(CoreEvent::HomeMixesLoaded { mixes, updated_at })
                        .await;
                }
            }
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
    let mut resume = PlaybackResumeState::default();
    let mut conn_seq: u64 = 0;
    let mut user_stopped = false;
    let (disconnected_tx, mut disconnected_rx) = mpsc::unbounded_channel::<u64>();
    let mut pending_reconnect_at: Option<tokio::time::Instant> = None;
    let mut reconnect_attempts: u32 = 0;

    let liked_gen = Arc::new(AtomicU64::new(0));
    let playlist_gen = Arc::new(AtomicU64::new(0));
    let home_gen = Arc::new(AtomicU64::new(0));

    // Auto-connect cached librespot credentials if already present
    let creds_file = config.librespot_cache_dir().join("credentials.json");
    if creds_file.exists() {
        conn_seq += 1;
        match NativePlayer::connect(
            &config,
            event_tx.clone(),
            viz_tap.clone(),
            resume.volume,
            None,
            conn_seq,
            disconnected_tx.clone(),
        )
        .await
        {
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
                    if !home_cache_fresh {
                        spawn_home_mixes_refresh(
                            api.clone(),
                            player.as_ref().filter(|p| p.is_alive()).map(|p| p.session()),
                            cache.clone(),
                            config.covers_cache_dir(),
                            cover_http.clone(),
                            cover_sem.clone(),
                            in_flight_covers.clone(),
                            event_tx.clone(),
                            home_gen.clone(),
                            false,
                        );
                    }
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

    loop {
        let cmd = tokio::select! {
            maybe_dead_id = disconnected_rx.recv() => {
                if let Some(dead_id) = maybe_dead_id {
                    if !user_stopped && player.as_ref().map(|p| p.conn_id()) == Some(dead_id) {
                        if let Some(old) = player.take() {
                            resume.sync_from_player(&old).await;
                            old.shutdown();
                        }
                        if resume.has_playable_state() {
                            resume.needs_reload_on_play = true;
                        }
                        warn!("librespot Spirc session #{dead_id} disconnected (idle/network); scheduling auto-reconnect");
                        reconnect_attempts = 0;
                        pending_reconnect_at = Some(tokio::time::Instant::now() + Duration::from_secs(1));
                    }
                }
                continue;
            }
            _ = async {
                if let Some(deadline) = pending_reconnect_at {
                    tokio::time::sleep_until(deadline).await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {
                pending_reconnect_at = None;
                if user_stopped || player.as_ref().map(|p| p.is_alive()).unwrap_or(false) {
                    continue;
                }
                conn_seq += 1;
                match reconnect_player(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &mut player,
                    &mut resume,
                    conn_seq,
                    &disconnected_tx,
                )
                .await
                {
                    Ok(()) => {
                        info!("Auto-reconnected librespot session #{conn_seq}");
                        reconnect_attempts = 0;
                        if resume.was_playing {
                            if let Some(ref p) = player {
                                let _ = resume.resume_on(p, true).await;
                            }
                        }
                    }
                    Err(e) => {
                        reconnect_attempts = reconnect_attempts.saturating_add(1);
                        warn!("Auto-reconnect attempt #{reconnect_attempts} failed: {e}");
                        if reconnect_attempts < 5 {
                            let delay_secs = (2_u64 << reconnect_attempts.min(3)).min(15);
                            pending_reconnect_at =
                                Some(tokio::time::Instant::now() + Duration::from_secs(delay_secs));
                        } else {
                            let _ = event_tx
                                .send(CoreEvent::PlayerConnectionChanged(
                                    ConnectionState::Disconnected,
                                ))
                                .await;
                        }
                    }
                }
                continue;
            }
            maybe_cmd = cmd_rx.recv() => {
                match maybe_cmd {
                    Some(c) => c,
                    None => break,
                }
            }
        };

        match cmd {
            UiCommand::ConnectPlayer => {
                user_stopped = false;
                pending_reconnect_at = None;
                reconnect_attempts = 0;
                conn_seq += 1;
                match reconnect_player(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &mut player,
                    &mut resume,
                    conn_seq,
                    &disconnected_tx,
                )
                .await
                {
                    Ok(()) => {
                        if let Some(ref p) = player {
                            let _ = event_tx
                                .send(CoreEvent::StatusMessage(format!(
                                    "{} · connected as {}",
                                    config.device_name,
                                    p.username()
                                )))
                                .await;
                            let session_clone = p.session();
                            if let Some(ref mut api) = web_api {
                                ensure_fresh_token(&config, api).await;
                                spawn_home_mixes_refresh(
                                    api.clone(),
                                    Some(session_clone),
                                    cache.clone(),
                                    config.covers_cache_dir(),
                                    cover_http.clone(),
                                    cover_sem.clone(),
                                    in_flight_covers.clone(),
                                    event_tx.clone(),
                                    home_gen.clone(),
                                    false,
                                );
                            }
                        }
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
                user_stopped = true;
                pending_reconnect_at = None;
                if let Some(old) = player.take() {
                    resume.sync_from_player(&old).await;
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
                                spawn_home_mixes_refresh(
                                    api.clone(),
                                    player.as_ref().filter(|p| p.is_alive()).map(|p| p.session()),
                                    cache.clone(),
                                    config.covers_cache_dir(),
                                    cover_http.clone(),
                                    cover_sem.clone(),
                                    in_flight_covers.clone(),
                                    event_tx.clone(),
                                    home_gen.clone(),
                                    false,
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
                resume.record_play_tracks(&tracks, start_index, context_uri.clone(), shuffle);
                ensure_player_ready(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &mut player,
                    &mut resume,
                    &mut conn_seq,
                    &disconnected_tx,
                    &mut pending_reconnect_at,
                    user_stopped,
                )
                .await;
                if let Some(ref p) = player {
                    let res = p
                        .play_tracks(tracks.clone(), start_index, context_uri.clone(), shuffle)
                        .await;
                    if let Err(e) = res {
                        if is_recoverable_player_error(&e) {
                            warn!("PlayTracks hit dead channel ({e}); reconnecting and retrying");
                            conn_seq += 1;
                            if reconnect_player(
                                &config,
                                &event_tx,
                                &viz_tap,
                                &mut player,
                                &mut resume,
                                conn_seq,
                                &disconnected_tx,
                            )
                            .await
                            .is_ok()
                            {
                                if let Some(ref p2) = player {
                                    if let Err(e2) = p2
                                        .play_tracks(tracks, start_index, context_uri, shuffle)
                                        .await
                                    {
                                        let _ = event_tx
                                            .send(CoreEvent::ErrorMessage(e2.to_string()))
                                            .await;
                                    } else {
                                        resume.needs_reload_on_play = false;
                                    }
                                }
                            } else {
                                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        } else {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    } else {
                        resume.needs_reload_on_play = false;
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
                resume.record_play_uri(&uri);
                ensure_player_ready(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &mut player,
                    &mut resume,
                    &mut conn_seq,
                    &disconnected_tx,
                    &mut pending_reconnect_at,
                    user_stopped,
                )
                .await;
                if let Some(ref p) = player {
                    if let Err(e) = p.play_uri(&uri) {
                        if is_recoverable_player_error(&e) {
                            warn!("PlayUri hit dead channel ({e}); reconnecting and retrying");
                            conn_seq += 1;
                            if reconnect_player(
                                &config,
                                &event_tx,
                                &viz_tap,
                                &mut player,
                                &mut resume,
                                conn_seq,
                                &disconnected_tx,
                            )
                            .await
                            .is_ok()
                            {
                                if let Some(ref p2) = player {
                                    if let Err(e2) = p2.play_uri(&uri) {
                                        let _ = event_tx
                                            .send(CoreEvent::ErrorMessage(e2.to_string()))
                                            .await;
                                    } else {
                                        resume.needs_reload_on_play = false;
                                    }
                                }
                            } else {
                                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        } else {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    } else {
                        resume.needs_reload_on_play = false;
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
                ensure_player_ready(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &mut player,
                    &mut resume,
                    &mut conn_seq,
                    &disconnected_tx,
                    &mut pending_reconnect_at,
                    user_stopped,
                )
                .await;
                if let Some(ref p) = player {
                    if resume.needs_reload_on_play && resume.has_playable_state() {
                        if let Err(e) = resume.resume_on(p, true).await {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    } else if let Err(e) = p.toggle_play_pause() {
                        if is_recoverable_player_error(&e) {
                            warn!("TogglePlayPause hit dead channel ({e}); reconnecting and resuming");
                            conn_seq += 1;
                            if reconnect_player(
                                &config,
                                &event_tx,
                                &viz_tap,
                                &mut player,
                                &mut resume,
                                conn_seq,
                                &disconnected_tx,
                            )
                            .await
                            .is_ok()
                            {
                                if let Some(ref p2) = player {
                                    let retry = if resume.has_playable_state() {
                                        resume.resume_on(p2, true).await.map(|_| ())
                                    } else {
                                        p2.toggle_play_pause()
                                    };
                                    if let Err(e2) = retry {
                                        let _ = event_tx
                                            .send(CoreEvent::ErrorMessage(e2.to_string()))
                                            .await;
                                    }
                                }
                            } else {
                                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        } else {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    }
                }
            }

            UiCommand::NextTrack => {
                ensure_player_ready(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &mut player,
                    &mut resume,
                    &mut conn_seq,
                    &disconnected_tx,
                    &mut pending_reconnect_at,
                    user_stopped,
                )
                .await;
                if let Some(ref p) = player {
                    if resume.needs_reload_on_play && !resume.tracks.is_empty() {
                        resume.start_index = (resume.start_index + 1) % resume.tracks.len();
                        resume.position_ms = 0;
                        if let Err(e) = resume.resume_on(p, true).await {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    } else if let Err(e) = p.next() {
                        if is_recoverable_player_error(&e) {
                            warn!("NextTrack hit dead channel ({e}); reconnecting");
                            conn_seq += 1;
                            if reconnect_player(
                                &config,
                                &event_tx,
                                &viz_tap,
                                &mut player,
                                &mut resume,
                                conn_seq,
                                &disconnected_tx,
                            )
                            .await
                            .is_ok()
                            {
                                if let Some(ref p2) = player {
                                    if !resume.tracks.is_empty() {
                                        resume.start_index =
                                            (resume.start_index + 1) % resume.tracks.len();
                                        resume.position_ms = 0;
                                        let _ = resume.resume_on(p2, true).await;
                                    } else {
                                        let _ = p2.next();
                                    }
                                }
                            } else {
                                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        } else {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    }
                }
            }

            UiCommand::PrevTrack => {
                ensure_player_ready(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &mut player,
                    &mut resume,
                    &mut conn_seq,
                    &disconnected_tx,
                    &mut pending_reconnect_at,
                    user_stopped,
                )
                .await;
                if let Some(ref p) = player {
                    if resume.needs_reload_on_play && !resume.tracks.is_empty() {
                        resume.start_index = resume.start_index.saturating_sub(1);
                        resume.position_ms = 0;
                        if let Err(e) = resume.resume_on(p, true).await {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    } else if let Err(e) = p.prev() {
                        if is_recoverable_player_error(&e) {
                            warn!("PrevTrack hit dead channel ({e}); reconnecting");
                            conn_seq += 1;
                            if reconnect_player(
                                &config,
                                &event_tx,
                                &viz_tap,
                                &mut player,
                                &mut resume,
                                conn_seq,
                                &disconnected_tx,
                            )
                            .await
                            .is_ok()
                            {
                                if let Some(ref p2) = player {
                                    if !resume.tracks.is_empty() {
                                        resume.start_index = resume.start_index.saturating_sub(1);
                                        resume.position_ms = 0;
                                        let _ = resume.resume_on(p2, true).await;
                                    } else {
                                        let _ = p2.prev();
                                    }
                                }
                            } else {
                                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        } else {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    }
                }
            }

            UiCommand::SeekMs(ms) => {
                resume.position_ms = ms;
                ensure_player_ready(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &mut player,
                    &mut resume,
                    &mut conn_seq,
                    &disconnected_tx,
                    &mut pending_reconnect_at,
                    user_stopped,
                )
                .await;
                if let Some(ref p) = player {
                    if resume.needs_reload_on_play && resume.has_playable_state() {
                        if let Err(e) = resume.resume_on(p, true).await {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    } else if let Err(e) = p.seek_ms(ms) {
                        if is_recoverable_player_error(&e) {
                            warn!("SeekMs hit dead channel ({e}); reconnecting");
                            conn_seq += 1;
                            if reconnect_player(
                                &config,
                                &event_tx,
                                &viz_tap,
                                &mut player,
                                &mut resume,
                                conn_seq,
                                &disconnected_tx,
                            )
                            .await
                            .is_ok()
                            {
                                if let Some(ref p2) = player {
                                    if resume.has_playable_state() {
                                        let _ = resume.resume_on(p2, true).await;
                                    }
                                }
                            } else {
                                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        } else {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    }
                }
            }

            UiCommand::SetVolume(vol) => {
                resume.volume = vol.clamp(0.0, 1.0);
                ensure_player_ready(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &mut player,
                    &mut resume,
                    &mut conn_seq,
                    &disconnected_tx,
                    &mut pending_reconnect_at,
                    user_stopped,
                )
                .await;
                if let Some(ref p) = player {
                    if let Err(e) = p.set_volume(vol).await {
                        if is_recoverable_player_error(&e) {
                            conn_seq += 1;
                            if reconnect_player(
                                &config,
                                &event_tx,
                                &viz_tap,
                                &mut player,
                                &mut resume,
                                conn_seq,
                                &disconnected_tx,
                            )
                            .await
                            .is_ok()
                            {
                                if let Some(ref p2) = player {
                                    let _ = p2.set_volume(vol).await;
                                }
                            }
                        } else {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    }
                }
            }

            UiCommand::SetShuffle(shuffle) => {
                resume.shuffle = shuffle;
                ensure_player_ready(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &mut player,
                    &mut resume,
                    &mut conn_seq,
                    &disconnected_tx,
                    &mut pending_reconnect_at,
                    user_stopped,
                )
                .await;
                if let Some(ref p) = player {
                    if let Err(e) = p.set_shuffle(shuffle).await {
                        if is_recoverable_player_error(&e) {
                            conn_seq += 1;
                            let _ = reconnect_player(
                                &config,
                                &event_tx,
                                &viz_tap,
                                &mut player,
                                &mut resume,
                                conn_seq,
                                &disconnected_tx,
                            )
                            .await;
                        } else {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    }
                }
            }

            UiCommand::SetRepeat(mode) => {
                resume.repeat_mode = mode;
                ensure_player_ready(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &mut player,
                    &mut resume,
                    &mut conn_seq,
                    &disconnected_tx,
                    &mut pending_reconnect_at,
                    user_stopped,
                )
                .await;
                if let Some(ref p) = player {
                    if let Err(e) = p.set_repeat(mode).await {
                        if is_recoverable_player_error(&e) {
                            conn_seq += 1;
                            let _ = reconnect_player(
                                &config,
                                &event_tx,
                                &viz_tap,
                                &mut player,
                                &mut resume,
                                conn_seq,
                                &disconnected_tx,
                            )
                            .await;
                        } else {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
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

            UiCommand::LoadHomeMixes { force_refresh } => {
                if !force_refresh {
                    if let Ok(guard) = cache.lock() {
                        if let Some(ref c) = *guard {
                            if let Ok((mixes, Some(updated_at))) = c.load_home_mixes() {
                                if !mixes.is_empty() {
                                    let _ = event_tx
                                        .send(CoreEvent::HomeMixesLoaded { mixes, updated_at })
                                        .await;
                                    continue;
                                }
                            }
                        }
                    }
                }
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    spawn_home_mixes_refresh(
                        api.clone(),
                        player.as_ref().filter(|p| p.is_alive()).map(|p| p.session()),
                        cache.clone(),
                        config.covers_cache_dir(),
                        cover_http.clone(),
                        cover_sem.clone(),
                        in_flight_covers.clone(),
                        event_tx.clone(),
                        home_gen.clone(),
                        force_refresh,
                    );
                } else {
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(
                            "Connect Spotify Web API first (⚙ Settings).".to_string(),
                        ))
                        .await;
                }
            }

            UiCommand::SeedRadioFromTrack(track) => {
                let sess_opt = player.as_ref().filter(|p| p.is_alive()).map(|p| p.session());
                let tx = event_tx.clone();
                let covers_dir = config.covers_cache_dir();
                let http_c = cover_http.clone();
                let sem_c = cover_sem.clone();
                let inflight_c = in_flight_covers.clone();
                tokio::spawn(async move {
                    if let Some(ref sess) = sess_opt {
                        if let Some(mix) = resolve_radio_mix_via_librespot(
                            sess,
                            &track,
                            "✦ Current Seed".to_string(),
                            "LIVE RADIO".to_string(),
                            monogram_for_track(&track, 1),
                            HomeMixSource::RecentTrack,
                        )
                        .await
                        {
                            if let Some(ref url) = mix.cover_url {
                                spawn_cover_prefetch(
                                    vec![url.clone()],
                                    covers_dir,
                                    http_c,
                                    sem_c,
                                    inflight_c,
                                    tx.clone(),
                                );
                            }
                            let _ = tx.send(CoreEvent::SeedRadioReady(mix)).await;
                            return;
                        }
                    }
                    let _ = tx
                        .send(CoreEvent::ErrorMessage(
                            "Could not generate radio for current track — connect built-in player first."
                                .to_string(),
                        ))
                        .await;
                });
            }

            UiCommand::LoadDevices => {
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match api_clone.devices().await {
                            Ok(list) => {
                                let _ = tx.send(CoreEvent::DevicesLoaded(list)).await;
                            }
                            Err(e) => {
                                let _ = tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    });
                } else {
                    let _ = event_tx.send(CoreEvent::DevicesLoaded(Vec::new())).await;
                }
            }

            UiCommand::TransferPlayback {
                device_id,
                device_name,
            } => {
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match api_clone.transfer_playback(&device_id).await {
                            Ok(()) => {
                                let _ = tx
                                    .send(CoreEvent::StatusMessage(format!(
                                        "Transferred playback to {device_name}"
                                    )))
                                    .await;
                                if let Ok(list) = api_clone.devices().await {
                                    let _ = tx.send(CoreEvent::DevicesLoaded(list)).await;
                                }
                            }
                            Err(e) => {
                                let _ = tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    });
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
                home_gen.fetch_add(1, Ordering::Relaxed);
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

struct PlaybackResumeState {
    tracks: Vec<Track>,
    start_index: usize,
    context_uri: Option<String>,
    last_uri: Option<String>,
    last_snapshot: Option<PlaybackSnapshot>,
    position_ms: u32,
    volume: f32,
    shuffle: bool,
    repeat_mode: RepeatMode,
    was_playing: bool,
    needs_reload_on_play: bool,
}

impl Default for PlaybackResumeState {
    fn default() -> Self {
        Self {
            tracks: Vec::new(),
            start_index: 0,
            context_uri: None,
            last_uri: None,
            last_snapshot: None,
            position_ms: 0,
            volume: 0.7,
            shuffle: false,
            repeat_mode: RepeatMode::Off,
            was_playing: false,
            needs_reload_on_play: false,
        }
    }
}

impl PlaybackResumeState {
    fn has_playable_state(&self) -> bool {
        !self.tracks.is_empty() || self.last_uri.is_some()
    }

    fn record_play_tracks(
        &mut self,
        tracks: &[Track],
        start_index: usize,
        context_uri: Option<String>,
        shuffle: bool,
    ) {
        self.tracks = tracks.to_vec();
        self.start_index = start_index.min(tracks.len().saturating_sub(1));
        self.context_uri = context_uri;
        self.last_uri = tracks.get(self.start_index).map(|t| t.uri.clone());
        self.shuffle = shuffle;
        self.position_ms = 0;
        self.was_playing = true;
    }

    fn record_play_uri(&mut self, uri: &str) {
        self.tracks.clear();
        self.start_index = 0;
        self.context_uri = None;
        self.last_uri = Some(uri.to_string());
        self.position_ms = 0;
        self.was_playing = true;
    }

    async fn sync_from_player(&mut self, p: &NativePlayer) {
        let snap = p.snapshot().await;
        self.volume = snap.volume.clamp(0.0, 1.0);
        self.shuffle = snap.shuffle;
        self.repeat_mode = snap.repeat_mode;
        self.position_ms = snap.position_ms;
        self.was_playing = snap.is_playing;
        if let Some(ref tr) = snap.current_track {
            self.last_uri = Some(tr.uri.clone());
            if let Some(pos) = self.tracks.iter().position(|t| t.uri == tr.uri) {
                self.start_index = pos;
            }
        }
        if snap.current_track.is_some() || self.last_snapshot.is_none() {
            self.last_snapshot = Some(snap);
        }
    }

    async fn resume_on(&mut self, p: &NativePlayer, start_playing: bool) -> anyhow::Result<bool> {
        if !self.tracks.is_empty() {
            p.play_tracks_with_options(
                self.tracks.clone(),
                self.start_index,
                self.context_uri.clone(),
                self.shuffle,
                self.position_ms,
                start_playing,
            )
            .await?;
            self.needs_reload_on_play = false;
            return Ok(true);
        }
        if let Some(ref uri) = self.last_uri {
            p.play_uri_with_options(uri, self.position_ms, start_playing)?;
            self.needs_reload_on_play = false;
            return Ok(true);
        }
        Ok(false)
    }
}

async fn reconnect_player(
    config: &AppConfig,
    event_tx: &EventSender<CoreEvent>,
    viz_tap: &Arc<AudioVizTap>,
    player: &mut Option<NativePlayer>,
    resume: &mut PlaybackResumeState,
    conn_id: u64,
    disconnected_tx: &UnboundedSender<u64>,
) -> anyhow::Result<()> {
    if let Some(old) = player.take() {
        resume.sync_from_player(&old).await;
        old.shutdown();
    }
    let new_p = NativePlayer::connect(
        config,
        event_tx.clone(),
        viz_tap.clone(),
        resume.volume,
        resume.last_snapshot.clone(),
        conn_id,
        disconnected_tx.clone(),
    )
    .await?;
    if resume.shuffle {
        let _ = new_p.set_shuffle(true).await;
    }
    if resume.repeat_mode != RepeatMode::Off {
        let _ = new_p.set_repeat(resume.repeat_mode).await;
    }
    if resume.has_playable_state() {
        resume.needs_reload_on_play = true;
    }
    *player = Some(new_p);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn ensure_player_ready(
    config: &AppConfig,
    event_tx: &EventSender<CoreEvent>,
    viz_tap: &Arc<AudioVizTap>,
    player: &mut Option<NativePlayer>,
    resume: &mut PlaybackResumeState,
    conn_seq: &mut u64,
    disconnected_tx: &UnboundedSender<u64>,
    pending_reconnect_at: &mut Option<tokio::time::Instant>,
    user_stopped: bool,
) {
    if user_stopped {
        return;
    }
    let needs_reconnect = match player.as_ref() {
        Some(p) => !p.is_alive(),
        None => config.librespot_cache_dir().join("credentials.json").exists(),
    };
    if !needs_reconnect {
        return;
    }
    *pending_reconnect_at = None;
    *conn_seq += 1;
    match reconnect_player(
        config,
        event_tx,
        viz_tap,
        player,
        resume,
        *conn_seq,
        disconnected_tx,
    )
    .await
    {
        Ok(()) => {
            info!("On-demand reconnected librespot session #{}", *conn_seq);
        }
        Err(e) => {
            warn!("On-demand librespot reconnect failed: {e}");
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

enum SeedKind {
    Track(Track),
    Artist(crate::models::TopArtist),
}

struct SeedSpec {
    kind: SeedKind,
    seed_badge: String,
    tag_label: String,
    monogram: String,
    source: HomeMixSource,
}

fn primary_artist_key(track: &Track) -> String {
    track
        .artists
        .split(',')
        .next()
        .map(str::trim)
        .unwrap_or(&track.artists)
        .to_lowercase()
}

fn monogram_for_text(text: &str, idx_1_based: usize) -> String {
    let clean: String = text
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .collect::<String>()
        .split_whitespace()
        .next()
        .unwrap_or("MIX")
        .chars()
        .take(7)
        .collect::<String>()
        .to_uppercase();
    let tag = if clean.is_empty() { "MIX" } else { &clean };
    format!("{tag} · {idx_1_based:02}")
}

fn monogram_for_track(track: &Track, idx_1_based: usize) -> String {
    let artist = track
        .artists
        .split(',')
        .next()
        .map(str::trim)
        .unwrap_or("MIX");
    monogram_for_text(artist, idx_1_based)
}

#[allow(clippy::too_many_arguments)]
fn spawn_home_mixes_refresh(
    api: SpotifyWebApi,
    session_opt: Option<Session>,
    cache: SharedCache,
    covers_dir: PathBuf,
    http: Client,
    sem: Arc<Semaphore>,
    in_flight: Arc<StdMutex<HashSet<String>>>,
    event_tx: EventSender<CoreEvent>,
    home_gen: Arc<AtomicU64>,
    randomize_seeds: bool,
) {
    let my_gen = home_gen.fetch_add(1, Ordering::Relaxed) + 1;

    tokio::spawn(async move {
        let mut seen_artists = HashSet::new();
        let mut seeds: Vec<SeedSpec> = Vec::with_capacity(14);

        // 1. Gather Top Track seeds (with smart random rotation on manual Refresh [R]!)
        let (mut top_candidates, used_top_scope) = match api.top_tracks(40).await {
            Ok(list) if !list.is_empty() => (list, true),
            _ => match api.liked_songs_page(40, 0).await {
                Ok((liked, _)) => (liked, false),
                Err(_) => (Vec::new(), false),
            },
        };
        if randomize_seeds {
            let mut rng = rand::thread_rng();
            top_candidates.shuffle(&mut rng);
        }

        for t in &top_candidates {
            if seeds.len() >= 5 {
                break;
            }
            let key = primary_artist_key(t);
            if !key.is_empty() && seen_artists.insert(key) {
                let rank = seeds.len() + 1;
                seeds.push(SeedSpec {
                    kind: SeedKind::Track(t.clone()),
                    seed_badge: if used_top_scope {
                        format!("● Top #{rank}")
                    } else {
                        format!("● Library #{rank}")
                    },
                    tag_label: format!("TOP MIX · {rank:02}"),
                    monogram: monogram_for_track(t, rank),
                    source: HomeMixSource::TopTrack,
                });
            }
        }

        // 2. Gather up to 4 Top Artist Radio seeds (distinct from already-picked track artists)
        let mut artist_candidates = api.top_artists(20).await.unwrap_or_default();
        if randomize_seeds {
            let mut rng = rand::thread_rng();
            artist_candidates.shuffle(&mut rng);
        }
        let mut artist_count = 0usize;
        for a in &artist_candidates {
            if artist_count >= 4 {
                break;
            }
            let key = a.name.trim().to_lowercase();
            if !key.is_empty() && seen_artists.insert(key) {
                artist_count += 1;
                seeds.push(SeedSpec {
                    kind: SeedKind::Artist(a.clone()),
                    seed_badge: format!("★ Artist #{artist_count}"),
                    tag_label: "ARTIST RADIO".to_string(),
                    monogram: monogram_for_text(&a.name, artist_count),
                    source: HomeMixSource::TopArtist,
                });
            }
        }

        // 3. Gather up to 4 Recently Played seeds from distinct artists
        let mut recent_candidates = api.recently_played(40).await.unwrap_or_default();
        if randomize_seeds {
            let mut rng = rand::thread_rng();
            recent_candidates.shuffle(&mut rng);
        }
        let mut recent_count = 0usize;
        for t in recent_candidates.iter().chain(top_candidates.iter()) {
            if recent_count >= 4 {
                break;
            }
            let key = primary_artist_key(t);
            if !key.is_empty() && seen_artists.insert(key) {
                recent_count += 1;
                let global_idx = seeds.len() + 1;
                seeds.push(SeedSpec {
                    kind: SeedKind::Track(t.clone()),
                    seed_badge: format!("↺ Recent #{recent_count}"),
                    tag_label: "RECENT MIX".to_string(),
                    monogram: monogram_for_track(t, global_idx),
                    source: HomeMixSource::RecentTrack,
                });
            }
        }

        if seeds.is_empty() || home_gen.load(Ordering::Relaxed) != my_gen {
            return;
        }

        // Resolve all seeds with bounded concurrency (4 in parallel)
        let resolve_sem = Arc::new(Semaphore::new(4));
        let mut handles = Vec::with_capacity(seeds.len());

        for (order_idx, spec) in seeds.into_iter().enumerate() {
            let sess = session_opt.clone();
            let api_c = api.clone();
            let r_sem = resolve_sem.clone();

            handles.push(tokio::spawn(async move {
                let _permit = r_sem.acquire().await.ok();
                match spec.kind {
                    SeedKind::Track(track) => {
                        if let Some(ref s) = sess {
                            if let Some(mix) = resolve_radio_mix_via_librespot(
                                s,
                                &track,
                                spec.seed_badge.clone(),
                                spec.tag_label.clone(),
                                spec.monogram.clone(),
                                spec.source,
                            )
                            .await
                            {
                                return (order_idx, Some(mix));
                            }
                        }
                        let primary_artist = track
                            .artists
                            .split(',')
                            .next()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or(&track.name);
                        let query = format!("{primary_artist} Mix");
                        if let Some(pl) = api_c.search_first_playlist(&query).await {
                            let mix = HomeMix {
                                playlist_uri: format!("spotify:playlist:{}", pl.id),
                                playlist_id: pl.id,
                                title: pl.name,
                                subtitle: format!("Seed: {primary_artist} · {}", track.name),
                                seed_badge: spec.seed_badge,
                                tag_label: spec.tag_label,
                                monogram: spec.monogram,
                                track_count: pl.track_count.max(20),
                                cover_url: pl.cover_url.or(track.cover_url),
                                source: spec.source,
                            };
                            return (order_idx, Some(mix));
                        }
                    }
                    SeedKind::Artist(artist) => {
                        if let Some(ref s) = sess {
                            if let Some(mix) = resolve_artist_radio_via_librespot(
                                s,
                                &artist,
                                spec.seed_badge.clone(),
                                spec.tag_label.clone(),
                                spec.monogram.clone(),
                            )
                            .await
                            {
                                return (order_idx, Some(mix));
                            }
                        }
                        let query = format!("{} Radio", artist.name);
                        if let Some(pl) = api_c.search_first_playlist(&query).await {
                            let mix = HomeMix {
                                playlist_uri: format!("spotify:playlist:{}", pl.id),
                                playlist_id: pl.id,
                                title: pl.name,
                                subtitle: format!("Artist Radio · {}", artist.name),
                                seed_badge: spec.seed_badge,
                                tag_label: spec.tag_label,
                                monogram: spec.monogram,
                                track_count: pl.track_count.max(20),
                                cover_url: pl.cover_url.or(artist.image_url),
                                source: HomeMixSource::TopArtist,
                            };
                            return (order_idx, Some(mix));
                        }
                    }
                }
                (order_idx, None)
            }));
        }

        let mut resolved = Vec::with_capacity(handles.len());
        for h in handles {
            if let Ok(pair) = h.await {
                resolved.push(pair);
            }
        }
        resolved.sort_by_key(|(idx, _)| *idx);

        if home_gen.load(Ordering::Relaxed) != my_gen {
            return;
        }

        let mut seen_playlists = HashSet::new();
        let mut mixes = Vec::new();
        for (_, maybe_mix) in resolved {
            if let Some(mix) = maybe_mix {
                if seen_playlists.insert(mix.playlist_id.clone()) {
                    mixes.push(mix);
                }
            }
        }

        if mixes.is_empty() {
            return;
        }

        let updated_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        if let Ok(mut guard) = cache.lock() {
            if let Some(ref mut c) = *guard {
                let _ = c.save_home_mixes(&mixes, updated_at);
            }
        }

        let urls: Vec<String> = mixes.iter().filter_map(|m| m.cover_url.clone()).collect();
        spawn_cover_prefetch(urls, covers_dir, http, sem, in_flight, event_tx.clone());

        let _ = event_tx
            .send(CoreEvent::HomeMixesLoaded { mixes, updated_at })
            .await;
    });
}
