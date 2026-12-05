use crate::cache::MetadataCache;
use crate::config::AppConfig;
use crate::models::{ConnectionState, CoreEvent, UiCommand};
use crate::spotify::api::SpotifyWebApi;
use crate::spotify::auth;
use crate::spotify::player::NativePlayer;
use async_channel::{Receiver as EventReceiver, Sender as EventSender};
use std::thread;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tracing::{error, info, warn};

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
    let mut cache = match MetadataCache::open(&config.db_path()) {
        Ok(c) => Some(c),
        Err(e) => {
            warn!("SQLite cache unavailable: {e}");
            None
        }
    };

    // Hydrate cached playlists & liked songs immediately for instant UI startup
    if let Some(ref c) = cache {
        if let Ok(playlists) = c.load_playlists() {
            if !playlists.is_empty() {
                let _ = event_tx.send(CoreEvent::PlaylistsLoaded(playlists)).await;
            }
        }
        if let Ok(liked) = c.load_tracks("liked") {
            if !liked.is_empty() {
                let _ = event_tx.send(CoreEvent::LikedSongsLoaded(liked)).await;
            }
        }
    }

    let mut player: Option<NativePlayer> = None;
    let mut web_api: Option<SpotifyWebApi> = None;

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
                    .send(CoreEvent::PlayerConnectionChanged(ConnectionState::Disconnected))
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
                    refresh_library(&api, &mut cache, &event_tx).await;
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
                                "Аудіо-плеєр підключено як '{}' (Spotify Connect: {})",
                                p.username(),
                                config.device_name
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

            UiCommand::ConnectWebApi => {
                let Some(ref client_id) = config.client_id else {
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(
                            "Додайте SPOTIFY_CLIENT_ID у файл .env (див. .env.example), щоб підключити бібліотеку та пошук."
                                .to_string(),
                        ))
                        .await;
                    continue;
                };

                let _ = event_tx
                    .send(CoreEvent::StatusMessage(
                        "Відкрито браузер для авторизації Spotify Web API...".to_string(),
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
                                        "Web API підключено ({name})"
                                    )))
                                    .await;
                                refresh_library(&api, &mut cache, &event_tx).await;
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
            } => {
                if let Some(ref p) = player {
                    if let Err(e) = p.play_tracks(tracks, start_index).await {
                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                    }
                } else {
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(
                            "Спочатку підключіть аудіо-плеєр (кнопка «Підключити плеєр»)."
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
                            "Спочатку підключіть аудіо-плеєр (кнопка «Підключити плеєр»)."
                                .to_string(),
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

            UiCommand::LoadLikedSongs => {
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    match api.liked_songs(200).await {
                        Ok(tracks) => {
                            if let Some(ref mut c) = cache {
                                let _ = c.save_tracks("liked", &tracks);
                            }
                            let _ = event_tx.send(CoreEvent::LikedSongsLoaded(tracks)).await;
                        }
                        Err(e) => {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    }
                }
            }

            UiCommand::LoadPlaylists => {
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    match api.playlists().await {
                        Ok(playlists) => {
                            if let Some(ref mut c) = cache {
                                let _ = c.save_playlists(&playlists);
                            }
                            let _ = event_tx.send(CoreEvent::PlaylistsLoaded(playlists)).await;
                        }
                        Err(e) => {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    }
                }
            }

            UiCommand::LoadPlaylistTracks(playlist_id) => {
                let cache_key = format!("playlist:{playlist_id}");
                if let Some(ref c) = cache {
                    if let Ok(cached_tracks) = c.load_tracks(&cache_key) {
                        if !cached_tracks.is_empty() {
                            let _ = event_tx
                                .send(CoreEvent::PlaylistTracksLoaded {
                                    playlist_id: playlist_id.clone(),
                                    tracks: cached_tracks,
                                })
                                .await;
                        }
                    }
                }

                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api).await;
                    match api.playlist_tracks(&playlist_id, 250).await {
                        Ok(tracks) => {
                            if let Some(ref mut c) = cache {
                                let _ = c.save_tracks(&cache_key, &tracks);
                            }
                            let _ = event_tx
                                .send(CoreEvent::PlaylistTracksLoaded {
                                    playlist_id,
                                    tracks,
                                })
                                .await;
                        }
                        Err(e) => {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    }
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
                    match api.search_tracks(&trimmed, 40).await {
                        Ok(tracks) => {
                            let _ = event_tx
                                .send(CoreEvent::SearchResultsLoaded {
                                    query: trimmed,
                                    tracks,
                                })
                                .await;
                        }
                        Err(e) => {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    }
                } else {
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(
                            "Для пошуку підключіть Spotify Web API (потрібен SPOTIFY_CLIENT_ID у .env)."
                                .to_string(),
                        ))
                        .await;
                }
            }

            UiCommand::Shutdown => {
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
            api.set_token(token);
        }
    }
}

async fn refresh_library(
    api: &SpotifyWebApi,
    cache: &mut Option<MetadataCache>,
    event_tx: &EventSender<CoreEvent>,
) {
    if let Ok(playlists) = api.playlists().await {
        if let Some(ref mut c) = cache {
            let _ = c.save_playlists(&playlists);
        }
        let _ = event_tx.send(CoreEvent::PlaylistsLoaded(playlists)).await;
    }

    if let Ok(liked) = api.liked_songs(100).await {
        if let Some(ref mut c) = cache {
            let _ = c.save_tracks("liked", &liked);
        }
        let _ = event_tx.send(CoreEvent::LikedSongsLoaded(liked)).await;
    }
}
