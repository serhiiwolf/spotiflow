use crate::audio_output::{AudioOutputControl, DynamicRodioSink};
use crate::audio_viz::AudioVizTap;
use crate::config::AppConfig;
use crate::models::{
    ArtistAlbum, ArtistProfile, ArtistSummary, ConnectionState, CoreEvent, HomeMix, HomeMixSource,
    PlaybackSnapshot, RepeatMode, TopArtist, Track,
};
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
        album::AlbumType,
        audio::{AudioItem, UniqueFields},
        Album as LibrespotAlbum, Artist as LibrespotArtist, Episode as LibrespotEpisode, Metadata,
        Playlist as LibrespotPlaylist, Track as LibrespotTrack,
    },
    oauth::OAuthClientBuilder,
    playback::{
        config::{AudioFormat, Bitrate, PlayerConfig},
        mixer::{self, MixerConfig},
        player::{Player, PlayerEvent},
    },
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc::UnboundedSender, Mutex};
use tokio::task::{JoinHandle, JoinSet};

const AUDIO_CACHE_LIMIT_BYTES: u64 = 256 * 1024 * 1024; // 256 MB bounded disk cache
const LIBRESPOT_REDIRECT_URI: &str = "http://127.0.0.1:8898/login";
const MAX_TRACK_WINDOW: usize = 250;

/// Returns true when a `librespot` / `Spirc` error indicates a dead command channel or
/// invalidated session (e.g. after a long pause, idle disconnect, or sleep/wake), so the
/// core loop can transparently reconnect and retry the command.
pub fn is_recoverable_player_error(err: &anyhow::Error) -> bool {
    let msg = err.to_string().to_lowercase();
    msg.contains("channel closed")
        || msg.contains("session")
        || msg.contains("disconnected")
        || msg.contains("shutdown")
        || msg.contains("broken pipe")
        || msg.contains("not connected")
}

pub enum PlayerInternalEvent {
    Disconnected(u64),
    TrackChanged(u64, Track),
    EndOfTrack(u64),
    PlaybackStateChanged(u64, bool),
}

pub struct NativePlayer {
    spirc: Spirc,
    session: Session,
    username: String,
    state: Arc<Mutex<PlaybackSnapshot>>,
    conn_id: u64,
    alive: Arc<AtomicBool>,
    player_events_handle: JoinHandle<()>,
}

