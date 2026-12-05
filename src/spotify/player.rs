use crate::config::AppConfig;
use crate::models::{ConnectionState, CoreEvent, PlaybackSnapshot, RepeatMode, Track};
use anyhow::{anyhow, Result};
use async_channel::Sender;
use librespot::{
    connect::{ConnectConfig, LoadRequest, LoadRequestOptions, PlayingTrack, Spirc},
    core::{
        authentication::Credentials,
        cache::Cache,
        config::SessionConfig,
        session::Session,
        spotify_id::SpotifyId,
        SpotifyUri,
    },
    metadata::{
        audio::{AudioItem, UniqueFields},
        Episode as LibrespotEpisode, Metadata, Playlist as LibrespotPlaylist,
        Track as LibrespotTrack,
    },
    oauth::OAuthClientBuilder,
    playback::{
        audio_backend,
        config::{AudioFormat, Bitrate, PlayerConfig},
        mixer::{self, MixerConfig},
        player::{Player, PlayerEvent},
    },
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::task::JoinSet;

const AUDIO_CACHE_LIMIT_BYTES: u64 = 256 * 1024 * 1024; // 256 MB bounded disk cache
const LIBRESPOT_REDIRECT_URI: &str = "http://127.0.0.1:8898/login";
const MAX_TRACK_WINDOW: usize = 250;

pub struct NativePlayer {
    spirc: Spirc,
    session: Session,
    username: String,
    state: Arc<Mutex<PlaybackSnapshot>>,
}

impl NativePlayer {
    pub async fn connect(config: &AppConfig, event_tx: Sender<CoreEvent>) -> Result<Self> {
        let _ = event_tx
            .send(CoreEvent::PlayerConnectionChanged(ConnectionState::Connecting))
            .await;

        let session_config = SessionConfig::default();
        let mut player_config = PlayerConfig::default();
        player_config.bitrate = Bitrate::Bitrate320;
        player_config.normalisation = true;
        // 500ms tick keeps UI smooth with near-zero CPU wakeups
        player_config.position_update_interval = Some(Duration::from_millis(500));

        let audio_format = AudioFormat::default();
        let mut connect_config = ConnectConfig::default();
        connect_config.name = config.device_name.clone();
        connect_config.initial_volume = (0.7_f32 * u16::MAX as f32) as u16;

        let cache_root = config.librespot_cache_dir();
        let audio_cache = cache_root.join("audio");
        let cache = Cache::new(
            Some(&cache_root),
            Some(&cache_root),
            Some(&audio_cache),
            Some(AUDIO_CACHE_LIMIT_BYTES),
        )
        .map_err(|e| anyhow!("Failed to initialize librespot cache: {e}"))?;

        let credentials = match cache.credentials() {
            Some(cached) => cached,
            None => {
                let _ = event_tx
                    .send(CoreEvent::StatusMessage(
                        "Відкрито браузер для авторизації аудіо-плеєра Spotify (PKCE)..."
                            .to_string(),
                    ))
                    .await;

                let client_id = session_config.client_id.clone();
                let oauth_client = OAuthClientBuilder::new(
                    &client_id,
                    LIBRESPOT_REDIRECT_URI,
                    vec!["streaming"],
                )
                .open_in_browser()
                .build()
                .map_err(|e| anyhow!("Failed to build librespot OAuth client: {e}"))?;

                let token = oauth_client
                    .get_access_token_async()
                    .await
                    .map_err(|e| anyhow!("Spotify audio OAuth failed: {e}"))?;

                Credentials::with_access_token(token.access_token)
            }
        };

        let sink_builder = audio_backend::find(None)
            .ok_or_else(|| anyhow!("No compatible audio output backend found"))?;
        let mixer_builder =
            mixer::find(None).ok_or_else(|| anyhow!("No software mixer available"))?;
        let mixer = mixer_builder(MixerConfig::default())
            .map_err(|e| anyhow!("Failed to initialize audio mixer: {e}"))?;

        let session = Session::new(session_config, Some(cache));
        let player = Player::new(
            player_config,
            session.clone(),
            mixer.get_soft_volume(),
            move || sink_builder(None, audio_format),
        );

        let mut player_events = player.get_player_event_channel();

        let (spirc, spirc_task) = Spirc::new(
            connect_config,
            session.clone(),
            credentials,
            player,
            mixer,
        )
        .await
        .map_err(|e| anyhow!("Failed to connect Spotify session: {e}"))?;

        let username = session.username();

        // Spawn Spotify Connect event loop
        tokio::spawn(spirc_task);

        let state = Arc::new(Mutex::new(PlaybackSnapshot::default()));
        let state_clone = state.clone();
        let tx_clone = event_tx.clone();

        // Forward librespot PlayerEvents to GPUI via async_channel
        tokio::spawn(async move {
            while let Some(ev) = player_events.recv().await {
                match ev {
                    PlayerEvent::TrackChanged { audio_item } => {
                        let track = track_from_audio_item(&audio_item);
                        let mut snap = state_clone.lock().await;
                        snap.duration_ms = track.duration_ms;
                        snap.current_track = Some(track);
                        snap.is_loading = false;
                        let _ = tx_clone.send(CoreEvent::PlaybackUpdated(snap.clone())).await;
                    }
                    PlayerEvent::Loading { position_ms, .. } => {
                        let mut snap = state_clone.lock().await;
                        snap.is_loading = true;
                        snap.position_ms = position_ms;
                        let _ = tx_clone.send(CoreEvent::PlaybackUpdated(snap.clone())).await;
                    }
                    PlayerEvent::Playing { position_ms, .. } => {
                        let mut snap = state_clone.lock().await;
                        snap.is_playing = true;
                        snap.is_loading = false;
                        snap.position_ms = position_ms;
                        let _ = tx_clone.send(CoreEvent::PlaybackUpdated(snap.clone())).await;
                    }
                    PlayerEvent::Paused { position_ms, .. } => {
                        let mut snap = state_clone.lock().await;
                        snap.is_playing = false;
                        snap.is_loading = false;
                        snap.position_ms = position_ms;
                        let _ = tx_clone.send(CoreEvent::PlaybackUpdated(snap.clone())).await;
                    }
                    PlayerEvent::Stopped { .. } => {
                        let mut snap = state_clone.lock().await;
                        snap.is_playing = false;
                        snap.is_loading = false;
                        snap.position_ms = 0;
                        let _ = tx_clone.send(CoreEvent::PlaybackUpdated(snap.clone())).await;
                    }
                    PlayerEvent::PositionChanged { position_ms, .. }
                    | PlayerEvent::PositionCorrection { position_ms, .. }
                    | PlayerEvent::Seeked { position_ms, .. } => {
                        let duration_ms = {
                            let mut snap = state_clone.lock().await;
                            snap.position_ms = position_ms;
                            snap.duration_ms
                        };
                        let _ = tx_clone
                            .send(CoreEvent::PositionTick {
                                position_ms,
                                duration_ms,
                            })
                            .await;
                    }
                    PlayerEvent::VolumeChanged { volume } => {
                        let mut snap = state_clone.lock().await;
                        snap.volume = (volume as f32 / u16::MAX as f32).clamp(0.0, 1.0);
                        let _ = tx_clone.send(CoreEvent::PlaybackUpdated(snap.clone())).await;
                    }
                    PlayerEvent::ShuffleChanged { shuffle } => {
                        let mut snap = state_clone.lock().await;
                        snap.shuffle = shuffle;
                        let _ = tx_clone.send(CoreEvent::PlaybackUpdated(snap.clone())).await;
                    }
                    PlayerEvent::RepeatChanged { context, track } => {
                        let mut snap = state_clone.lock().await;
                        snap.repeat_mode = if track {
                            RepeatMode::Track
                        } else if context {
                            RepeatMode::Context
                        } else {
                            RepeatMode::Off
                        };
                        let _ = tx_clone.send(CoreEvent::PlaybackUpdated(snap.clone())).await;
                    }
                    _ => {}
                }
            }
        });

        let _ = spirc.activate();
        let _ = event_tx
            .send(CoreEvent::PlayerConnectionChanged(
                ConnectionState::Connected {
                    username: username.clone(),
                },
            ))
            .await;

        Ok(Self {
            spirc,
            session,
            username,
            state,
        })
    }

    pub fn username(&self) -> &str {
        &self.username
    }

    pub fn session(&self) -> Session {
        self.session.clone()
    }

    pub async fn play_tracks(
        &self,
        tracks: Vec<Track>,
        start_index: usize,
        context_uri: Option<String>,
        shuffle: bool,
    ) -> Result<()> {
        if tracks.is_empty() {
            return Ok(());
        }
        let idx = start_index.min(tracks.len() - 1);
        let selected_uri = tracks[idx].uri.clone();

        // Direct playlist/album/artist context rows (e.g. from `-p` playlist search)
        if selected_uri.starts_with("spotify:playlist:")
            || selected_uri.starts_with("spotify:album:")
            || selected_uri.starts_with("spotify:artist:")
        {
            return self.play_uri(&selected_uri);
        }

        {
            let mut snap = self.state.lock().await;
            snap.queue = tracks.clone();
            snap.queue_index = Some(idx);
            snap.shuffle = shuffle;
        }

        let _ = self.spirc.activate();

        // If playing inside a playlist context, load the native Spotify playlist context
        // starting at the selected track URI so full queue & shuffle work seamlessly.
        if let Some(ctx) = context_uri {
            let playing_track = if shuffle {
                None
            } else {
                Some(PlayingTrack::Uri(selected_uri))
            };
            let req = LoadRequest::from_context_uri(
                ctx,
                LoadRequestOptions {
                    start_playing: true,
                    playing_track,
                    ..Default::default()
                },
            );
            self.spirc
                .load(req)
                .map_err(|e| anyhow!("Failed to load playlist context into player: {e}"))?;
            if shuffle {
                let _ = self.spirc.shuffle(true);
            }
            let _ = self.spirc.play();
            return Ok(());
        }

        // Otherwise load a bounded window of tracks around `idx` so even 3,000+ Liked Songs
        // start instantaneously with minimal payload size.
        let end = (idx + MAX_TRACK_WINDOW).min(tracks.len());
        let start = idx.saturating_sub(25);
        let relative_idx = idx - start;
        let uris: Vec<String> = tracks[start..end].iter().map(|t| t.uri.clone()).collect();

        let req = LoadRequest::from_tracks(
            uris,
            LoadRequestOptions {
                start_playing: true,
                playing_track: Some(PlayingTrack::Index(relative_idx as u32)),
                ..Default::default()
            },
        );
        self.spirc
            .load(req)
            .map_err(|e| anyhow!("Failed to load tracks into player: {e}"))?;
        if shuffle {
            let _ = self.spirc.shuffle(true);
        }
        let _ = self.spirc.play();
        Ok(())
    }

    pub async fn set_shuffle(&self, shuffle: bool) -> Result<()> {
        {
            let mut snap = self.state.lock().await;
            snap.shuffle = shuffle;
        }
        self.spirc
            .shuffle(shuffle)
            .map_err(|e| anyhow!("shuffle failed: {e}"))
    }

    pub async fn set_repeat(&self, mode: RepeatMode) -> Result<()> {
        {
            let mut snap = self.state.lock().await;
            snap.repeat_mode = mode;
        }
        match mode {
            RepeatMode::Off => {
                let _ = self.spirc.repeat_track(false);
                self.spirc
                    .repeat(false)
                    .map_err(|e| anyhow!("repeat failed: {e}"))
            }
            RepeatMode::Context => {
                let _ = self.spirc.repeat_track(false);
                self.spirc
                    .repeat(true)
                    .map_err(|e| anyhow!("repeat failed: {e}"))
            }
            RepeatMode::Track => {
                let _ = self.spirc.repeat(true);
                self.spirc
                    .repeat_track(true)
                    .map_err(|e| anyhow!("repeat_track failed: {e}"))
            }
        }
    }

    pub fn play_uri(&self, raw: &str) -> Result<()> {
        let uri = normalize_spotify_uri(raw)?;
        let _ = self.spirc.activate();
        let options = LoadRequestOptions {
            start_playing: true,
            ..Default::default()
        };
        let req = if uri.starts_with("spotify:track:") || uri.starts_with("spotify:episode:") {
            LoadRequest::from_tracks(vec![uri], options)
        } else {
            LoadRequest::from_context_uri(uri, options)
        };
        self.spirc
            .load(req)
            .map_err(|e| anyhow!("Failed to load URI into player: {e}"))?;
        let _ = self.spirc.play();
        Ok(())
    }

    pub fn toggle_play_pause(&self) -> Result<()> {
        self.spirc
            .play_pause()
            .map_err(|e| anyhow!("play_pause failed: {e}"))
    }

    pub fn next(&self) -> Result<()> {
        self.spirc
            .next()
            .map_err(|e| anyhow!("next track failed: {e}"))
    }

    pub fn prev(&self) -> Result<()> {
        self.spirc
            .prev()
            .map_err(|e| anyhow!("prev track failed: {e}"))
    }

    pub fn seek_ms(&self, position_ms: u32) -> Result<()> {
        self.spirc
            .set_position_ms(position_ms)
            .map_err(|e| anyhow!("seek failed: {e}"))
    }

    pub async fn set_volume(&self, normalized: f32) -> Result<()> {
        let clamped = normalized.clamp(0.0, 1.0);
        let raw = (clamped * u16::MAX as f32).round() as u16;
        {
            let mut snap = self.state.lock().await;
            snap.volume = clamped;
        }
        self.spirc
            .set_volume(raw)
            .map_err(|e| anyhow!("set_volume failed: {e}"))
    }

    pub fn shutdown(&self) {
        let _ = self.spirc.shutdown();
    }
}

/// Fetches ALL tracks of ANY playlist (including Spotify editorial / third-party 403 playlists)
/// directly via librespot's authenticated `spclient` protocol, streaming chunks progressively.
pub async fn fetch_playlist_via_librespot(
    session: Session,
    playlist_id: &str,
    event_tx: &Sender<CoreEvent>,
    cancel_gen: &Arc<AtomicU64>,
    my_gen: u64,
) -> Result<Vec<Track>> {
    let sp_id = SpotifyId::from_base62(playlist_id)
        .map_err(|e| anyhow!("Invalid playlist base62 ID: {e}"))?;
    let pl_uri = SpotifyUri::Playlist {
        user: None,
        id: sp_id,
    };

    let pl = LibrespotPlaylist::get(&session, &pl_uri)
        .await
        .map_err(|e| anyhow!("librespot Playlist::get failed: {e}"))?;

    let item_uris: Vec<SpotifyUri> = pl
        .contents
        .items
        .iter()
        .map(|it| it.id.clone())
        .filter(|u| matches!(u, SpotifyUri::Track { .. } | SpotifyUri::Episode { .. }))
        .collect();

    let total = item_uris.len();
    if total == 0 {
        return Ok(Vec::new());
    }

    let mut all_tracks = Vec::with_capacity(total);
    let mut first_batch = true;

    // Resolve metadata concurrently in chunks of 20 while preserving exact playlist order
    for chunk in item_uris.chunks(20) {
        if cancel_gen.load(Ordering::Relaxed) != my_gen {
            break;
        }

        let mut set = JoinSet::new();
        for (idx, uri) in chunk.iter().cloned().enumerate() {
            let sess = session.clone();
            set.spawn(async move {
                let resolved = resolve_single_uri(&sess, &uri).await;
                (idx, resolved)
            });
        }

        let mut ordered: Vec<(usize, Option<Track>)> = Vec::with_capacity(chunk.len());
        while let Some(joined) = set.join_next().await {
            if let Ok(pair) = joined {
                ordered.push(pair);
            }
        }
        ordered.sort_by_key(|(idx, _)| *idx);

        let batch: Vec<Track> = ordered.into_iter().filter_map(|(_, t)| t).collect();
        if batch.is_empty() {
            continue;
        }

        all_tracks.extend(batch.clone());
        if cancel_gen.load(Ordering::Relaxed) != my_gen {
            break;
        }

        if first_batch {
            first_batch = false;
            let _ = event_tx
                .send(CoreEvent::PlaylistTracksLoaded {
                    playlist_id: playlist_id.to_string(),
                    tracks: batch,
                    total,
                })
                .await;
        } else {
            let _ = event_tx
                .send(CoreEvent::PlaylistTracksAppended {
                    playlist_id: playlist_id.to_string(),
                    tracks: batch,
                    total,
                })
                .await;
        }
    }

    Ok(all_tracks)
}

async fn resolve_single_uri(session: &Session, uri: &SpotifyUri) -> Option<Track> {
    let uri_str = uri.to_uri().ok()?;
    let id = uri.to_id().ok()?;

    match uri {
        SpotifyUri::Track { .. } => {
            let meta = LibrespotTrack::get(session, uri).await.ok()?;
            let artists = meta
                .artists
                .0
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let cover_url = meta.album.covers.last().and_then(|c| {
                let hex = c.id.to_string();
                (!hex.is_empty()).then(|| format!("https://i.scdn.co/image/{hex}"))
            });
            Some(Track {
                id,
                uri: uri_str,
                name: meta.name,
                artists,
                album: meta.album.name,
                duration_ms: meta.duration.max(0) as u32,
                cover_url,
            })
        }
        SpotifyUri::Episode { .. } => {
            let ep = LibrespotEpisode::get(session, uri).await.ok()?;
            Some(Track {
                id,
                uri: uri_str,
                name: ep.name,
                artists: ep.show_name,
                album: "Podcast".to_string(),
                duration_ms: ep.duration.max(0) as u32,
                cover_url: None,
            })
        }
        _ => None,
    }
}

fn track_from_audio_item(item: &AudioItem) -> Track {
    let (artists, album) = match &item.unique_fields {
        UniqueFields::Track { artists, album, .. } => {
            let names = artists
                .0
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            (names, album.clone())
        }
        UniqueFields::Episode { show_name, .. } => (show_name.clone(), "Podcast".to_string()),
        UniqueFields::Local { artists, album, .. } => (
            artists.clone().unwrap_or_default(),
            album.clone().unwrap_or_default(),
        ),
    };

    let cover_url = item.covers.first().map(|c| c.url.clone());
    let id = item
        .uri
        .rsplit(':')
        .next()
        .unwrap_or(&item.uri)
        .to_string();

    Track {
        id,
        uri: item.uri.clone(),
        name: item.name.clone(),
        artists,
        album,
        duration_ms: item.duration_ms,
        cover_url,
    }
}

/// Accepts `spotify:track:...`, `https://open.spotify.com/track/...`, or bare 22-char track ID.
fn normalize_spotify_uri(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Порожній Spotify URI або посилання"));
    }
    if trimmed.starts_with("spotify:") {
        return Ok(trimmed.to_string());
    }
    if let Ok(parsed) = url::Url::parse(trimmed) {
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.collect())
            .unwrap_or_default();
        if segments.len() >= 2 {
            let kind = segments[segments.len() - 2];
            let id = segments[segments.len() - 1];
            if matches!(kind, "track" | "album" | "playlist" | "artist" | "episode")
                && !id.is_empty()
            {
                return Ok(format!("spotify:{kind}:{id}"));
            }
        }
    }
    if trimmed.len() == 22 && trimmed.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Ok(format!("spotify:track:{trimmed}"));
    }
    Err(anyhow!(
        "Невірний формат. Вставте посилання open.spotify.com/... або spotify:track:..."
    ))
}

#[cfg(test)]
mod tests {
    use super::normalize_spotify_uri;

    #[test]
    fn normalizes_urls_uris_and_ids() {
        assert_eq!(
            normalize_spotify_uri("spotify:track:4cOdK2wGLETKBW3PvgPWqT").unwrap(),
            "spotify:track:4cOdK2wGLETKBW3PvgPWqT"
        );
        assert_eq!(
            normalize_spotify_uri(
                "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT?si=abc123"
            )
            .unwrap(),
            "spotify:track:4cOdK2wGLETKBW3PvgPWqT"
        );
        assert_eq!(
            normalize_spotify_uri("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M")
                .unwrap(),
            "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"
        );
        assert_eq!(
            normalize_spotify_uri("4cOdK2wGLETKBW3PvgPWqT").unwrap(),
            "spotify:track:4cOdK2wGLETKBW3PvgPWqT"
        );
        assert!(normalize_spotify_uri("not a valid uri").is_err());
    }
}
