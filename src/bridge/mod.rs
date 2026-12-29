mod commands_library;
mod commands_mixes;
mod commands_playback;
mod commands_system;
mod events;
mod history;
mod library;
mod mixes;
mod playback;

use history::{
    build_merged_recent_from_cache, feedback_event_from_entries,
    load_rec_data_from_cache, ActiveTrackTimer,
};
use library::{
    spawn_cover_prefetch, spawn_liked_pagination,
    spawn_playlists_refresh,
};
use mixes::{
    spawn_artist_genre_enrichment,
    spawn_bpm_enrichment, spawn_home_mixes_refresh, unix_now,
};
use playback::PlaybackResumeState;

use crate::audio_output::{list_output_devices, AudioOutputControl};
use crate::audio_viz::AudioVizTap;
use crate::cache::{MetadataCache, SavedPlaybackSession};
use crate::config::AppConfig;
use crate::models::{
    ConnectionState, CoreEvent, PlaybackSnapshot, Track, UiCommand,
};
use crate::spotify::api::SpotifyWebApi;
use crate::spotify::auth;
use crate::spotify::player::{
    NativePlayer,
    PlayerInternalEvent,
};
use crate::ui::theme::load_saved_audio_output;
use async_channel::{Receiver as EventReceiver, Sender as EventSender};
use reqwest::Client;
use std::collections::HashSet;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex as StdMutex};
use std::thread;
use std::time::Duration;
use tokio::sync::{
    mpsc::{self, UnboundedReceiver, UnboundedSender},
    Semaphore,
};
use tracing::{info, warn};

pub(super) type SharedCache = Arc<StdMutex<Option<MetadataCache>>>;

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


struct CoreState {
    config: AppConfig,
    event_tx: EventSender<CoreEvent>,
    viz_tap: Arc<AudioVizTap>,
    cache: SharedCache,
    cover_http: Client,
    cover_sem: Arc<Semaphore>,
    in_flight_covers: Arc<StdMutex<HashSet<String>>>,
    in_flight_bpm: Arc<StdMutex<HashSet<String>>>,
    player: Option<NativePlayer>,
    web_api: Option<SpotifyWebApi>,
    resume: PlaybackResumeState,
    conn_seq: u64,
    oauth_in_flight: bool,
    oauth_tx: UnboundedSender<anyhow::Result<(String, SpotifyWebApi)>>,
    user_stopped: bool,
    disconnected_tx: UnboundedSender<PlayerInternalEvent>,
    pending_reconnect_at: Option<tokio::time::Instant>,
    reconnect_attempts: u32,
    autoplay_enabled: bool,
    autoplay_in_flight: bool,
    autoplay_gen: u64,
    autoplay_in_flight_gen: Option<u64>,
    queue_hydrate_gen: u64,
    queue_hydrating: bool,
    hydrate_track_changed: bool,
    rec_rotation_salt: u64,
    session_played_uris: Vec<String>,
    autoplay_tx: UnboundedSender<(String, Vec<Track>)>,
    queue_hydrate_tx: UnboundedSender<(u64, Vec<Track>)>,
    staged_autoplay: Vec<Track>,
    user_queued: Vec<Track>,
    queue_reordered: bool,
    active_track_started: Option<(Track, ActiveTrackTimer)>,
    pending_user_skip: bool,
    last_completed_seeds: Vec<Track>,
    audio_output: Arc<AudioOutputControl>,
    last_reported_active_audio: Option<String>,
    liked_gen: Arc<AtomicU64>,
    playlist_gen: Arc<AtomicU64>,
    playlists_gen: Arc<AtomicU64>,
    home_gen: Arc<AtomicU64>,
    auth_gen: Arc<AtomicU64>,
}

