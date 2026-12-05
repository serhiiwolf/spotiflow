use crate::config::AppConfig;
use crate::models::{ConnectionState, CoreEvent, PlaybackSnapshot, Track};
use anyhow::{anyhow, Result};
use async_channel::Sender;
use librespot::{
    connect::{ConnectConfig, LoadRequest, LoadRequestOptions, PlayingTrack, Spirc},
    core::{
        authentication::Credentials,
        cache::Cache,
        config::SessionConfig,
        session::Session,
    },
    metadata::audio::{AudioItem, UniqueFields},
    oauth::OAuthClientBuilder,
    playback::{
        audio_backend,
        config::{AudioFormat, Bitrate, PlayerConfig},
        mixer::{self, MixerConfig},
        player::{Player, PlayerEvent},
    },
};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

const AUDIO_CACHE_LIMIT_BYTES: u64 = 256 * 1024 * 1024; // 256 MB bounded disk cache
const LIBRESPOT_REDIRECT_URI: &str = "http://127.0.0.1:8898/login";

pub struct NativePlayer {
    spirc: Spirc,
    username: String,
    state: Arc<Mutex<PlaybackSnapshot>>,
}

impl NativePlayer {
    pub async fn connect(
        config: &AppConfig,
        event_tx: Sender<CoreEvent>,
    ) -> Result<Self> {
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
                        "Відкрито браузер для авторизації аудіо-плеєра Spotify (PKCE)...".to_string(),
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
            username,
            state,
        })
    }

    pub fn username(&self) -> &str {
        &self.username
    }

    pub async fn play_tracks(&self, tracks: Vec<Track>, start_index: usize) -> Result<()> {
        if tracks.is_empty() {
            return Ok(());
        }
        let idx = start_index.min(tracks.len() - 1);
        let uris: Vec<String> = tracks.iter().map(|t| t.uri.clone()).collect();

        {
            let mut snap = self.state.lock().await;
            snap.queue = tracks;
            snap.queue_index = Some(idx);
        }

        let _ = self.spirc.activate();
        let req = LoadRequest::from_tracks(
            uris,
            LoadRequestOptions {
                start_playing: true,
                playing_track: Some(PlayingTrack::Index(idx as u32)),
                ..Default::default()
            },
        );
        self.spirc
            .load(req)
            .map_err(|e| anyhow!("Failed to load tracks into player: {e}"))?;
        let _ = self.spirc.play();
        Ok(())
    }

    pub fn play_uri(&self, raw: &str) -> Result<()> {
        let uri = normalize_spotify_uri(raw)?;
        let _ = self.spirc.activate();
        let options = LoadRequestOptions {
            start_playing: true,
            ..Default::default()
        };
        let req = if uri.starts_with("spotify:track:") {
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
            if matches!(kind, "track" | "album" | "playlist" | "artist" | "episode") && !id.is_empty() {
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