impl NativePlayer {
    pub async fn connect(
        config: &AppConfig,
        event_tx: Sender<CoreEvent>,
        viz_tap: Arc<AudioVizTap>,
        audio_output: Arc<AudioOutputControl>,
        initial_volume: f32,
        initial_snapshot: Option<PlaybackSnapshot>,
        conn_id: u64,
        internal_tx: UnboundedSender<PlayerInternalEvent>,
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
        let clamped_vol = initial_volume.clamp(0.0, 1.0);
        let mut connect_config = ConnectConfig::default();
        connect_config.name = config.device_name.clone();
        connect_config.initial_volume = (clamped_vol * u16::MAX as f32).round() as u16;

        let cache_root = config.librespot_cache_dir();
        let creds_path = crate::secrets::librespot_credentials_path(config);
        let audio_cache = cache_root.join("audio");
        let cache = Cache::new(
            Some(&cache_root),
            Some(&cache_root),
            Some(&audio_cache),
            Some(AUDIO_CACHE_LIMIT_BYTES),
        )
        .map_err(|e| anyhow!("Failed to initialize librespot cache: {e}"))?;

        let cached_credentials = crate::secrets::load_librespot_credentials(&creds_path)
            .and_then(|json| serde_json::from_str::<Credentials>(&json).ok())
            .or_else(|| cache.credentials());

        let credentials = match cached_credentials {
            Some(cached) => cached,
            None => {
                let _ = event_tx
                    .send(CoreEvent::StatusMessage(
                        "Opened browser for Spotify audio player authorization (PKCE)..."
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

        let mixer_builder =
            mixer::find(None).ok_or_else(|| anyhow!("No software mixer available"))?;
        let mixer = mixer_builder(MixerConfig::default())
            .map_err(|e| anyhow!("Failed to initialize audio mixer: {e}"))?;

        let session = Session::new(session_config, Some(cache));
        let tap_for_sink = viz_tap.clone();
        let output_for_sink = audio_output.clone();
        let soft_vol_for_sink = Arc::new(std::sync::Mutex::new(mixer.get_soft_volume()));
        let player = Player::new(
            player_config,
            session.clone(),
            mixer.get_soft_volume(),
            move || {
                Box::new(DynamicRodioSink::new(
                    output_for_sink.clone(),
                    tap_for_sink.clone(),
                    soft_vol_for_sink.clone(),
                    audio_format,
                ))
            },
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

        // Move reusable credentials written by librespot into the OS keyring and remove the file.
        if let Ok(creds_json) = std::fs::read_to_string(&creds_path) {
            if let Err(e) = crate::secrets::save_librespot_credentials(&creds_json, &creds_path) {
                tracing::warn!("Failed to persist librespot credentials in OS keyring: {e}");
            }
        }

        // Spawn Spotify Connect event loop and watch for unexpected termination (e.g. idle pause disconnect)
        let alive = Arc::new(AtomicBool::new(true));
        let alive_for_task = alive.clone();
        let disc_tx = internal_tx.clone();
        tokio::spawn(async move {
            spirc_task.await;
            alive_for_task.store(false, Ordering::SeqCst);
            let _ = disc_tx.send(PlayerInternalEvent::Disconnected(conn_id));
        });

        let mut seed_snap = initial_snapshot.unwrap_or_default();
        seed_snap.volume = clamped_vol;
        seed_snap.is_playing = false;
        seed_snap.is_loading = false;
        let state = Arc::new(Mutex::new(seed_snap));
        let state_clone = state.clone();
        let tx_clone = event_tx.clone();
        let viz_tap_ev = viz_tap.clone();

        // Forward librespot PlayerEvents to GPUI via async_channel
        let player_events_handle = tokio::spawn(async move {
            while let Some(ev) = player_events.recv().await {
                match ev {
                    PlayerEvent::TrackChanged { audio_item } => {
                        let track = track_from_audio_item(&audio_item);
                        let mut snap = state_clone.lock().await;
                        snap.duration_ms = track.duration_ms;
                        if let Some(pos) = find_queue_index(&snap.queue, snap.queue_index, &track) {
                            snap.queue_index = Some(pos);
                        } else {
                            snap.queue = vec![track.clone()];
                            snap.queue_index = Some(0);
                        }
                        snap.current_track = Some(track.clone());
                        snap.is_loading = false;
                        let _ = internal_tx.send(PlayerInternalEvent::TrackChanged(conn_id, track));
                        let _ = tx_clone.send(CoreEvent::PlaybackUpdated(snap.clone())).await;
                    }
                    PlayerEvent::EndOfTrack { .. } => {
                        let _ = internal_tx.send(PlayerInternalEvent::EndOfTrack(conn_id));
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
                        viz_tap_ev.update_waveform_position(position_ms, snap.duration_ms);
                        let _ = internal_tx.send(PlayerInternalEvent::PlaybackStateChanged(conn_id, true));
                        let _ = tx_clone.send(CoreEvent::PlaybackUpdated(snap.clone())).await;
                    }
                    PlayerEvent::Paused { position_ms, .. } => {
                        let mut snap = state_clone.lock().await;
                        snap.is_playing = false;
                        snap.is_loading = false;
                        snap.position_ms = position_ms;
                        viz_tap_ev.update_waveform_position(position_ms, snap.duration_ms);
                        let _ = internal_tx.send(PlayerInternalEvent::PlaybackStateChanged(conn_id, false));
                        let _ = tx_clone.send(CoreEvent::PlaybackUpdated(snap.clone())).await;
                    }
                    PlayerEvent::Stopped { .. } => {
                        let mut snap = state_clone.lock().await;
                        snap.is_playing = false;
                        snap.is_loading = false;
                        snap.position_ms = 0;
                        let _ = internal_tx.send(PlayerInternalEvent::PlaybackStateChanged(conn_id, false));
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
                        viz_tap_ev.update_waveform_position(position_ms, duration_ms);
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
            conn_id,
            alive,
            player_events_handle,
        })
    }

    pub fn username(&self) -> &str {
        &self.username
    }

    pub fn session(&self) -> Session {
        self.session.clone()
    }

    pub fn conn_id(&self) -> u64 {
        self.conn_id
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst) && !self.session.is_invalid()
    }

    pub async fn snapshot(&self) -> PlaybackSnapshot {
        self.state.lock().await.clone()
    }

    pub async fn play_tracks(
        &self,
        tracks: Vec<Track>,
        start_index: usize,
        context_uri: Option<String>,
        shuffle: bool,
    ) -> Result<()> {
        self.play_tracks_with_options(tracks, start_index, context_uri, shuffle, 0, true)
            .await
    }

    pub async fn play_tracks_with_options(
        &self,
        tracks: Vec<Track>,
        start_index: usize,
        context_uri: Option<String>,
        shuffle: bool,
        seek_to_ms: u32,
        start_playing: bool,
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
            return self.play_uri_with_options(&selected_uri, seek_to_ms, start_playing);
        }

        let _ = self.spirc.activate();

        // If playing inside a playlist context, load the native Spotify playlist context
        // starting at the selected track URI so full queue & shuffle work seamlessly.
        if let Some(ctx) = context_uri {
            let playing_track = if shuffle && seek_to_ms == 0 {
                None
            } else {
                Some(PlayingTrack::Uri(selected_uri))
            };
            let req = LoadRequest::from_context_uri(
                ctx,
                LoadRequestOptions {
                    start_playing,
                    seek_to: seek_to_ms,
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
            if start_playing {
                let _ = self.spirc.play();
            }
            let mut snap = self.state.lock().await;
            snap.queue = tracks;
            snap.queue_index = Some(idx);
            snap.shuffle = shuffle;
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
                start_playing,
                seek_to: seek_to_ms,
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
        if start_playing {
            let _ = self.spirc.play();
        }
        let mut snap = self.state.lock().await;
        snap.queue = tracks;
        snap.queue_index = Some(idx);
        snap.shuffle = shuffle;
        Ok(())
    }

    pub async fn set_shuffle(&self, shuffle: bool) -> Result<()> {
        self.spirc
            .shuffle(shuffle)
            .map_err(|e| anyhow!("shuffle failed: {e}"))?;
        let mut snap = self.state.lock().await;
        snap.shuffle = shuffle;
        Ok(())
    }

    pub async fn set_repeat(&self, mode: RepeatMode) -> Result<()> {
        let res = match mode {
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
        };
        res?;
        let mut snap = self.state.lock().await;
        snap.repeat_mode = mode;
        Ok(())
    }

    pub fn play_uri(&self, raw: &str) -> Result<()> {
        self.play_uri_with_options(raw, 0, true)
    }

    pub fn play_uri_with_options(
        &self,
        raw: &str,
        seek_to_ms: u32,
        start_playing: bool,
    ) -> Result<()> {
        let uri = normalize_spotify_uri(raw)?;
        let _ = self.spirc.activate();
        let options = LoadRequestOptions {
            start_playing,
            seek_to: seek_to_ms,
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
        if start_playing {
            let _ = self.spirc.play();
        }
        Ok(())
    }

    pub fn toggle_play_pause(&self) -> Result<()> {
        self.spirc
            .play_pause()
            .map_err(|e| anyhow!("play_pause failed: {e}"))
    }

    pub fn play(&self) -> Result<()> {
        self.spirc
            .play()
            .map_err(|e| anyhow!("play failed: {e}"))
    }

    pub fn pause(&self) -> Result<()> {
        self.spirc
            .pause()
            .map_err(|e| anyhow!("pause failed: {e}"))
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
        self.spirc
            .set_volume(raw)
            .map_err(|e| anyhow!("set_volume failed: {e}"))?;
        let mut snap = self.state.lock().await;
        snap.volume = clamped;
        Ok(())
    }

    pub async fn append_to_queue_state(&self, extra: Vec<Track>) -> PlaybackSnapshot {
        let mut snap = self.state.lock().await;
        for t in extra {
            if !snap.queue.iter().any(|existing| existing.uri == t.uri) {
                snap.queue.push(t);
            }
        }
        snap.clone()
    }

    pub async fn play_next_in_queue_state(&self, track: Track) -> PlaybackSnapshot {
        let mut snap = self.state.lock().await;
        apply_play_next(&mut snap, track);
        snap.clone()
    }

    pub async fn replace_queue_state(&self, tracks: Vec<Track>) -> PlaybackSnapshot {
        let mut snap = self.state.lock().await;
        if !tracks.is_empty() {
            let pos = snap
                .current_track
                .as_ref()
                .and_then(|cur| find_queue_index(&tracks, None, cur));
            snap.queue = tracks;
            snap.queue_index = pos.or(Some(0));
        }
        snap.clone()
    }

    pub async fn remove_from_queue_state(
        &self,
        queue_offset: usize,
    ) -> (Option<Track>, PlaybackSnapshot) {
        let mut snap = self.state.lock().await;
        let base = snap.queue_index.unwrap_or(0);
        // Never remove the currently playing track (offset 0)
        if queue_offset > 0 {
            let abs_idx = base.saturating_add(queue_offset);
            if abs_idx < snap.queue.len() {
                let removed = snap.queue.remove(abs_idx);
                return (Some(removed), snap.clone());
            }
        }
        (None, snap.clone())
    }

    pub async fn move_queue_item_state(
        &self,
        from_offset: usize,
        to_offset: usize,
    ) -> (bool, PlaybackSnapshot) {
        let mut snap = self.state.lock().await;
        let moved = apply_move_queue_item(&mut snap, from_offset, to_offset);
        (moved, snap.clone())
    }

    pub async fn clear_upcoming_queue_state(&self) -> PlaybackSnapshot {
        let mut snap = self.state.lock().await;
        if let Some(cur_idx) = snap.queue_index {
            let keep = (cur_idx + 1).min(snap.queue.len());
            snap.queue.truncate(keep);
        } else if !snap.queue.is_empty() {
            snap.queue.truncate(1);
        }
        snap.clone()
    }

    pub fn shutdown(&self) {
        self.alive.store(false, Ordering::SeqCst);
        self.player_events_handle.abort();
        let _ = self.spirc.shutdown();
    }
}

/// Resolves an official personalized Spotify Radio / Inspired-By Mix playlist for `seed`
/// using librespot's authenticated `spclient.get_radio_for_track` (`/inspiredby-mix/v2/seed_to_playlist/...`)
/// and enriches its title, description, track count, and cover image via `Playlist::get`.
pub async fn resolve_radio_mix_via_librespot(
    session: &Session,
    seed: &Track,
    seed_badge: String,
    tag_label: String,
    monogram: String,
    source: HomeMixSource,
) -> Option<HomeMix> {
    let sp_id = SpotifyId::from_base62(&seed.id).ok()?;
    let sp_uri = if seed.uri.starts_with("spotify:episode:") {
        SpotifyUri::Episode { id: sp_id }
    } else {
        SpotifyUri::Track { id: sp_id }
    };
    let raw_bytes = session.spclient().get_radio_for_track(&sp_uri).await.ok()?;
    let raw_json = std::str::from_utf8(&raw_bytes).ok()?;
    let playlist_id = extract_first_playlist_id(raw_json)?;
    let playlist_uri = format!("spotify:playlist:{playlist_id}");

    let primary_artist = seed
        .artists
        .split(',')
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Spotify");
    let fallback_title = format!("{} Radio", seed.name);
    let fallback_subtitle = format!("Seed: {primary_artist} · {}", seed.name);

    let Ok(pl_sp_id) = SpotifyId::from_base62(&playlist_id) else {
        return Some(HomeMix {
            playlist_id,
            playlist_uri,
            title: fallback_title,
            subtitle: fallback_subtitle,
            seed_badge,
            tag_label,
            monogram,
            track_count: 50,
            cover_url: seed.cover_url.clone(),
            source,
        });
    };

    let pl_uri = SpotifyUri::Playlist {
        user: None,
        id: pl_sp_id,
    };

    if let Ok(pl) = LibrespotPlaylist::get(session, &pl_uri).await {
        let title = if pl.attributes.name.trim().is_empty() {
            fallback_title
        } else {
            pl.attributes.name.trim().to_string()
        };

        let cleaned_desc = strip_html_entities(&pl.attributes.description);
        let subtitle = if cleaned_desc.is_empty() {
            fallback_subtitle
        } else {
            format!("Seed: {primary_artist} · {cleaned_desc}")
        };

        let track_count = (pl.contents.items.len() as u32)
            .max(pl.length.max(0) as u32)
            .max(1);

        let cover_url = extract_playlist_cover_url(&pl).or_else(|| seed.cover_url.clone());

        return Some(HomeMix {
            playlist_id,
            playlist_uri,
            title,
            subtitle,
            seed_badge,
            tag_label,
            monogram,
            track_count,
            cover_url,
            source,
        });
    }

    Some(HomeMix {
        playlist_id,
        playlist_uri,
        title: fallback_title,
        subtitle: fallback_subtitle,
        seed_badge,
        tag_label,
        monogram,
        track_count: 50,
        cover_url: seed.cover_url.clone(),
        source,
    })
}

/// Resolves an official personalized Spotify Artist Radio playlist via `librespot` spclient
/// (`/inspiredby-mix/v2/seed_to_playlist/spotify:artist:...`).
pub async fn resolve_artist_radio_via_librespot(
    session: &Session,
    artist: &TopArtist,
    seed_badge: String,
    tag_label: String,
    monogram: String,
) -> Option<HomeMix> {
    let sp_id = SpotifyId::from_base62(&artist.id).ok()?;
    let sp_uri = SpotifyUri::Artist { id: sp_id };
    let raw_bytes = session.spclient().get_radio_for_track(&sp_uri).await.ok()?;
    let raw_json = std::str::from_utf8(&raw_bytes).ok()?;
    let playlist_id = extract_first_playlist_id(raw_json)?;
    let playlist_uri = format!("spotify:playlist:{playlist_id}");

    let fallback_title = format!("{} Radio", artist.name);
    let fallback_subtitle = format!("Artist Radio · {}", artist.name);

    if let Ok(pl_sp_id) = SpotifyId::from_base62(&playlist_id) {
        let pl_uri = SpotifyUri::Playlist {
            user: None,
            id: pl_sp_id,
        };
        if let Ok(pl) = LibrespotPlaylist::get(session, &pl_uri).await {
            let title = if pl.attributes.name.trim().is_empty() {
                fallback_title
            } else {
                pl.attributes.name.trim().to_string()
            };
            let cleaned_desc = strip_html_entities(&pl.attributes.description);
            let subtitle = if cleaned_desc.is_empty() {
                fallback_subtitle
            } else {
                cleaned_desc
            };
            let cover_url = extract_playlist_cover_url(&pl).or_else(|| artist.image_url.clone());
            let track_count = pl.contents.items.len() as u32;
            return Some(HomeMix {
                playlist_id,
                playlist_uri,
                title,
                subtitle,
                seed_badge,
                tag_label,
                monogram,
                track_count,
                cover_url,
                source: HomeMixSource::TopArtist,
            });
        }
    }

    Some(HomeMix {
        playlist_id,
        playlist_uri,
        title: fallback_title,
        subtitle: fallback_subtitle,
        seed_badge,
        tag_label,
        monogram,
        track_count: 50,
        cover_url: artist.image_url.clone(),
        source: HomeMixSource::TopArtist,
    })
}

/// Picks the best non-empty country top-tracks bucket (preferring `"US"` if present and non-empty,
/// otherwise the largest non-empty bucket).
pub(crate) fn select_country_top_tracks<T: Clone>(buckets: &[(String, Vec<T>)]) -> Vec<T> {
    if let Some((_, list)) = buckets
        .iter()
        .find(|(c, list)| c.eq_ignore_ascii_case("US") && !list.is_empty())
    {
        return list.clone();
    }
    buckets
        .iter()
        .filter(|(_, list)| !list.is_empty())
        .max_by_key(|(_, list)| list.len())
        .map(|(_, list)| list.clone())
        .unwrap_or_default()
}

/// Deduplicates artist albums by case-insensitive title and orders newest release year first.
pub(crate) fn dedup_and_sort_artist_albums(albums: Vec<ArtistAlbum>) -> Vec<ArtistAlbum> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for al in albums {
        let key = format!(
            "{}::{}",
            al.name.trim().to_lowercase(),
            al.album_type.trim().to_uppercase()
        );
        if !al.name.trim().is_empty() && seen.insert(key) {
            out.push(al);
        }
    }
    out.sort_by(|a, b| {
        let ya = a.release_year.parse::<u32>().unwrap_or(0);
        let yb = b.release_year.parse::<u32>().unwrap_or(0);
        yb.cmp(&ya)
    });
    out
}

fn image_url_from_librespot(images: &librespot::metadata::image::Images) -> Option<String> {
    images
        .0
        .iter()
        .rev()
        .find_map(|img| {
            let hex = img.id.to_string();
            (!hex.is_empty()).then(|| format!("https://i.scdn.co/image/{hex}"))
        })
}

/// Resolves a full `ArtistProfile` (portrait, top tracks, discography, related artists)
/// directly via `librespot::metadata::Artist::get`, bypassing Spotify 2026 Dev Mode Web API limits.
pub async fn fetch_artist_profile_via_librespot(
    session: &Session,
    seed: &ArtistSummary,
) -> Option<ArtistProfile> {
    let sp_id = SpotifyId::from_base62(&seed.id).ok()?;
    let sp_uri = SpotifyUri::Artist { id: sp_id };
    let meta = LibrespotArtist::get(session, &sp_uri).await.ok()?;

    let portrait_url = image_url_from_librespot(&meta.portrait_group)
        .or_else(|| image_url_from_librespot(&meta.portraits))
        .or_else(|| seed.image_url.clone());

    let artist = ArtistSummary {
        id: seed.id.clone(),
        uri: seed.uri.clone(),
        name: if meta.name.trim().is_empty() {
            seed.name.clone()
        } else {
            meta.name.clone()
        },
        image_url: portrait_url,
        genres: seed.genres.clone(),
        followers: seed.followers,
    };

    // 1. Top tracks (resolve up to 10 in parallel, preserving rank order)
    let buckets: Vec<(String, Vec<SpotifyUri>)> = meta
        .top_tracks
        .0
        .iter()
        .map(|b| (b.country.clone(), b.tracks.0.clone()))
        .collect();
    let top_uris: Vec<SpotifyUri> = select_country_top_tracks(&buckets)
        .into_iter()
        .take(10)
        .collect();

    let mut track_set = JoinSet::new();
    for (idx, uri) in top_uris.into_iter().enumerate() {
        let s = session.clone();
        track_set.spawn(async move { (idx, resolve_single_uri(&s, &uri).await) });
    }
    let mut ranked_tracks: Vec<(usize, Track)> = Vec::new();
    while let Some(res) = track_set.join_next().await {
        if let Ok((idx, Some(track))) = res {
            ranked_tracks.push((idx, track));
        }
    }
    ranked_tracks.sort_by_key(|(idx, _)| *idx);
    let top_tracks: Vec<Track> = ranked_tracks.into_iter().map(|(_, t)| t).collect();

    // 2. Discography (albums + singles, up to 12 unique releases resolved in parallel)
    let mut album_uris: Vec<(SpotifyUri, &'static str)> = Vec::new();
    for group in meta.albums.0.iter().take(8) {
        if let Some(uri) = group.0 .0.first() {
            album_uris.push((uri.clone(), "ALBUM"));
        }
    }
    for group in meta.singles.0.iter().take(6) {
        if let Some(uri) = group.0 .0.first() {
            album_uris.push((uri.clone(), "SINGLE"));
        }
    }

    let mut album_set = JoinSet::new();
    for (uri, default_type) in album_uris.into_iter().take(12) {
        let s = session.clone();
        album_set.spawn(async move {
            let al = LibrespotAlbum::get(&s, &uri).await.ok()?;
            let id = al.id.to_id().ok()?;
            let uri_str = al.id.to_uri().ok()?;
            let cover_url = image_url_from_librespot(&al.cover_group)
                .or_else(|| image_url_from_librespot(&al.covers));
            let year = al.date.year();
            let release_year = if year > 1900 {
                year.to_string()
            } else {
                "—".to_string()
            };
            let album_type = match al.album_type {
                AlbumType::SINGLE | AlbumType::EP => "SINGLE".to_string(),
                AlbumType::COMPILATION => "COMPILATION".to_string(),
                AlbumType::ALBUM => "ALBUM".to_string(),
                _ => default_type.to_string(),
            };
            Some(ArtistAlbum {
                id,
                uri: uri_str,
                name: al.name,
                release_year,
                album_type,
                cover_url,
            })
        });
    }
    let mut albums = Vec::new();
    while let Some(res) = album_set.join_next().await {
        if let Ok(Some(al)) = res {
            albums.push(al);
        }
    }
    let albums = dedup_and_sort_artist_albums(albums);

    // 3. Related artists (up to 8, resolving portraits in parallel if absent)
    let mut rel_set = JoinSet::new();
    for (idx, rel) in meta.related.0.into_iter().take(8).enumerate() {
        let s = session.clone();
        rel_set.spawn(async move {
            let id = rel.id.to_id().ok()?;
            let uri_str = rel.id.to_uri().ok()?;
            let mut name = rel.name;
            let mut image_url = image_url_from_librespot(&rel.portrait_group)
                .or_else(|| image_url_from_librespot(&rel.portraits));
            if name.trim().is_empty() || image_url.is_none() {
                if let Ok(full) = LibrespotArtist::get(&s, &rel.id).await {
                    if name.trim().is_empty() {
                        name = full.name;
                    }
                    if image_url.is_none() {
                        image_url = image_url_from_librespot(&full.portrait_group)
                            .or_else(|| image_url_from_librespot(&full.portraits));
                    }
                }
            }
            if name.trim().is_empty() {
                return None;
            }
            Some((
                idx,
                ArtistSummary {
                    id,
                    uri: uri_str,
                    name,
                    image_url,
                    genres: Vec::new(),
                    followers: None,
                },
            ))
        });
    }
    let mut rel_ranked = Vec::new();
    while let Some(res) = rel_set.join_next().await {
        if let Ok(Some(item)) = res {
            rel_ranked.push(item);
        }
    }
    rel_ranked.sort_by_key(|(idx, _)| *idx);
    let related_artists: Vec<ArtistSummary> = rel_ranked.into_iter().map(|(_, a)| a).collect();

    Some(ArtistProfile {
        artist,
        top_tracks,
        albums,
        related_artists,
    })
}

fn extract_playlist_cover_url(pl: &LibrespotPlaylist) -> Option<String> {
    for ps in pl.attributes.picture_sizes.iter() {
        let u = ps.url.trim();
        if u.starts_with("https://") {
            return Some(u.to_string());
        }
        if let Some(hex) = u.strip_prefix("spotify:image:") {
            if !hex.is_empty() {
                return Some(format!("https://i.scdn.co/image/{hex}"));
            }
        }
    }
    if let Some(u) = pl.attributes.format_attributes.get("image_url") {
        let u = u.trim();
        if u.starts_with("https://") {
            return Some(u.to_string());
        }
        if let Some(hex) = u.strip_prefix("spotify:image:") {
            if !hex.is_empty() {
                return Some(format!("https://i.scdn.co/image/{hex}"));
            }
        }
    }
    if pl.attributes.picture.len() == 16 || pl.attributes.picture.len() == 20 {
        let mut hex = String::with_capacity(pl.attributes.picture.len() * 2);
        for b in &pl.attributes.picture {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }
        return Some(format!("https://i.scdn.co/image/{hex}"));
    }
    None
}

fn extract_first_playlist_id(raw_json: &str) -> Option<String> {
    const PREFIX: &str = "spotify:playlist:";
    let mut rest = raw_json;
    while let Some(pos) = rest.find(PREFIX) {
        let after = &rest[pos + PREFIX.len()..];
        let id: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect();
        if id.len() >= 16 {
            return Some(id);
        }
        rest = after;
    }
    None
}

fn strip_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut tag_buf: Option<String> = None;
    for ch in input.chars() {
        match ch {
            '<' => {
                if let Some(buf) = tag_buf.take() {
                    out.push('<');
                    out.push_str(&buf);
                }
                tag_buf = Some(String::new());
            }
            '>' => {
                if tag_buf.take().is_none() {
                    out.push('>');
                }
            }
            c => {
                if let Some(ref mut buf) = tag_buf {
                    buf.push(c);
                } else {
                    out.push(c);
                }
            }
        }
    }
    if let Some(buf) = tag_buf {
        out.push('<');
        out.push_str(&buf);
    }
    out.replace("&amp;", "&")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
        .trim()
        .to_string()
}

/// Resolves up to `max_tracks` tracks from Spotify's personalized `spclient` radio
/// (`/inspiredby-mix/v2/seed_to_playlist/...`) for a given seed track.
pub async fn fetch_radio_tracks_via_librespot(
    session: &Session,
    seed: &Track,
    max_tracks: usize,
) -> Vec<Track> {
    let Ok(sp_id) = SpotifyId::from_base62(&seed.id) else {
        return Vec::new();
    };
    let sp_uri = if seed.uri.starts_with("spotify:episode:") {
        SpotifyUri::Episode { id: sp_id }
    } else {
        SpotifyUri::Track { id: sp_id }
    };
    let Ok(raw_bytes) = session.spclient().get_radio_for_track(&sp_uri).await else {
        return Vec::new();
    };
    let Ok(raw_json) = std::str::from_utf8(&raw_bytes) else {
        return Vec::new();
    };
    let Some(playlist_id) = extract_first_playlist_id(raw_json) else {
        return Vec::new();
    };
    let Ok(pl_sp_id) = SpotifyId::from_base62(&playlist_id) else {
        return Vec::new();
    };
    let pl_uri = SpotifyUri::Playlist {
        user: None,
        id: pl_sp_id,
    };
    let Ok(pl) = LibrespotPlaylist::get(session, &pl_uri).await else {
        return Vec::new();
    };

    let uris: Vec<SpotifyUri> = pl
        .contents
        .items
        .iter()
        .map(|it| it.id.clone())
        .filter(|u| matches!(u, SpotifyUri::Track { .. }))
        .take(max_tracks)
        .collect();

    let mut set = JoinSet::new();
    for (idx, uri) in uris.into_iter().enumerate() {
        let sess = session.clone();
        set.spawn(async move { (idx, resolve_single_uri(&sess, &uri).await) });
    }
    let mut ordered = Vec::new();
    while let Some(joined) = set.join_next().await {
        if let Ok(pair) = joined {
            ordered.push(pair);
        }
    }
    ordered.sort_by_key(|(idx, _)| *idx);
    ordered.into_iter().filter_map(|(_, t)| t).collect()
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

/// Fetch an album's tracklist directly via `librespot` metadata (works even without Web API).
pub async fn fetch_album_tracks_via_librespot(
    session: &Session,
    album_id: &str,
    fallback_album_name: &str,
    fallback_cover: Option<String>,
) -> Result<Vec<Track>> {
    let sp_id = SpotifyId::from_base62(album_id)
        .map_err(|_| anyhow!("Invalid album id '{album_id}'"))?;
    let album_uri = SpotifyUri::Album { id: sp_id };
    let al = LibrespotAlbum::get(session, &album_uri)
        .await
        .map_err(|e| anyhow!("Failed to fetch album metadata: {e}"))?;

    let album_name = if al.name.is_empty() {
        fallback_album_name.to_string()
    } else {
        al.name.clone()
    };
    let album_cover = image_url_from_librespot(&al.cover_group)
        .or_else(|| image_url_from_librespot(&al.covers))
        .or(fallback_cover);

    let track_uris: Vec<SpotifyUri> = al.tracks().take(80).cloned().collect();
    let mut set = JoinSet::new();
    for (idx, uri) in track_uris.into_iter().enumerate() {
        let s = session.clone();
        set.spawn(async move { (idx, resolve_single_uri(&s, &uri).await) });
    }

    let mut indexed = Vec::new();
    while let Some(res) = set.join_next().await {
        if let Ok((idx, Some(mut track))) = res {
            if track.album.is_empty() {
                track.album = album_name.clone();
            }
            if track.cover_url.is_none() {
                track.cover_url = album_cover.clone();
            }
            indexed.push((idx, track));
        }
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    Ok(indexed.into_iter().map(|(_, t)| t).collect())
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

/// Finds the best matching index for `track` inside `queue`, preferring the immediate
/// next/current/previous slots relative to `current_index` (handling duplicate tracks in a
/// playlist cleanly) and falling back to exact URI then relink-safe metadata matching.
pub(crate) fn find_queue_index(
    queue: &[Track],
    current_index: Option<usize>,
    track: &Track,
) -> Option<usize> {
    if let Some(cur) = current_index {
        if let Some(next_t) = queue.get(cur + 1) {
            if next_t.matches_playback(track) {
                return Some(cur + 1);
            }
        }
        if let Some(cur_t) = queue.get(cur) {
            if cur_t.matches_playback(track) {
                return Some(cur);
            }
        }
        if cur > 0 {
            if let Some(prev_t) = queue.get(cur - 1) {
                if prev_t.matches_playback(track) {
                    return Some(cur - 1);
                }
            }
        }
    }
    queue
        .iter()
        .position(|t| t.uri == track.uri)
        .or_else(|| queue.iter().position(|t| t.matches_playback(track)))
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
    if let Some(rest) = trimmed.strip_prefix("spotify:") {
        let mut parts = rest.split(':');
        if let (Some(kind), Some(id), None) = (parts.next(), parts.next(), parts.next()) {
            if matches!(kind, "track" | "album" | "playlist" | "artist" | "episode")
                && id.len() == 22
                && id.chars().all(|c| c.is_ascii_alphanumeric())
            {
                return Ok(trimmed.to_string());
            }
        }
    }
    if let Ok(parsed) = url::Url::parse(trimmed) {
        let host_ok = parsed
            .host_str()
            .is_some_and(|h| h.eq_ignore_ascii_case("open.spotify.com"));
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.collect())
            .unwrap_or_default();
        if host_ok && segments.len() >= 2 {
            let kind = segments[segments.len() - 2];
            let id = segments[segments.len() - 1];
            if matches!(kind, "track" | "album" | "playlist" | "artist" | "episode")
                && id.len() == 22
                && id.chars().all(|c| c.is_ascii_alphanumeric())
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
    use super::{
        apply_move_queue_item, apply_play_next, dedup_and_sort_artist_albums,
        extract_first_playlist_id, find_queue_index, is_recoverable_player_error,
        normalize_spotify_uri, select_country_top_tracks, strip_html_entities,
    };
    use crate::models::{ArtistAlbum, PlaybackSnapshot, Track};
    use anyhow::anyhow;

    fn sample_track(id: &str, name: &str, artists: &str, duration_ms: u32) -> Track {
        Track {
            id: id.to_string(),
            uri: format!("spotify:track:{id}"),
            name: name.to_string(),
            artists: artists.to_string(),
            album: "Test Album".to_string(),
            duration_ms,
            cover_url: None,
        }
    }

    #[test]
    fn queue_index_advances_and_handles_relinked_tracks() {
        let t1 = sample_track("aaa", "Nightcall", "Kavinsky", 258_000);
        let t2 = sample_track("bbb", "Resonance", "HOME", 212_000);
        let t3 = sample_track("aaa", "Nightcall", "Kavinsky", 258_000); // duplicate in playlist
        let queue = vec![t1.clone(), t2.clone(), t3.clone()];

        // Normal advance 0 -> 1
        assert_eq!(find_queue_index(&queue, Some(0), &t2), Some(1));
        // Duplicate at index 2 is chosen when advancing from index 1
        assert_eq!(find_queue_index(&queue, Some(1), &t3), Some(2));
        // Relinked URI (different Spotify ID, same song/artist/duration) matches index 1
        let t2_relinked = sample_track("zzz_relinked", "Resonance", "HOME, Extra", 212_500);
        assert_eq!(find_queue_index(&queue, Some(0), &t2_relinked), Some(1));
    }

    #[test]
    fn detects_recoverable_channel_closed_errors() {
        assert!(is_recoverable_player_error(&anyhow!(
            "play_pause failed: Internal error {{ channel closed }}"
        )));
        assert!(is_recoverable_player_error(&anyhow!(
            "seek failed: session disconnected"
        )));
        assert!(!is_recoverable_player_error(&anyhow!(
            "Невірний формат URI"
        )));
    }

    #[test]
    fn extracts_inspiredby_mix_playlist_id() {
        let sample = r#"{"total":1,"mediaItems":[{"uri":"spotify:playlist:37i9dQZF1E8N9v7xKq2LmP"}]}"#;
        assert_eq!(
            extract_first_playlist_id(sample).as_deref(),
            Some("37i9dQZF1E8N9v7xKq2LmP")
        );
        assert_eq!(
            strip_html_entities("With <a href=\"spotify:artist:1\">Kavinsky</a> &amp; M83"),
            "With Kavinsky & M83"
        );
    }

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

    #[test]
    fn select_country_top_tracks_picks_largest_non_empty_bucket() {
        let empty: Vec<(String, Vec<String>)> = vec![
            ("UA".to_string(), vec![]),
            ("US".to_string(), vec![]),
        ];
        assert!(select_country_top_tracks(&empty).is_empty());

        let buckets = vec![
            ("DE".to_string(), vec!["t1".to_string(), "t2".to_string()]),
            (
                "US".to_string(),
                vec!["u1".to_string(), "u2".to_string(), "u3".to_string()],
            ),
        ];
        assert_eq!(
            select_country_top_tracks(&buckets),
            vec!["u1".to_string(), "u2".to_string(), "u3".to_string()]
        );
    }

    #[test]
    fn dedup_and_sort_artist_albums_orders_newest_first() {
        let albums = vec![
            ArtistAlbum {
                id: "1".to_string(),
                uri: "spotify:album:1".to_string(),
                name: "OutRun".to_string(),
                release_year: "2013".to_string(),
                album_type: "ALBUM".to_string(),
                cover_url: None,
            },
            ArtistAlbum {
                id: "2".to_string(),
                uri: "spotify:album:2".to_string(),
                name: "outrun".to_string(),
                release_year: "2013".to_string(),
                album_type: "ALBUM".to_string(),
                cover_url: None,
            },
            ArtistAlbum {
                id: "3".to_string(),
                uri: "spotify:album:3".to_string(),
                name: "Reborn".to_string(),
                release_year: "2022".to_string(),
                album_type: "ALBUM".to_string(),
                cover_url: None,
            },
            ArtistAlbum {
                id: "4".to_string(),
                uri: "spotify:album:4".to_string(),
                name: "Unknown Year Demo".to_string(),
                release_year: "—".to_string(),
                album_type: "SINGLE".to_string(),
                cover_url: None,
            },
        ];
        let out = dedup_and_sort_artist_albums(albums);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].name, "Reborn");
        assert_eq!(out[1].name, "OutRun");
        assert_eq!(out[2].name, "Unknown Year Demo");
    }

    fn mk_queue_track(id: &str) -> Track {
        sample_track(id, &format!("Track {id}"), "Artist", 180_000)
    }

    #[test]
    fn play_next_inserts_after_active_and_deduplicates_upcoming() {
        let mut snap = PlaybackSnapshot {
            queue: vec![
                mk_queue_track("a"),
                mk_queue_track("b"),
                mk_queue_track("c"),
                mk_queue_track("d"),
            ],
            queue_index: Some(1), // playing "b"
            ..Default::default()
        };

        // Move upcoming duplicate "d" directly after active "b"
        apply_play_next(&mut snap, mk_queue_track("d"));
        let ids: Vec<&str> = snap.queue.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b", "d", "c"]);

        // Insert brand-new track "e" directly after active "b"
        apply_play_next(&mut snap, mk_queue_track("e"));
        let ids: Vec<&str> = snap.queue.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b", "e", "d", "c"]);
    }

    #[test]
    fn move_queue_item_reorders_upcoming_and_guards_active_and_bounds() {
        let mut snap = PlaybackSnapshot {
            queue: vec![
                mk_queue_track("a"),
                mk_queue_track("b"),
                mk_queue_track("c"),
                mk_queue_track("d"),
            ],
            queue_index: Some(1), // playing "b"; upcoming: offset 1="c", offset 2="d"
            ..Default::default()
        };

        // Cannot move active track (offset 0) or out-of-bounds offset
        assert!(!apply_move_queue_item(&mut snap, 0, 1));
        assert!(!apply_move_queue_item(&mut snap, 1, 0));
        assert!(!apply_move_queue_item(&mut snap, 1, 5));
        assert!(!apply_move_queue_item(&mut snap, 2, 2));

        // Valid reorder: move "d" (offset 2) ahead of "c" (offset 1)
        assert!(apply_move_queue_item(&mut snap, 2, 1));
        let ids: Vec<&str> = snap.queue.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b", "d", "c"]);
    }

    #[test]
    fn strip_html_entities_preserves_unclosed_angle_brackets() {
        assert_eq!(strip_html_entities("Hello <a href=\"x\">world</a>!"), "Hello world!");
        assert_eq!(strip_html_entities("Rock < Pop &amp; Jazz"), "Rock < Pop & Jazz");
        assert_eq!(strip_html_entities("A < B <a href=\"x\">ok</a>"), "A < B ok");
        assert_eq!(strip_html_entities("A > B"), "A > B");
    }
}

fn apply_play_next(snap: &mut PlaybackSnapshot, track: Track) {
    let base = snap.queue_index.unwrap_or(0);
    // Remove any upcoming duplicate of the same track so it moves cleanly to the top
    if base + 1 < snap.queue.len() {
        let mut idx = base + 1;
        while idx < snap.queue.len() {
            if snap.queue[idx].uri == track.uri {
                snap.queue.remove(idx);
            } else {
                idx += 1;
            }
        }
    }
    let insert_at = (base + 1).min(snap.queue.len());
    snap.queue.insert(insert_at, track);
}

fn apply_move_queue_item(snap: &mut PlaybackSnapshot, from_offset: usize, to_offset: usize) -> bool {
    let base = snap.queue_index.unwrap_or(0);
    // Never move the currently playing track (offset 0)
    if from_offset > 0 && to_offset > 0 && from_offset != to_offset {
        let from_abs = base.saturating_add(from_offset);
        let to_abs = base.saturating_add(to_offset);
        if from_abs < snap.queue.len() && to_abs < snap.queue.len() {
            let item = snap.queue.remove(from_abs);
            snap.queue.insert(to_abs, item);
            return true;
        }
    }
    false
}