impl CoreState {
    async fn dispatch_command(&mut self, cmd: UiCommand) -> bool {
        match cmd {
            UiCommand::ConnectPlayer
            | UiCommand::StopPlayer
            | UiCommand::ConnectWebApi
            | UiCommand::PlayTracks { .. }
            | UiCommand::PlayUri(_)
            | UiCommand::TogglePlayPause
            | UiCommand::Play
            | UiCommand::Pause
            | UiCommand::NextTrack
            | UiCommand::PrevTrack
            | UiCommand::SeekMs(_)
            | UiCommand::SetVolume(_)
            | UiCommand::SetShuffle(_)
            | UiCommand::SetRepeat(_) => self.handle_playback_cmd(cmd).await,

            UiCommand::SetAutoplay(_)
            | UiCommand::TriggerAutoplay
            | UiCommand::DislikeTrack(_)
            | UiCommand::MuteArtist { .. }
            | UiCommand::UndoLastFeedback
            | UiCommand::RemoveFeedback { .. }
            | UiCommand::PlayMoodMix(_)
            | UiCommand::LoadTasteSummary
            | UiCommand::QueueSimilar { .. }
            | UiCommand::SeedRadioFromTrack(_)
            | UiCommand::PlayArtistRadio { .. } => self.handle_mixes_cmd(cmd).await,

            UiCommand::ToggleLikeTrack { .. }
            | UiCommand::LoadLikedSongs
            | UiCommand::LoadRecentTracks
            | UiCommand::LoadTopTracks
            | UiCommand::LoadPlaylists
            | UiCommand::LoadPlaylistTracks(_)
            | UiCommand::LoadHomeMixes { .. }
            | UiCommand::SearchMore { .. }
            | UiCommand::Search(_)
            | UiCommand::LoadArtistProfile { .. }
            | UiCommand::LoadAlbumTracks { .. }
            | UiCommand::OpenArtistByName(_)
            | UiCommand::CreatePlaylist { .. }
            | UiCommand::AddTrackToPlaylist { .. }
            | UiCommand::RemoveTrackFromPlaylist { .. }
            | UiCommand::DeletePlaylist { .. } => self.handle_library_cmd(cmd).await,

            _ => self.handle_system_cmd(cmd).await,
        }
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
        .user_agent(concat!("Spotiflow/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .unwrap_or_else(|e| {
            warn!("Failed to build configured cover HTTP client ({e}); using defaults");
            Client::new()
        });
    let cover_sem = Arc::new(Semaphore::new(6));
    let in_flight_covers: Arc<StdMutex<HashSet<String>>> = Arc::new(StdMutex::new(HashSet::new()));

    // Hydrate cached playlists, home mixes & liked songs immediately for instant 0ms UI startup
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut home_cache_fresh = false;

    // Unlock tracks already cached in Spotify algorithmic/radio playlists (`37i9d...`)
    if let Ok(mut guard) = cache.lock() {
        if let Some(ref mut c) = *guard {
            let _ = c.backfill_radio_playlists_into_rec_candidates(now_unix);
        }
    }

    let startup_payload = cache.lock().ok().and_then(|guard| {
        let c = guard.as_ref()?;
        let rec_data = load_rec_data_from_cache(c);
        let feedback_evt = feedback_event_from_entries(&rec_data.feedback);
        let virtual_mixes = rec_data.build_virtual_mixes(now_unix, None, None);

        let home_out = match c.load_home_mixes() {
            Ok((cached_mixes, Some(updated_at))) if !cached_mixes.is_empty() => {
                home_cache_fresh = (now_unix - updated_at) < 14_400; // 4h TTL
                let mut mixes = virtual_mixes;
                mixes.extend(cached_mixes);
                let urls: Vec<String> = mixes.iter().filter_map(|m| m.cover_url.clone()).collect();
                Some((mixes, updated_at, urls))
            }
            _ if !virtual_mixes.is_empty() => Some((virtual_mixes, now_unix, Vec::new())),
            _ => None,
        };

        let playlists_out = c.load_playlists().ok().filter(|p| !p.is_empty()).map(|playlists| {
            let urls: Vec<String> = playlists
                .iter()
                .filter_map(|p| p.cover_url.clone())
                .collect();
            (playlists, urls)
        });

        let liked_out = c.load_tracks("liked").ok().filter(|l| !l.is_empty());
        let startup_recent = build_merged_recent_from_cache(c, None, 50);

        let track_bpms: Vec<(String, u16)> = rec_data
            .audio_profiles
            .iter()
            .filter(|(_, p)| p.bpm >= 50.0)
            .map(|(uri, p)| (uri.clone(), p.bpm.round() as u16))
            .collect();
        let track_keys: Vec<(String, crate::models::MusicalKey)> = rec_data
            .audio_profiles
            .iter()
            .filter_map(|(uri, p)| p.musical_key.map(|k| (uri.clone(), k)))
            .collect();
        let artist_genres = rec_data.resolved_artist_clusters(unix_now());

        Some((
            feedback_evt,
            home_out,
            playlists_out,
            liked_out,
            startup_recent,
            track_bpms,
            track_keys,
            artist_genres,
        ))
    });

    if let Some((
        feedback_evt,
        home_out,
        playlists_out,
        liked_out,
        startup_recent,
        track_bpms,
        track_keys,
        artist_genres,
    )) = startup_payload
    {
        let _ = event_tx.send(feedback_evt).await;
        if let Some((mixes, updated_at, urls)) = home_out {
            if !urls.is_empty() {
                spawn_cover_prefetch(
                    urls,
                    config.covers_cache_dir(),
                    cover_http.clone(),
                    cover_sem.clone(),
                    in_flight_covers.clone(),
                    event_tx.clone(),
                );
            }
            let _ = event_tx
                .send(CoreEvent::HomeMixesLoaded { mixes, updated_at })
                .await;
        }
        if let Some((playlists, urls)) = playlists_out {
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
        if let Some(liked) = liked_out {
            let total = liked.len();
            let _ = event_tx
                .send(CoreEvent::LikedSongsLoaded {
                    tracks: liked,
                    total,
                })
                .await;
        }
        if !startup_recent.is_empty() {
            let _ = event_tx
                .send(CoreEvent::RecentTracksLoaded(startup_recent))
                .await;
        }
        if !track_bpms.is_empty() || !track_keys.is_empty() || !artist_genres.is_empty() {
            let _ = event_tx
                .send(CoreEvent::TrackMetadataSynced {
                    track_bpms,
                    track_keys,
                    artist_genres,
                })
                .await;
        }
    }

    let in_flight_bpm: Arc<StdMutex<HashSet<String>>> = Arc::new(StdMutex::new(HashSet::new()));

    // Background genre enrichment for artists missing from SQLite cache
    // (Spotify 2026 Dev Mode strips `genres` on Artist objects, so we enrich via iTunes Search API + cache permanently).
    spawn_artist_genre_enrichment(
        cache.clone(),
        cover_http.clone(),
        event_tx.clone(),
        45,
    );

    // Background BPM/energy enrichment via ReccoBeats API (batch Spotify IDs) -> Deezer API fallback.
    // Filter out already API-verified tracks FIRST and interleave unplayed discovery candidates
    // 50/50 with library tracks so candidates are never starved behind Liked Songs.
    {
        let startup_tracks: Vec<Track> = if let Ok(guard) = cache.lock() {
            guard
                .as_ref()
                .map(|c| {
                    let rec = load_rec_data_from_cache(c);
                    let existing_api_uris: HashSet<String> = rec
                        .audio_profiles
                        .iter()
                        .filter(|(_, p)| {
                            p.sample_count >= MetadataCache::API_PROFILE_SAMPLE_COUNT
                                && p.bpm >= 40.0
                                && p.musical_key.is_some()
                        })
                        .map(|(uri, _)| uri.clone())
                        .collect();
                    let played_uris: HashSet<String> = rec
                        .history
                        .iter()
                        .map(|h| h.track.uri.clone())
                        .collect();
                    let liked_uris: HashSet<String> =
                        rec.liked_tracks.iter().map(|t| t.uri.clone()).collect();

                    let mut seen = HashSet::new();
                    let unprofiled_candidates: Vec<Track> = rec
                        .candidates
                        .into_iter()
                        .map(|(t, _, _)| t)
                        .filter(|t| {
                            !existing_api_uris.contains(&t.uri)
                                && !liked_uris.contains(&t.uri)
                                && !played_uris.contains(&t.uri)
                                && seen.insert(t.uri.clone())
                        })
                        .take(120)
                        .collect();
                    let unprofiled_library: Vec<Track> = rec
                        .top_tracks
                        .into_iter()
                        .chain(rec.recent_tracks)
                        .chain(rec.liked_tracks)
                        .filter(|t| {
                            !existing_api_uris.contains(&t.uri) && seen.insert(t.uri.clone())
                        })
                        .take(120)
                        .collect();

                    let mut out = Vec::with_capacity(
                        unprofiled_candidates.len() + unprofiled_library.len(),
                    );
                    let mut c_iter = unprofiled_candidates.into_iter();
                    let mut l_iter = unprofiled_library.into_iter();
                    loop {
                        match (c_iter.next(), l_iter.next()) {
                            (Some(c), Some(l)) => {
                                out.push(c);
                                out.push(l);
                            }
                            (Some(c), None) => out.push(c),
                            (None, Some(l)) => out.push(l),
                            (None, None) => break,
                        }
                    }
                    out
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if !startup_tracks.is_empty() {
            spawn_bpm_enrichment(
                startup_tracks,
                cache.clone(),
                cover_http.clone(),
                in_flight_bpm.clone(),
                event_tx.clone(),
                true,
            );
        }
    }

    let mut player: Option<NativePlayer> = None;
    let mut web_api: Option<SpotifyWebApi> = None;
    let mut resume = PlaybackResumeState::default();
    if let Some(saved_session) = cache
        .lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|c| c.load_playback_session().ok().flatten()))
    {
        let current_track = saved_session
            .queue
            .get(saved_session.queue_index)
            .cloned()
            .or_else(|| {
                saved_session
                    .track_uri
                    .as_ref()
                    .and_then(|u| saved_session.queue.iter().find(|t| &t.uri == u).cloned())
            });
        let queue_index = if saved_session.queue.is_empty() {
            None
        } else {
            Some(saved_session.queue_index)
        };
        let duration_ms = current_track.as_ref().map(|t| t.duration_ms).unwrap_or(0);
        let clamped_pos = if duration_ms > 0 {
            saved_session.position_ms.min(duration_ms)
        } else {
            saved_session.position_ms
        };
        let restored_snap = PlaybackSnapshot {
            current_track: current_track.clone(),
            is_playing: false,
            is_loading: false,
            position_ms: clamped_pos,
            duration_ms,
            volume: resume.volume,
            shuffle: resume.shuffle,
            repeat_mode: resume.repeat_mode,
            queue: saved_session.queue.clone(),
            queue_index,
        };
        resume.tracks = saved_session.queue;
        resume.start_index = saved_session.queue_index;
        resume.context_uri = saved_session.context_uri;
        resume.last_uri = current_track
            .as_ref()
            .map(|t| t.uri.clone())
            .or(saved_session.track_uri);
        resume.position_ms = clamped_pos;
        resume.was_playing = false;
        resume.needs_reload_on_play = resume.has_playable_state();
        resume.last_snapshot = Some(restored_snap.clone());
        if let Some(url) = current_track.as_ref().and_then(|t| t.cover_url.clone()) {
            spawn_cover_prefetch(
                vec![url],
                config.covers_cache_dir(),
                cover_http.clone(),
                cover_sem.clone(),
                in_flight_covers.clone(),
                event_tx.clone(),
            );
        }
        let _ = event_tx
            .send(CoreEvent::PlaybackUpdated(restored_snap))
            .await;
    }
    let mut conn_seq: u64 = 0;
    let oauth_in_flight = false;
    let (oauth_tx, mut oauth_rx) = mpsc::unbounded_channel::<anyhow::Result<(String, SpotifyWebApi)>>();
    let user_stopped = false;
    let (disconnected_tx, mut disconnected_rx) = mpsc::unbounded_channel::<PlayerInternalEvent>();
    let pending_reconnect_at: Option<tokio::time::Instant> = None;
    let reconnect_attempts: u32 = 0;

    // Recommendation & Autoplay runtime state
    let autoplay_enabled = true;
    let autoplay_in_flight = false;
    let autoplay_gen: u64 = 0;
    let autoplay_in_flight_gen: Option<u64> = None;
    let queue_hydrate_gen: u64 = 0;
    let queue_hydrating = false;
    let hydrate_track_changed = false;
    let rec_rotation_salt: u64 = 0;
    let session_played_uris: Vec<String> = Vec::new();
    let (autoplay_tx, mut autoplay_rx) = mpsc::unbounded_channel::<(String, Vec<Track>)>();
    let (queue_hydrate_tx, mut queue_hydrate_rx) =
        mpsc::unbounded_channel::<(u64, Vec<Track>)>();
    let staged_autoplay: Vec<Track> = Vec::new();
    let user_queued: Vec<Track> = Vec::new();
    let queue_reordered: bool = false;
    let active_track_started: Option<(Track, ActiveTrackTimer)> = None;
    let pending_user_skip = false;
    let last_completed_seeds: Vec<Track> = Vec::new();
    let mut vibe_tick = tokio::time::interval(Duration::from_secs(6));
    vibe_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let saved_audio_output = load_saved_audio_output(&config.ui_prefs_path());
    let audio_output = Arc::new(AudioOutputControl::new(saved_audio_output));
    let last_reported_active_audio: Option<String> = None;

    {
        let tx = event_tx.clone();
        let ctrl = audio_output.clone();
        tokio::spawn(async move {
            let devices = tokio::task::spawn_blocking(list_output_devices)
                .await
                .unwrap_or_default();
            let _ = tx
                .send(CoreEvent::AudioOutputsLoaded {
                    devices,
                    selected: ctrl.desired_device(),
                    active: ctrl.active_device(),
                })
                .await;
        });
    }

    let liked_gen = Arc::new(AtomicU64::new(0));
    let playlist_gen = Arc::new(AtomicU64::new(0));
    let playlists_gen = Arc::new(AtomicU64::new(0));
    let home_gen = Arc::new(AtomicU64::new(0));
    let auth_gen = Arc::new(AtomicU64::new(0));

    // Auto-connect cached librespot credentials if already present
    if crate::secrets::has_librespot_credentials(&config) {
        conn_seq += 1;
        match NativePlayer::connect(
            &config,
            event_tx.clone(),
            viz_tap.clone(),
            audio_output.clone(),
            resume.volume,
            resume.last_snapshot.clone(),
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
                match SpotifyWebApi::new(token) {
                    Ok(a) => {
                        let api = a.with_auth_refresh(client_id.clone(), config.web_api_token_path());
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
                                playlists_gen.clone(),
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
                                    in_flight_bpm.clone(),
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
                    Err(e) => {
                        warn!("Failed to initialize Spotify Web API client: {e}");
                        let _ = event_tx
                            .send(CoreEvent::WebApiAuthRequired { has_client_id: true })
                            .await;
                    }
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

    let mut state = CoreState {
        config,
        event_tx,
        viz_tap,
        cache,
        cover_http,
        cover_sem,
        in_flight_covers,
        in_flight_bpm,
        player,
        web_api,
        resume,
        conn_seq,
        oauth_in_flight,
        oauth_tx,
        user_stopped,
        disconnected_tx,
        pending_reconnect_at,
        reconnect_attempts,
        autoplay_enabled,
        autoplay_in_flight,
        autoplay_gen,
        autoplay_in_flight_gen,
        queue_hydrate_gen,
        queue_hydrating,
        hydrate_track_changed,
        rec_rotation_salt,
        session_played_uris,
        autoplay_tx,
        queue_hydrate_tx,
        staged_autoplay,
        user_queued,
        queue_reordered,
        active_track_started,
        pending_user_skip,
        last_completed_seeds,
        audio_output,
        last_reported_active_audio,
        liked_gen,
        playlist_gen,
        playlists_gen,
        home_gen,
        auth_gen,
    };

    loop {
        let cmd = tokio::select! {
            _ = vibe_tick.tick() => {
                state.handle_vibe_tick().await;
                continue;
            }
            maybe_oauth = oauth_rx.recv() => {
                state.handle_oauth_result(maybe_oauth).await;
                continue;
            }
            maybe_hydrated = queue_hydrate_rx.recv() => {
                state.handle_queue_hydrate_result(maybe_hydrated).await;
                continue;
            }
            maybe_auto = autoplay_rx.recv() => {
                state.handle_autoplay_result(maybe_auto).await;
                continue;
            }
            maybe_internal = disconnected_rx.recv() => {
                state.handle_player_event(maybe_internal).await;
                continue;
            }
            _ = async {
                match state.pending_reconnect_at {
                    Some(t) => tokio::time::sleep_until(t).await,
                    None => std::future::pending::<()>().await,
                }
            } => {
                state.handle_pending_reconnect().await;
                continue;
            }
            maybe_cmd = cmd_rx.recv() => {
                match maybe_cmd {
                    Some(c) => c,
                    None => break,
                }
            }
        };

        if !state.dispatch_command(cmd).await {
            break;
        }
    }
}

/// Saves the current playback track, position, context, and queue into SQLite
/// so Spotiflow can restore the last session paused on startup.
fn persist_playback_session(cache: &SharedCache, resume: &PlaybackResumeState) {
    if !resume.has_playable_state() {
        return;
    }
    let session = SavedPlaybackSession {
        track_uri: resume.last_uri.clone(),
        context_uri: resume.context_uri.clone(),
        position_ms: resume.position_ms,
        queue: resume.tracks.clone(),
        queue_index: resume.start_index,
        updated_at: unix_now(),
    };
    if let Ok(mut guard) = cache.lock() {
        if let Some(ref mut c) = *guard {
            let _ = c.save_playback_session(&session);
        }
    }
}

/// Collects up to 40 deduplicated recent track URIs (most recent first) from the current
/// session, active queue, and SQLite play history to pass to Spotify's native Autoplay API.
fn collect_autoplay_recent_uris(
    session_played: &[String],
    queue: &[Track],
    cache: &SharedCache,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(40);
    for uri in session_played.iter().rev() {
        if out.len() >= 40 {
            return out;
        }
        if uri.starts_with("spotify:track:") && seen.insert(uri.clone()) {
            out.push(uri.clone());
        }
    }
    for t in queue {
        if out.len() >= 40 {
            return out;
        }
        if t.uri.starts_with("spotify:track:") && seen.insert(t.uri.clone()) {
            out.push(t.uri.clone());
        }
    }
    if let Ok(guard) = cache.lock() {
        if let Some(ref c) = *guard {
            if let Ok(hist) = c.load_play_history(40) {
                for h in hist {
                    if out.len() >= 40 {
                        break;
                    }
                    if h.track.uri.starts_with("spotify:track:") && seen.insert(h.track.uri.clone())
                    {
                        out.push(h.track.uri);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::history::merge_recent_tracks;
    use crate::models::{PlayHistoryEntry, Track};

    fn mk_track(id: &str, name: &str, artists: &str) -> Track {
        Track {
            id: id.to_string(),
            uri: format!("spotify:track:{id}"),
            name: name.to_string(),
            artists: artists.to_string(),
            album: "Album".to_string(),
            duration_ms: 200_000,
            cover_url: None,
        }
    }

    #[test]
    fn merge_recent_tracks_puts_local_history_first_and_deduplicates() {
        let local_newest = mk_track("t3", "New Song", "Artist C");
        let local_prev = mk_track("t1", "Old Song", "Artist A");
        let api_relinked = mk_track("t1_relink", "Old Song", "Artist A");
        let api_other = mk_track("t2", "API Song", "Artist B");

        let history = vec![
            PlayHistoryEntry {
                track: local_newest.clone(),
                started_at: 200,
                listened_ms: 195_000,
                completed: true,
                skipped_early: false,
                source_context: "playlist".to_string(),
            },
            PlayHistoryEntry {
                track: local_prev.clone(),
                started_at: 100,
                listened_ms: 180_000,
                completed: true,
                skipped_early: false,
                source_context: "playlist".to_string(),
            },
        ];

        let merged = merge_recent_tracks(&history, &[api_relinked, api_other.clone()], 10);
        let uris: Vec<&str> = merged.iter().map(|t| t.uri.as_str()).collect();
        assert_eq!(
            uris,
            vec!["spotify:track:t3", "spotify:track:t1", "spotify:track:t2"]
        );
    }
}
