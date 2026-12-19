use crate::audio_output::{list_output_devices, AudioOutputControl};
use crate::audio_viz::AudioVizTap;
use crate::ui::theme::{load_saved_audio_output, save_audio_output_pref};
use crate::cache::MetadataCache;
use crate::config::AppConfig;
use crate::models::{
    ArtistProfile, ConnectionState, CoreEvent, FeedbackEntry, FeedbackKind, HomeMix, HomeMixSource,
    MoodPreset, PlayHistoryEntry, PlaybackSnapshot, RepeatMode, Track, TrackAudioProfile,
    UiCommand,
};
use crate::recommendations::{classify_play, primary_artist_key as rec_artist_key, RecEngineData};
use crate::spotify::api::{PlaylistPageOutcome, SpotifyWebApi};
use crate::spotify::auth;
use crate::spotify::player::{
    fetch_album_tracks_via_librespot, fetch_artist_profile_via_librespot,
    fetch_playlist_via_librespot, fetch_radio_tracks_via_librespot, is_recoverable_player_error,
    resolve_artist_radio_via_librespot, resolve_radio_mix_via_librespot, NativePlayer,
    PlayerInternalEvent,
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
    mut config: AppConfig,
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
            let rec_data = load_rec_data_from_cache(c);
            let feedback_evt = feedback_event_from_entries(&rec_data.feedback);
            let _ = event_tx.send(feedback_evt).await;

            let virtual_mixes = rec_data.build_virtual_mixes(now_unix, None, None);
            if let Ok((cached_mixes, Some(updated_at))) = c.load_home_mixes() {
                if !cached_mixes.is_empty() {
                    home_cache_fresh = (now_unix - updated_at) < 14_400; // 4h TTL
                    let mut mixes = virtual_mixes;
                    mixes.extend(cached_mixes);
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
            } else if !virtual_mixes.is_empty() {
                let _ = event_tx
                    .send(CoreEvent::HomeMixesLoaded {
                        mixes: virtual_mixes,
                        updated_at: now_unix,
                    })
                    .await;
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
            let startup_recent = build_merged_recent_from_cache(c, None, 50);
            if !startup_recent.is_empty() {
                let _ = event_tx
                    .send(CoreEvent::RecentTracksLoaded(startup_recent))
                    .await;
            }
            // Push cached BPM profiles and resolved artist genre clusters to UI immediately
            let rec_data = load_rec_data_from_cache(c);
            let track_bpms: Vec<(String, u16)> = rec_data
                .audio_profiles
                .iter()
                .filter(|(_, p)| p.bpm >= 50.0)
                .map(|(uri, p)| (uri.clone(), p.bpm.round() as u16))
                .collect();
            let artist_genres = rec_data.resolved_artist_clusters(unix_now());
            if !track_bpms.is_empty() || !artist_genres.is_empty() {
                let _ = event_tx
                    .send(CoreEvent::TrackMetadataSynced {
                        track_bpms,
                        artist_genres,
                    })
                    .await;
            }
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

    // Background BPM/energy enrichment via ReccoBeats API (batch Spotify IDs) -> Deezer API fallback
    {
        let startup_tracks: Vec<Track> = if let Ok(guard) = cache.lock() {
            guard
                .as_ref()
                .map(|c| {
                    let rec = load_rec_data_from_cache(c);
                    let mut seen = HashSet::new();
                    rec.top_tracks
                        .into_iter()
                        .chain(rec.recent_tracks)
                        .chain(rec.liked_tracks)
                        .chain(rec.candidates.into_iter().map(|(t, _, _)| t))
                        .filter(|t| seen.insert(t.uri.clone()))
                        .take(240)
                        .collect()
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
    let mut conn_seq: u64 = 0;
    let mut user_stopped = false;
    let (disconnected_tx, mut disconnected_rx) = mpsc::unbounded_channel::<PlayerInternalEvent>();
    let mut pending_reconnect_at: Option<tokio::time::Instant> = None;
    let mut reconnect_attempts: u32 = 0;

    // Recommendation & Autoplay runtime state
    let mut autoplay_enabled = true;
    let mut autoplay_in_flight = false;
    let (autoplay_tx, mut autoplay_rx) = mpsc::unbounded_channel::<(String, Vec<Track>)>();
    let mut staged_autoplay: Vec<Track> = Vec::new();
    let mut user_queued: Vec<Track> = Vec::new();
    let mut active_track_started: Option<(Track, i64, std::time::Instant)> = None;
    let mut pending_user_skip = false;
    let mut last_completed_seeds: Vec<Track> = Vec::new();
    let mut vibe_tick = tokio::time::interval(Duration::from_secs(6));
    vibe_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    let saved_audio_output = load_saved_audio_output(&config.ui_prefs_path());
    let audio_output = Arc::new(AudioOutputControl::new(saved_audio_output));
    let mut last_reported_active_audio: Option<String> = None;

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
    let home_gen = Arc::new(AtomicU64::new(0));

    // Auto-connect cached librespot credentials if already present
    let creds_file = config.librespot_cache_dir().join("credentials.json");
    if creds_file.exists() {
        conn_seq += 1;
        match NativePlayer::connect(
            &config,
            event_tx.clone(),
            viz_tap.clone(),
            audio_output.clone(),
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
            _ = vibe_tick.tick() => {
                if let Some((bpm, energy)) = viz_tap.current_passive_snapshot() {
                    if bpm > 0 {
                        // Persist passive PCM BPM mid-song once >= 10s have elapsed
                        // (upsert_audio_profile never overwrites an authoritative API BPM).
                        if let Some((ref cur_track, _, started_inst)) = active_track_started {
                            if bpm >= 50 && started_inst.elapsed() >= Duration::from_secs(10) {
                                if let Some((pbpm, pe, pb, pm, pt, pcnt)) = viz_tap.peek_passive_profile() {
                                    if pbpm >= 50.0 {
                                        if let Ok(mut guard) = cache.lock() {
                                            if let Some(ref mut c) = *guard {
                                                let _ = c.upsert_audio_profile(&TrackAudioProfile {
                                                    track_uri: cur_track.uri.clone(),
                                                    bpm: pbpm,
                                                    energy: pe,
                                                    bass: pb,
                                                    mid: pm,
                                                    treble: pt,
                                                    sample_count: pcnt,
                                                    updated_at: unix_now(),
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        let _ = event_tx
                            .send(CoreEvent::CurrentAudioProfileUpdated { bpm, energy })
                            .await;
                    }
                }
                let cur_active = audio_output.active_device();
                if cur_active != last_reported_active_audio {
                    last_reported_active_audio = cur_active.clone();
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
                continue;
            }
            maybe_auto = autoplay_rx.recv() => {
                autoplay_in_flight = false;
                if let Some((seed_name, tracks)) = maybe_auto {
                    if !tracks.is_empty() && autoplay_enabled {
                        staged_autoplay.extend(tracks.clone());
                        if let Some(ref p) = player {
                            let snap = p.append_to_queue_state(tracks.clone()).await;
                            let _ = event_tx.send(CoreEvent::PlaybackUpdated(snap)).await;
                        }
                        let _ = event_tx
                            .send(CoreEvent::AutoplayQueued { seed_name, tracks })
                            .await;
                    }
                }
                continue;
            }
            maybe_internal = disconnected_rx.recv() => {
                if let Some(ev) = maybe_internal {
                    match ev {
                        PlayerInternalEvent::Disconnected(dead_id) => {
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
                        PlayerInternalEvent::TrackChanged(new_track) => {
                            let now_s = unix_now();
                            // 1. Finalize previous track history + passive audio profile + live Recent sync
                            if let Some((prev_track, started_at, started_inst)) = active_track_started.take() {
                                if prev_track.uri != new_track.uri {
                                    finalize_played_track(
                                        prev_track,
                                        started_at,
                                        started_inst,
                                        pending_user_skip,
                                        false,
                                        &resume.context_uri,
                                        &mut last_completed_seeds,
                                        &viz_tap,
                                        &cache,
                                        &event_tx,
                                        now_s,
                                    )
                                    .await;
                                } else {
                                    // Same track re-emitted (e.g. metadata refresh): keep original start timer
                                    active_track_started = Some((prev_track, started_at, started_inst));
                                }
                            } else {
                                viz_tap.reset_passive_profile();
                            }
                            pending_user_skip = false;
                            // Remove played track from user_queued / staged_autoplay if it came from there
                            user_queued.retain(|t| t.uri != new_track.uri);
                            staged_autoplay.retain(|t| t.uri != new_track.uri);
                            if active_track_started.is_none() {
                                active_track_started = Some((new_track.clone(), now_s, std::time::Instant::now()));
                            }
                            // Immediately enrich BPM for the newly playing track if not yet API-verified
                            spawn_bpm_enrichment(
                                vec![new_track.clone()],
                                cache.clone(),
                                cover_http.clone(),
                                in_flight_bpm.clone(),
                                event_tx.clone(),
                                false,
                            );

                            // 2. Check Autoplay low-watermark (remaining <= 2 tracks in queue)
                            if autoplay_enabled && !autoplay_in_flight && resume.repeat_mode == RepeatMode::Off {
                                if let Some(ref p) = player {
                                    let snap = p.snapshot().await;
                                    let remaining = snap
                                        .queue_index
                                        .map(|ix| snap.queue.len().saturating_sub(ix + 1))
                                        .unwrap_or(0);
                                    if remaining <= 2 && staged_autoplay.len() < 4 {
                                        autoplay_in_flight = true;
                                        let seed = last_completed_seeds
                                            .last()
                                            .cloned()
                                            .unwrap_or_else(|| new_track.clone());
                                        let exclude: HashSet<String> = snap
                                            .queue
                                            .iter()
                                            .map(|t| t.uri.clone())
                                            .chain(std::iter::once(new_track.uri.clone()))
                                            .collect();
                                        spawn_autoplay_fetch(
                                            seed,
                                            exclude,
                                            Some(p.session()),
                                            web_api.clone(),
                                            cache.clone(),
                                            viz_tap.current_passive_snapshot(),
                                            autoplay_tx.clone(),
                                        );
                                    }
                                }
                            }
                        }
                        PlayerInternalEvent::EndOfTrack => {
                            // Record the completed track immediately into play_history & Recently Played
                            if let Some((prev_track, started_at, started_inst)) = active_track_started.take() {
                                finalize_played_track(
                                    prev_track,
                                    started_at,
                                    started_inst,
                                    false,
                                    true,
                                    &resume.context_uri,
                                    &mut last_completed_seeds,
                                    &viz_tap,
                                    &cache,
                                    &event_tx,
                                    unix_now(),
                                )
                                .await;
                            }
                            // Transition seamlessly into manually queued tracks first, then Smart Autoplay
                            if resume.repeat_mode == RepeatMode::Off && !user_queued.is_empty() {
                                if let Some(ref p) = player {
                                    let snap = p.snapshot().await;
                                    let at_queued = match snap.queue_index {
                                        Some(ix) => snap
                                            .queue
                                            .get(ix + 1)
                                            .map(|next_t| {
                                                user_queued.iter().any(|u| u.uri == next_t.uri)
                                            })
                                            .unwrap_or(true),
                                        None => true,
                                    };
                                    if at_queued {
                                        let batch = std::mem::take(&mut user_queued);
                                        resume.record_play_tracks(&batch, 0, None, false);
                                        if let Err(e) = p.play_tracks(batch, 0, None, false).await {
                                            warn!("User queue transition failed: {e}");
                                        }
                                    }
                                }
                            } else if autoplay_enabled
                                && resume.repeat_mode == RepeatMode::Off
                                && !staged_autoplay.is_empty()
                            {
                                if let Some(ref p) = player {
                                    let snap = p.snapshot().await;
                                    let at_end = match snap.queue_index {
                                        Some(ix) => {
                                            // Check if next track in queue is one of our staged autoplay tracks
                                            snap.queue
                                                .get(ix + 1)
                                                .map(|next_t| staged_autoplay.iter().any(|s| s.uri == next_t.uri))
                                                .unwrap_or(true)
                                        }
                                        None => true,
                                    };
                                    if at_end {
                                        let batch = std::mem::take(&mut staged_autoplay);
                                        resume.record_play_tracks(&batch, 0, None, false);
                                        if let Err(e) = p.play_tracks(batch, 0, None, false).await {
                                            warn!("Autoplay seamless transition failed: {e}");
                                        }
                                    }
                                }
                            }
                        }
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
                    &audio_output,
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
                    &audio_output,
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
                                ensure_fresh_token(&config, api, &event_tx).await;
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
                    &audio_output,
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
                    &audio_output,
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
                if uri.starts_with("rec:") {
                    let now_s = unix_now();
                    let cur_track = if let Some(ref p) = player {
                        p.snapshot().await.current_track
                    } else {
                        None
                    };
                    let cur_vibe = viz_tap.current_passive_snapshot();
                    let tracks = get_or_generate_virtual_playlist(
                        &cache,
                        &uri,
                        now_s,
                        cur_track.as_ref(),
                        cur_vibe,
                        25,
                        false,
                    );
                    if tracks.is_empty() {
                        let _ = event_tx
                            .send(CoreEvent::ErrorMessage(
                                "Not enough cached tracks yet — play or refresh Home first."
                                    .to_string(),
                            ))
                            .await;
                    } else {
                        let total = tracks.len();
                        let _ = event_tx
                            .send(CoreEvent::PlaylistTracksLoaded {
                                playlist_id: uri.clone(),
                                tracks: tracks.clone(),
                                total,
                            })
                            .await;
                        spawn_bpm_enrichment(
                            tracks.clone(),
                            cache.clone(),
                            cover_http.clone(),
                            in_flight_bpm.clone(),
                            event_tx.clone(),
                            false,
                        );
                        ensure_player_ready(
                            &config,
                            &event_tx,
                            &viz_tap,
                    &audio_output,
                            &mut player,
                            &mut resume,
                            &mut conn_seq,
                            &disconnected_tx,
                            &mut pending_reconnect_at,
                            user_stopped,
                        )
                        .await;
                        if let Some(ref p) = player {
                            resume.record_play_tracks(&tracks, 0, None, false);
                            if let Err(e) = p.play_tracks(tracks, 0, None, false).await {
                                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    }
                    continue;
                }
                resume.record_play_uri(&uri);
                ensure_player_ready(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &audio_output,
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
                    &audio_output,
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
                        // If playing a cached playlist URI (e.g. Home Radio Mix), hydrate Queue immediately
                        if let Some(pl_id) = uri.strip_prefix("spotify:playlist:") {
                            let cached_pl_tracks = cache
                                .lock()
                                .ok()
                                .and_then(|g| g.as_ref().and_then(|c| c.load_tracks(&format!("playlist:{pl_id}")).ok()))
                                .unwrap_or_default();
                            if !cached_pl_tracks.is_empty() {
                                let snap = p.replace_queue_state(cached_pl_tracks).await;
                                let _ = event_tx.send(CoreEvent::PlaybackUpdated(snap)).await;
                            }
                        }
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
                    &audio_output,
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
                    &audio_output,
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
                pending_user_skip = true;
                ensure_player_ready(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &audio_output,
                    &mut player,
                    &mut resume,
                    &mut conn_seq,
                    &disconnected_tx,
                    &mut pending_reconnect_at,
                    user_stopped,
                )
                .await;
                if let Some(ref p) = player {
                    // If user skips on the last Spirc track and Autoplay has staged tracks, jump straight into them
                    // Check if user_queued or staged_autoplay should take over on NextTrack
                if !user_queued.is_empty() {
                    if let Some(ref p) = player {
                        let snap = p.snapshot().await;
                        let next_is_queued = snap
                            .queue_index
                            .and_then(|ix| snap.queue.get(ix + 1))
                            .map(|next_t| user_queued.iter().any(|u| u.uri == next_t.uri))
                            .unwrap_or(true);
                        if next_is_queued {
                            let batch = std::mem::take(&mut user_queued);
                            resume.record_play_tracks(&batch, 0, None, false);
                            if let Err(e) = p.play_tracks(batch, 0, None, false).await {
                                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                            continue;
                        }
                    }
                }
                if autoplay_enabled && !staged_autoplay.is_empty() {
                        let snap = p.snapshot().await;
                        let next_is_staged = snap
                            .queue_index
                            .and_then(|ix| snap.queue.get(ix + 1))
                            .map(|next_t| staged_autoplay.iter().any(|s| s.uri == next_t.uri))
                            .unwrap_or(false);
                        let at_end = snap
                            .queue_index
                            .map(|ix| ix + 1 >= snap.queue.len())
                            .unwrap_or(false);
                        if next_is_staged || at_end {
                            let batch = std::mem::take(&mut staged_autoplay);
                            resume.record_play_tracks(&batch, 0, None, false);
                            let _ = p.play_tracks(batch, 0, None, false).await;
                            continue;
                        }
                    }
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
                    &audio_output,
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
                    &audio_output,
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
                    &audio_output,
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
                    &audio_output,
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
                    &audio_output,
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
                    &audio_output,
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
                    &audio_output,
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
                    &audio_output,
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
                            if reconnect_player(
                                &config,
                                &event_tx,
                                &viz_tap,
                                &audio_output,
                                &mut player,
                                &mut resume,
                                conn_seq,
                                &disconnected_tx,
                            )
                            .await
                            .is_ok()
                            {
                                if let Some(ref p2) = player {
                                    let _ = p2.set_shuffle(shuffle).await;
                                }
                            }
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
                    &audio_output,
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
                            if reconnect_player(
                                &config,
                                &event_tx,
                                &viz_tap,
                                &audio_output,
                                &mut player,
                                &mut resume,
                                conn_seq,
                                &disconnected_tx,
                            )
                            .await
                            .is_ok()
                            {
                                if let Some(ref p2) = player {
                                    let _ = p2.set_repeat(mode).await;
                                }
                            }
                        } else {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    }
                }
            }

            UiCommand::SetAutoplay(enabled) => {
                autoplay_enabled = enabled;
                if !enabled {
                    staged_autoplay.clear();
                }
                let _ = event_tx.send(CoreEvent::AutoplayChanged(enabled)).await;
                let _ = event_tx
                    .send(CoreEvent::StatusMessage(if enabled {
                        "Smart Queue Autoplay: ON".to_string()
                    } else {
                        "Smart Queue Autoplay: OFF".to_string()
                    }))
                    .await;
            }

            UiCommand::TriggerAutoplay => {
                if !autoplay_in_flight {
                    let seed_opt = if let Some(ref p) = player {
                        p.snapshot().await.current_track
                    } else {
                        None
                    }
                    .or_else(|| last_completed_seeds.last().cloned());

                    if let Some(seed) = seed_opt {
                        autoplay_in_flight = true;
                        let exclude: HashSet<String> = if let Some(ref p) = player {
                            p.snapshot().await.queue.into_iter().map(|t| t.uri).collect()
                        } else {
                            HashSet::new()
                        };
                        spawn_autoplay_fetch(
                            seed,
                            exclude,
                            player.as_ref().filter(|p| p.is_alive()).map(|p| p.session()),
                            web_api.clone(),
                            cache.clone(),
                            viz_tap.current_passive_snapshot(),
                            autoplay_tx.clone(),
                        );
                    }
                }
            }

            UiCommand::DislikeTrack(track) => {
                let now_s = unix_now();
                let entry = FeedbackEntry {
                    target_uri: track.uri.clone(),
                    target_type: "track".to_string(),
                    kind: FeedbackKind::Dislike,
                    label: format!("{} — {}", track.name, track.artists),
                    created_at: now_s,
                };
                staged_autoplay.retain(|t| t.uri != track.uri);
                let feedback_evt = if let Ok(mut guard) = cache.lock() {
                    if let Some(ref mut c) = *guard {
                        let _ = c.save_feedback(&entry);
                        c.load_feedback()
                            .ok()
                            .map(|f| feedback_event_from_entries(&f))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(evt) = feedback_evt {
                    let _ = event_tx.send(evt).await;
                }
                let _ = event_tx
                    .send(CoreEvent::StatusMessage(format!(
                        "✕ Disliked «{}» — hidden from recommendations (:undo-dislike to revert)",
                        track.name
                    )))
                    .await;
                // Auto-skip if this track is currently playing
                if let Some(ref p) = player {
                    let cur_uri = p.snapshot().await.current_track.map(|t| t.uri);
                    if cur_uri.as_deref() == Some(track.uri.as_str()) {
                        pending_user_skip = true;
                        let _ = p.next();
                    }
                }
            }

            UiCommand::MuteArtist { artist_name } => {
                let key = rec_artist_key(&artist_name);
                if !key.is_empty() {
                    let now_s = unix_now();
                    let entry = FeedbackEntry {
                        target_uri: key.clone(),
                        target_type: "artist".to_string(),
                        kind: FeedbackKind::MuteArtist,
                        label: artist_name.clone(),
                        created_at: now_s,
                    };
                    staged_autoplay.retain(|t| rec_artist_key(&t.artists) != key);
                    let feedback_evt = if let Ok(mut guard) = cache.lock() {
                        if let Some(ref mut c) = *guard {
                            let _ = c.save_feedback(&entry);
                            c.load_feedback()
                                .ok()
                                .map(|f| feedback_event_from_entries(&f))
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(evt) = feedback_evt {
                        let _ = event_tx.send(evt).await;
                    }
                    let _ = event_tx
                        .send(CoreEvent::StatusMessage(format!(
                            "✕ Muted artist «{artist_name}» — excluded from recommendations (:undo-dislike to revert)"
                        )))
                        .await;
                }
            }

            UiCommand::UndoLastFeedback => {
                let undone = if let Ok(mut guard) = cache.lock() {
                    if let Some(ref mut c) = *guard {
                        let popped = c.pop_latest_feedback().ok().flatten();
                        let evt = c
                            .load_feedback()
                            .ok()
                            .map(|f| feedback_event_from_entries(&f));
                        (popped, evt)
                    } else {
                        (None, None)
                    }
                } else {
                    (None, None)
                };
                if let Some(evt) = undone.1 {
                    let _ = event_tx.send(evt).await;
                }
                if let Some(entry) = undone.0 {
                    let _ = event_tx
                        .send(CoreEvent::StatusMessage(format!(
                            "↩ Restored «{}» to recommendations",
                            entry.label
                        )))
                        .await;
                } else {
                    let _ = event_tx
                        .send(CoreEvent::StatusMessage(
                            "No feedback entries to undo.".to_string(),
                        ))
                        .await;
                }
            }

            UiCommand::PlayMoodMix(mood) => {
                let now_s = unix_now();
                let cur_track = if let Some(ref p) = player {
                    p.snapshot().await.current_track
                } else {
                    None
                };
                let cur_vibe = viz_tap.current_passive_snapshot();
                let force_regen = mood == MoodPreset::MatchCurrent;
                let tracks = get_or_generate_virtual_playlist(
                    &cache,
                    &mood.playlist_id(),
                    now_s,
                    cur_track.as_ref(),
                    cur_vibe,
                    25,
                    force_regen,
                );

                if tracks.is_empty() {
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(
                            "Not enough cached tracks yet — play or refresh Home first.".to_string(),
                        ))
                        .await;
                } else {
                    let total = tracks.len();
                    let _ = event_tx
                        .send(CoreEvent::PlaylistTracksLoaded {
                            playlist_id: mood.playlist_id(),
                            tracks: tracks.clone(),
                            total,
                        })
                        .await;
                    ensure_player_ready(
                        &config,
                        &event_tx,
                        &viz_tap,
                    &audio_output,
                        &mut player,
                        &mut resume,
                        &mut conn_seq,
                        &disconnected_tx,
                        &mut pending_reconnect_at,
                        user_stopped,
                    )
                    .await;
                    if let Some(ref p) = player {
                        resume.record_play_tracks(&tracks, 0, None, false);
                        if let Err(e) = p.play_tracks(tracks, 0, None, false).await {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        } else {
                            let _ = event_tx
                                .send(CoreEvent::StatusMessage(format!(
                                    "▶ Playing {} ({total} tracks)",
                                    mood.label()
                                )))
                                .await;
                        }
                    }
                }
            }

            UiCommand::LoadTasteSummary => {
                let now_s = unix_now();
                if let Ok(guard) = cache.lock() {
                    if let Some(ref c) = *guard {
                        let summary = load_rec_data_from_cache(c).summarize(now_s);
                        let _ = event_tx.send(CoreEvent::TasteSummaryLoaded(summary)).await;
                    }
                }
            }

            UiCommand::QueueSimilar { seed, count } => {
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api, &event_tx).await;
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
                    ensure_fresh_token(&config, api, &event_tx).await;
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
                                let _ = tx
                                    .send(CoreEvent::TrackLikeUpdated { uri, liked: !save })
                                    .await;
                                let _ = tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    });
                } else {
                    let _ = event_tx
                        .send(CoreEvent::TrackLikeUpdated { uri, liked: !save })
                        .await;
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(
                            "Connect Spotify Web API in Settings to save liked tracks.".to_string(),
                        ))
                        .await;
                }
            }

            UiCommand::LoadLikedSongs => {
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api, &event_tx).await;
                    spawn_liked_pagination(
                        api.clone(),
                        cache.clone(),
                        event_tx.clone(),
                        liked_gen.clone(),
                    );
                }
            }

            UiCommand::LoadRecentTracks => {
                // Immediately emit locally merged recent tracks (local play_history + SQLite cache)
                let local_recent = cache
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().map(|c| build_merged_recent_from_cache(c, None, 50)))
                    .unwrap_or_default();
                if !local_recent.is_empty() {
                    let _ = event_tx
                        .send(CoreEvent::RecentTracksLoaded(local_recent))
                        .await;
                }
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api, &event_tx).await;
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    let cache_c = cache.clone();
                    tokio::spawn(async move {
                        match api_clone.recently_played(50).await {
                            Ok(api_tracks) => {
                                let merged = if let Ok(mut guard) = cache_c.lock() {
                                    if let Some(ref mut c) = *guard {
                                        let m = build_merged_recent_from_cache(c, Some(&api_tracks), 50);
                                        let _ = c.save_tracks("recent", &m);
                                        m
                                    } else {
                                        api_tracks
                                    }
                                } else {
                                    api_tracks
                                };
                                let _ = tx.send(CoreEvent::RecentTracksLoaded(merged)).await;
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
                    ensure_fresh_token(&config, api, &event_tx).await;
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    let cache_c = cache.clone();
                    tokio::spawn(async move {
                        match api_clone.top_tracks(50).await {
                            Ok(tracks) => {
                                if let Ok(mut guard) = cache_c.lock() {
                                    if let Some(ref mut c) = *guard {
                                        let _ = c.save_tracks("top", &tracks);
                                    }
                                }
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
                    ensure_fresh_token(&config, api, &event_tx).await;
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
                // Virtual local recommendation playlists (`rec:daily-1`, `rec:discover`, `rec:mood:*`, etc.)
                if playlist_id.starts_with("rec:") {
                    let now_s = unix_now();
                    let cur_track = if let Some(ref p) = player {
                        p.snapshot().await.current_track
                    } else {
                        None
                    };
                    let cur_vibe = viz_tap.current_passive_snapshot();
                    let tracks = get_or_generate_virtual_playlist(
                        &cache,
                        &playlist_id,
                        now_s,
                        cur_track.as_ref(),
                        cur_vibe,
                        25,
                        false,
                    );
                    spawn_bpm_enrichment(
                        tracks.clone(),
                        cache.clone(),
                        cover_http.clone(),
                        in_flight_bpm.clone(),
                        event_tx.clone(),
                        false,
                    );
                    let total = tracks.len();
                    let _ = event_tx
                        .send(CoreEvent::PlaylistTracksLoaded {
                            playlist_id,
                            tracks,
                            total,
                        })
                        .await;
                    continue;
                }

                let cache_key = format!("playlist:{playlist_id}");
                if let Ok(guard) = cache.lock() {
                    if let Some(ref c) = *guard {
                        if let Ok(cached_tracks) = c.load_tracks(&cache_key) {
                            if !cached_tracks.is_empty() {
                                spawn_bpm_enrichment(
                                    cached_tracks.iter().take(40).cloned().collect(),
                                    cache.clone(),
                                    cover_http.clone(),
                                    in_flight_bpm.clone(),
                                    event_tx.clone(),
                                    false,
                                );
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
                    ensure_fresh_token(&config, api, &event_tx).await;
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
                if force_refresh {
                    if let Ok(mut guard) = cache.lock() {
                        if let Some(ref mut c) = *guard {
                            let _ = c.clear_rec_playlist_snapshots(None);
                        }
                    }
                } else {
                    if let Ok(guard) = cache.lock() {
                        if let Some(ref c) = *guard {
                            if let Ok((cached_mixes, Some(updated_at))) = c.load_home_mixes() {
                                if !cached_mixes.is_empty() {
                                    let rec_data = load_rec_data_from_cache(c);
                                    let mut mixes =
                                        rec_data.build_virtual_mixes(unix_now(), None, viz_tap.current_passive_snapshot());
                                    mixes.extend(cached_mixes);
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
                    ensure_fresh_token(&config, api, &event_tx).await;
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
                    ensure_fresh_token(&config, api, &event_tx).await;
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
                    ensure_fresh_token(&config, api, &event_tx).await;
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

            UiCommand::LoadAudioOutputs => {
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

            UiCommand::SetAudioOutput(device) => {
                let normalized = device
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                save_audio_output_pref(&config.ui_prefs_path(), normalized.clone());
                audio_output.set_desired_device(normalized.clone());
                let label = normalized
                    .clone()
                    .unwrap_or_else(|| "System Default (Auto-Follow)".to_string());
                let _ = event_tx
                    .send(CoreEvent::StatusMessage(format!(
                        "Audio output -> {label}"
                    )))
                    .await;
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

            UiCommand::Search(query) => {
                let trimmed = query.trim().to_string();
                if trimmed.is_empty() {
                    let _ = event_tx
                        .send(CoreEvent::SearchResultsLoaded {
                            query: String::new(),
                            tracks: Vec::new(),
                            artists: Vec::new(),
                        })
                        .await;
                    continue;
                }
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api, &event_tx).await;
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    let covers_dir = config.covers_cache_dir();
                    let http_c = cover_http.clone();
                    let sem_c = cover_sem.clone();
                    let inflight_c = in_flight_covers.clone();
                    tokio::spawn(async move {
                        match api_clone.search_with_artists(&trimmed).await {
                            Ok(output) => {
                                let urls: Vec<String> = output
                                    .artists
                                    .iter()
                                    .filter_map(|a| a.image_url.clone())
                                    .chain(
                                        output
                                            .tracks
                                            .iter()
                                            .take(15)
                                            .filter_map(|t| t.cover_url.clone()),
                                    )
                                    .collect();
                                if !urls.is_empty() {
                                    spawn_cover_prefetch(
                                        urls,
                                        covers_dir,
                                        http_c,
                                        sem_c,
                                        inflight_c,
                                        tx.clone(),
                                    );
                                }
                                let _ = tx
                                    .send(CoreEvent::SearchResultsLoaded {
                                        query: trimmed,
                                        tracks: output.tracks,
                                        artists: output.artists,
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

            UiCommand::LoadArtistProfile { artist } => {
                let sess_opt = player
                    .as_ref()
                    .filter(|p| p.is_alive())
                    .map(|p| p.session());
                if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api, &event_tx).await;
                }
                let api_opt = web_api.clone();
                let tx = event_tx.clone();
                let covers_dir = config.covers_cache_dir();
                let http_c = cover_http.clone();
                let sem_c = cover_sem.clone();
                let inflight_c = in_flight_covers.clone();
                tokio::spawn(async move {
                    let mut profile = if let Some(ref sess) = sess_opt {
                        fetch_artist_profile_via_librespot(sess, &artist).await
                    } else {
                        None
                    }
                    .unwrap_or_else(|| ArtistProfile {
                        artist: artist.clone(),
                        top_tracks: Vec::new(),
                        albums: Vec::new(),
                        related_artists: Vec::new(),
                    });

                    if profile.top_tracks.is_empty() {
                        if let Some(ref api) = api_opt {
                            if let Ok(fallback) = api.search_artist_tracks(&profile.artist.name).await
                            {
                                profile.top_tracks = fallback;
                            }
                        }
                    }

                    let mut urls = Vec::new();
                    if let Some(ref u) = profile.artist.image_url {
                        urls.push(u.clone());
                    }
                    for t in &profile.top_tracks {
                        if let Some(ref u) = t.cover_url {
                            urls.push(u.clone());
                        }
                    }
                    for al in &profile.albums {
                        if let Some(ref u) = al.cover_url {
                            urls.push(u.clone());
                        }
                    }
                    for rel in &profile.related_artists {
                        if let Some(ref u) = rel.image_url {
                            urls.push(u.clone());
                        }
                    }
                    if !urls.is_empty() {
                        spawn_cover_prefetch(
                            urls,
                            covers_dir,
                            http_c,
                            sem_c,
                            inflight_c,
                            tx.clone(),
                        );
                    }

                    let _ = tx.send(CoreEvent::ArtistProfileLoaded(profile)).await;
                });
            }

            UiCommand::PlayArtistRadio { artist } => {
                let sess_opt = player
                    .as_ref()
                    .filter(|p| p.is_alive())
                    .map(|p| p.session());
                let tx = event_tx.clone();
                let covers_dir = config.covers_cache_dir();
                let http_c = cover_http.clone();
                let sem_c = cover_sem.clone();
                let inflight_c = in_flight_covers.clone();
                tokio::spawn(async move {
                    if let Some(ref sess) = sess_opt {
                        let monogram = artist
                            .name
                            .split_whitespace()
                            .filter_map(|w| w.chars().next())
                            .take(2)
                            .collect::<String>()
                            .to_uppercase();
                        let monogram = if monogram.is_empty() {
                            "AR".to_string()
                        } else {
                            monogram
                        };
                        if let Some(mix) = resolve_artist_radio_via_librespot(
                            sess,
                            &artist,
                            format!("◎ {} Radio", artist.name),
                            "ARTIST RADIO".to_string(),
                            monogram,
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
                        .send(CoreEvent::ErrorMessage(format!(
                            "Could not generate Artist Radio for '{}' — connect built-in player first.",
                            artist.name
                        )))
                        .await;
                });
            }

            UiCommand::AddToQueue(tracks) => {
                if tracks.is_empty() {
                    continue;
                }
                ensure_player_ready(
                    &config,
                    &event_tx,
                    &viz_tap,
                    &audio_output,
                    &mut player,
                    &mut resume,
                    &mut conn_seq,
                    &disconnected_tx,
                    &mut pending_reconnect_at,
                    user_stopped,
                )
                .await;
                if let Some(ref p) = player {
                    let snap = p.snapshot().await;
                    if snap.current_track.is_none() {
                        resume.record_play_tracks(&tracks, 0, None, false);
                        if let Err(e) = p.play_tracks(tracks, 0, None, false).await {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    } else {
                        let count = tracks.len();
                        let label = if count == 1 {
                            format!("Added '{}' to queue", tracks[0].name)
                        } else {
                            format!("Added {count} tracks to queue")
                        };
                        for t in &tracks {
                            if !user_queued.iter().any(|u| u.uri == t.uri) {
                                user_queued.push(t.clone());
                            }
                        }
                        let updated = p.append_to_queue_state(tracks).await;
                        let _ = event_tx.send(CoreEvent::PlaybackUpdated(updated)).await;
                        let _ = event_tx.send(CoreEvent::StatusMessage(label)).await;
                    }
                }
            }

            UiCommand::RemoveFromQueue(offset) => {
                if let Some(ref p) = player {
                    let (removed, updated) = p.remove_from_queue_state(offset).await;
                    if let Some(track) = removed {
                        user_queued.retain(|t| t.uri != track.uri);
                        staged_autoplay.retain(|t| t.uri != track.uri);
                        let _ = event_tx
                            .send(CoreEvent::StatusMessage(format!(
                                "Removed '{}' from queue",
                                track.name
                            )))
                            .await;
                    }
                    let _ = event_tx.send(CoreEvent::PlaybackUpdated(updated)).await;
                }
            }

            UiCommand::ClearQueue => {
                user_queued.clear();
                staged_autoplay.clear();
                if let Some(ref p) = player {
                    let updated = p.clear_upcoming_queue_state().await;
                    let _ = event_tx.send(CoreEvent::PlaybackUpdated(updated)).await;
                }
                let _ = event_tx
                    .send(CoreEvent::StatusMessage("Cleared upcoming queue".to_string()))
                    .await;
            }

            UiCommand::LoadAlbumTracks {
                album_id,
                album_name,
                cover_url,
            } => {
                let sess_opt = player
                    .as_ref()
                    .filter(|p| p.is_alive())
                    .map(|p| p.session());
                let api_opt = if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api, &event_tx).await;
                    Some(api.clone())
                } else {
                    None
                };
                let tx = event_tx.clone();
                let covers_dir = config.covers_cache_dir();
                let http_c = cover_http.clone();
                let sem_c = cover_sem.clone();
                let inflight_c = in_flight_covers.clone();
                tokio::spawn(async move {
                    let mut tracks = Vec::new();
                    if let Some(ref sess) = sess_opt {
                        if let Ok(list) = fetch_album_tracks_via_librespot(
                            sess,
                            &album_id,
                            &album_name,
                            cover_url.clone(),
                        )
                        .await
                        {
                            tracks = list;
                        }
                    }
                    if tracks.is_empty() {
                        if let Some(ref api) = api_opt {
                            match api
                                .album_tracks(&album_id, &album_name, cover_url.clone())
                                .await
                            {
                                Ok(list) => tracks = list,
                                Err(e) => {
                                    let _ = tx
                                        .send(CoreEvent::ErrorMessage(format!(
                                            "Failed to load album tracks: {e}"
                                        )))
                                        .await;
                                }
                            }
                        }
                    }
                    let urls: Vec<String> = tracks
                        .iter()
                        .filter_map(|t| t.cover_url.clone())
                        .take(4)
                        .collect();
                    if !urls.is_empty() {
                        spawn_cover_prefetch(urls, covers_dir, http_c, sem_c, inflight_c, tx.clone());
                    }
                    let _ = tx
                        .send(CoreEvent::AlbumTracksLoaded { album_id, tracks })
                        .await;
                });
            }

            UiCommand::OpenArtistByName(raw_name) => {
                let primary_name = raw_name
                    .split(',')
                    .next()
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                if primary_name.is_empty() {
                    continue;
                }
                let api_opt = if let Some(ref mut api) = web_api {
                    ensure_fresh_token(&config, api, &event_tx).await;
                    Some(api.clone())
                } else {
                    None
                };
                let sess_opt = player
                    .as_ref()
                    .filter(|p| p.is_alive())
                    .map(|p| p.session());
                let tx = event_tx.clone();
                let covers_dir = config.covers_cache_dir();
                let http_c = cover_http.clone();
                let sem_c = cover_sem.clone();
                let inflight_c = in_flight_covers.clone();
                tokio::spawn(async move {
                    let Some(api) = api_opt else {
                        let _ = tx
                            .send(CoreEvent::ErrorMessage(
                                "Connect Spotify Web API in Settings to open artist pages."
                                    .to_string(),
                            ))
                            .await;
                        return;
                    };
                    let search_q = format!("-a {primary_name}");
                    let found = api
                        .search_with_artists(&search_q)
                        .await
                        .ok()
                        .and_then(|res| {
                            res.artists
                                .iter()
                                .find(|a| a.name.eq_ignore_ascii_case(&primary_name))
                                .cloned()
                                .or_else(|| res.artists.into_iter().next())
                        });
                    let Some(artist) = found else {
                        let _ = tx
                            .send(CoreEvent::StatusMessage(format!(
                                "Artist '{primary_name}' not found"
                            )))
                            .await;
                        return;
                    };
                    let mut profile = if let Some(ref sess) = sess_opt {
                        fetch_artist_profile_via_librespot(sess, &artist)
                            .await
                            .unwrap_or_else(|| ArtistProfile {
                                artist: artist.clone(),
                                top_tracks: Vec::new(),
                                albums: Vec::new(),
                                related_artists: Vec::new(),
                            })
                    } else {
                        ArtistProfile {
                            artist: artist.clone(),
                            top_tracks: Vec::new(),
                            albums: Vec::new(),
                            related_artists: Vec::new(),
                        }
                    };
                    if profile.top_tracks.is_empty() {
                        if let Ok(fallback) = api.search_artist_tracks(&artist.name).await {
                            profile.top_tracks = fallback;
                        }
                    }
                    let mut urls = Vec::new();
                    if let Some(ref u) = profile.artist.image_url {
                        urls.push(u.clone());
                    }
                    for al in &profile.albums {
                        if let Some(ref u) = al.cover_url {
                            urls.push(u.clone());
                        }
                    }
                    if !urls.is_empty() {
                        spawn_cover_prefetch(urls, covers_dir, http_c, sem_c, inflight_c, tx.clone());
                    }
                    let _ = tx.send(CoreEvent::ArtistProfileLoaded(profile)).await;
                });
            }

            UiCommand::Logout => {
                user_stopped = true;
                pending_reconnect_at = None;
                user_queued.clear();
                staged_autoplay.clear();
                if let Some(p) = player.take() {
                    p.shutdown();
                }
                web_api = None;
                let _ = std::fs::remove_file(config.web_api_token_path());
                let _ = std::fs::remove_file(config.librespot_cache_dir().join("credentials.json"));
                let _ = event_tx
                    .send(CoreEvent::PlayerConnectionChanged(
                        ConnectionState::Disconnected,
                    ))
                    .await;
                let _ = event_tx
                    .send(CoreEvent::WebApiAuthRequired {
                        has_client_id: config.client_id.is_some(),
                    })
                    .await;
                let _ = event_tx.send(CoreEvent::LoggedOut).await;
                let _ = event_tx
                    .send(CoreEvent::StatusMessage(
                        "Signed out — saved Spotify sessions cleared.".to_string(),
                    ))
                    .await;
            }

            UiCommand::SaveClientId(raw_id) => {
                let trimmed = raw_id.trim().to_string();
                if trimmed.is_empty() || trimmed.len() < 16 {
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(
                            "Invalid SPOTIFY_CLIENT_ID — paste the 32-character Client ID from Spotify Developer Dashboard."
                                .to_string(),
                        ))
                        .await;
                    continue;
                }
                let env_path = std::env::current_dir()
                    .ok()
                    .map(|d| d.join(".env"))
                    .filter(|p| p.is_file())
                    .or_else(|| {
                        std::env::current_exe()
                            .ok()
                            .and_then(|p| p.parent().map(|d| d.join(".env")))
                    })
                    .unwrap_or_else(|| config.data_dir.join(".env"));
                let existing = std::fs::read_to_string(&env_path).unwrap_or_default();
                let mut replaced = false;
                let mut lines: Vec<String> = existing
                    .lines()
                    .map(|line| {
                        if line.trim_start().starts_with("SPOTIFY_CLIENT_ID=") {
                            replaced = true;
                            format!("SPOTIFY_CLIENT_ID={trimmed}")
                        } else {
                            line.to_string()
                        }
                    })
                    .collect();
                if !replaced {
                    lines.push(format!("SPOTIFY_CLIENT_ID={trimmed}"));
                }
                if !lines
                    .iter()
                    .any(|l| l.trim_start().starts_with("SPOTIFY_REDIRECT_URI="))
                {
                    lines.push(format!("SPOTIFY_REDIRECT_URI={}", config.redirect_uri));
                }
                let content = format!("{}\n", lines.join("\n"));
                match std::fs::write(&env_path, content) {
                    Ok(()) => {
                        config.client_id = Some(trimmed.clone());
                        let _ = event_tx.send(CoreEvent::ClientIdSaved).await;
                        let _ = event_tx
                            .send(CoreEvent::StatusMessage(format!(
                                "Saved SPOTIFY_CLIENT_ID to {} — click Re-authorize Spotify to connect.",
                                env_path.display()
                            )))
                            .await;
                    }
                    Err(e) => {
                        let _ = event_tx
                            .send(CoreEvent::ErrorMessage(format!(
                                "Failed to write .env: {e}"
                            )))
                            .await;
                    }
                }
            }

            UiCommand::OpenConfigFolder => {
                if let Err(e) = open::that(&config.data_dir) {
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(format!(
                            "Failed to open config folder: {e}"
                        )))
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

async fn ensure_fresh_token(
    config: &AppConfig,
    api: &mut SpotifyWebApi,
    event_tx: &EventSender<CoreEvent>,
) {
    if let Some(ref client_id) = config.client_id {
        match auth::get_or_refresh_token(client_id, &config.web_api_token_path()).await {
            Ok(Some(token)) => {
                if token != api.token() {
                    api.set_token(token);
                }
            }
            Ok(None) => {
                warn!("Web API token missing or expired without refresh token");
                let _ = event_tx
                    .send(CoreEvent::WebApiAuthRequired {
                        has_client_id: true,
                    })
                    .await;
            }
            Err(e) => {
                warn!("Web API token refresh failed: {e}");
                let _ = event_tx
                    .send(CoreEvent::ErrorMessage(format!(
                        "Spotify session refresh failed ({e}) — re-authorize in Settings (:auth)"
                    )))
                    .await;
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
            volume: 0.78,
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

#[allow(clippy::too_many_arguments)]
async fn reconnect_player(
    config: &AppConfig,
    event_tx: &EventSender<CoreEvent>,
    viz_tap: &Arc<AudioVizTap>,
    audio_output: &Arc<AudioOutputControl>,
    player: &mut Option<NativePlayer>,
    resume: &mut PlaybackResumeState,
    conn_id: u64,
    disconnected_tx: &UnboundedSender<PlayerInternalEvent>,
) -> anyhow::Result<()> {
    if let Some(old) = player.take() {
        resume.sync_from_player(&old).await;
        old.shutdown();
    }
    let new_p = NativePlayer::connect(
        config,
        event_tx.clone(),
        viz_tap.clone(),
        audio_output.clone(),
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
    audio_output: &Arc<AudioOutputControl>,
    player: &mut Option<NativePlayer>,
    resume: &mut PlaybackResumeState,
    conn_seq: &mut u64,
    disconnected_tx: &UnboundedSender<PlayerInternalEvent>,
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
        audio_output,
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
                spawn_cover_prefetch(
            urls,
            covers_dir,
            http.clone(),
            sem,
            in_flight,
            event_tx.clone(),
        );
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
        //    Also harvest artist genres from short_term + medium_term top artists for local genre segregation.
        let mut artist_candidates = api.top_artists(50).await.unwrap_or_default();
        let medium_artists = api
            .top_artists_with_range(50, "medium_term")
            .await
            .unwrap_or_default();
        let mut genre_pairs: Vec<(String, Vec<String>)> = Vec::new();
        for a in artist_candidates.iter().chain(medium_artists.iter()) {
            if !a.genres.is_empty() {
                genre_pairs.push((a.name.trim().to_lowercase(), a.genres.clone()));
            }
        }
        if !genre_pairs.is_empty() {
            let synced_clusters = if let Ok(mut guard) = cache.lock() {
                if let Some(ref mut c) = *guard {
                    let _ = c.upsert_artist_genres(&genre_pairs, unix_now());
                    Some(load_rec_data_from_cache(c).resolved_artist_clusters(unix_now()))
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(artist_genres) = synced_clusters {
                if !artist_genres.is_empty() {
                    let _ = event_tx
                        .send(CoreEvent::TrackMetadataSynced {
                            track_bpms: Vec::new(),
                            artist_genres,
                        })
                        .await;
                }
            }
        }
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
                if !top_candidates.is_empty() {
                    let _ = c.save_tracks("top", &top_candidates);
                }
            }
        }

        // Hydrate local `rec_candidates` pool in background from up to 3 top radio seeds
        if let Some(ref sess) = session_opt {
            let radio_seeds: Vec<Track> = top_candidates.iter().take(3).cloned().collect();
            let sess_clone = sess.clone();
            let cache_clone = cache.clone();
            tokio::spawn(async move {
                for seed in radio_seeds {
                    let tracks = fetch_radio_tracks_via_librespot(&sess_clone, &seed, 18).await;
                    if !tracks.is_empty() {
                        if let Ok(mut guard) = cache_clone.lock() {
                            if let Some(ref mut c) = *guard {
                                let _ = c.save_rec_candidates(
                                    &seed.uri,
                                    "spclient_radio",
                                    &tracks,
                                    unix_now(),
                                );
                            }
                        }
                    }
                }
            });
        }

        let mut all_mixes = if let Ok(guard) = cache.lock() {
            guard
                .as_ref()
                .map(|c| load_rec_data_from_cache(c).build_virtual_mixes(updated_at, None, None))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        all_mixes.extend(mixes);

        let urls: Vec<String> = all_mixes.iter().filter_map(|m| m.cover_url.clone()).collect();
        spawn_cover_prefetch(
            urls,
            covers_dir,
            http.clone(),
            sem,
            in_flight,
            event_tx.clone(),
        );

        let _ = event_tx
            .send(CoreEvent::HomeMixesLoaded {
                mixes: all_mixes,
                updated_at,
            })
            .await;

        // Enrich any newly discovered artists from refreshed Home mixes
        spawn_artist_genre_enrichment(cache.clone(), http.clone(), event_tx.clone(), 30);
    });
}

/// Fetches primary genre tags for uncached artists via public iTunes Search API (no API key needed),
/// persists them permanently into SQLite `artist_genres`, and streams `TrackMetadataSynced` to UI.
fn spawn_artist_genre_enrichment(
    cache: SharedCache,
    http: Client,
    event_tx: EventSender<CoreEvent>,
    max_artists: usize,
) {
    tokio::spawn(async move {
        let missing: Vec<(String, String)> = {
            let Ok(guard) = cache.lock() else {
                return;
            };
            let Some(ref c) = *guard else {
                return;
            };
            let rec = load_rec_data_from_cache(c);
            let mut seen: HashSet<String> = rec.artist_genres.keys().cloned().collect();
            let mut queue: Vec<(String, String)> = Vec::new();

            for t in rec
                .top_tracks
                .iter()
                .chain(rec.liked_tracks.iter())
                .chain(rec.recent_tracks.iter())
                .chain(rec.candidates.iter().map(|(t, _, _)| t))
            {
                let display = t
                    .artists
                    .split(',')
                    .next()
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                let key = display.to_lowercase();
                if key.len() >= 2 && seen.insert(key.clone()) {
                    queue.push((key, display));
                    if queue.len() >= max_artists {
                        break;
                    }
                }
            }
            queue
        };

        if missing.is_empty() {
            return;
        }

        let mut pending_batch: Vec<(String, Vec<String>)> = Vec::new();
        for (idx, (artist_key, display_name)) in missing.into_iter().enumerate() {
            let encoded =
                url::form_urlencoded::byte_serialize(display_name.as_bytes()).collect::<String>();
            let url = format!(
                "https://itunes.apple.com/search?term={encoded}&entity=musicArtist&limit=3"
            );
            if let Ok(resp) = http
                .get(&url)
                .timeout(Duration::from_secs(4))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<serde_json::Value>().await {
                        if let Some(results) = val.get("results").and_then(|v| v.as_array()) {
                            let best = results
                                .iter()
                                .find(|r| {
                                    r.get("artistName")
                                        .and_then(|v| v.as_str())
                                        .map(|n| n.trim().to_lowercase() == artist_key)
                                        .unwrap_or(false)
                                })
                                .or_else(|| results.first());

                            if let Some(genre) = best
                                .and_then(|r| r.get("primaryGenreName"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.trim().to_lowercase())
                                .filter(|s| !s.is_empty())
                            {
                                pending_batch.push((artist_key, vec![genre]));
                            }
                        }
                    }
                }
            }

            // Flush every 4 discovered artists so tags appear live in UI within seconds
            if pending_batch.len() >= 4 || (idx > 0 && idx % 10 == 0 && !pending_batch.is_empty()) {
                let batch = std::mem::take(&mut pending_batch);
                let synced = if let Ok(mut guard) = cache.lock() {
                    if let Some(ref mut c) = *guard {
                        let _ = c.upsert_artist_genres(&batch, unix_now());
                        Some(load_rec_data_from_cache(c).resolved_artist_clusters(unix_now()))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(artist_genres) = synced {
                    let _ = event_tx
                        .send(CoreEvent::TrackMetadataSynced {
                            track_bpms: Vec::new(),
                            artist_genres,
                        })
                        .await;
                }
            }

            tokio::time::sleep(Duration::from_millis(220)).await;
        }

        if !pending_batch.is_empty() {
            let synced = if let Ok(mut guard) = cache.lock() {
                if let Some(ref mut c) = *guard {
                    let _ = c.upsert_artist_genres(&pending_batch, unix_now());
                    Some(load_rec_data_from_cache(c).resolved_artist_clusters(unix_now()))
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(artist_genres) = synced {
                let _ = event_tx
                    .send(CoreEvent::TrackMetadataSynced {
                        track_bpms: Vec::new(),
                        artist_genres,
                    })
                    .await;
            }
        }
    });
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Returns a stable daily snapshot for any `rec:*` virtual playlist so its tracklist does not
/// drift after every played song. Regenerates when `force_regenerate` is true, when the day
/// bucket rolls over, or when no snapshot exists yet. Newly disliked tracks and muted artists
/// are filtered out cleanly without scrambling the rest of the list.
fn get_or_generate_virtual_playlist(
    cache: &SharedCache,
    playlist_id: &str,
    now_s: i64,
    current_track: Option<&Track>,
    current_vibe: Option<(u16, f32)>,
    count: usize,
    force_regenerate: bool,
) -> Vec<Track> {
    let day_bucket = now_s / 86_400;
    let Ok(mut guard) = cache.lock() else {
        return Vec::new();
    };
    let Some(ref mut c) = *guard else {
        return Vec::new();
    };

    if !force_regenerate {
        if let Ok(Some((cached_tracks, _seed_uri))) =
            c.load_rec_playlist_snapshot(playlist_id, day_bucket)
        {
            let feedback = c.load_feedback().unwrap_or_default();
            let mut disliked: HashSet<String> = HashSet::new();
            let mut muted: HashSet<String> = HashSet::new();
            for fb in feedback {
                match fb.kind {
                    FeedbackKind::Dislike => {
                        disliked.insert(fb.target_uri);
                    }
                    FeedbackKind::MuteArtist => {
                        muted.insert(fb.target_uri.to_lowercase());
                        muted.insert(fb.label.trim().to_lowercase());
                    }
                }
            }
            let filtered: Vec<Track> = cached_tracks
                .into_iter()
                .filter(|t| {
                    !disliked.contains(&t.uri) && !muted.contains(&rec_artist_key(&t.artists))
                })
                .collect();
            if !filtered.is_empty() {
                return filtered;
            }
        }
    }

    let generated = load_rec_data_from_cache(c).generate_virtual_playlist(
        playlist_id,
        now_s,
        current_track,
        current_vibe,
        count,
    );
    if !generated.is_empty() {
        let seed_uri = current_track.map(|t| t.uri.as_str()).unwrap_or("");
        let _ = c.save_rec_playlist_snapshot(playlist_id, day_bucket, seed_uri, &generated, now_s);
    }
    generated
}

fn spotify_track_id_from_uri(uri: &str) -> Option<&str> {
    let id = uri.strip_prefix("spotify:track:")?;
    if id.len() >= 10 && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        Some(id)
    } else {
        None
    }
}

/// Background BPM & energy enricher:
/// 1. ReccoBeats Public API (`GET /v1/audio-features?ids=...`) — batch lookup by Spotify Track ID.
/// 2. Deezer Public API (`GET /search` -> `GET /track/{id}`) — fallback for tracks missing in ReccoBeats.
/// Results are stored permanently in SQLite `track_audio_profile` with `sample_count = 10_000`
/// so noisy passive PCM estimation never overwrites verified BPM values.
fn spawn_bpm_enrichment(
    tracks: Vec<Track>,
    cache: SharedCache,
    http: Client,
    in_flight: Arc<StdMutex<HashSet<String>>>,
    event_tx: EventSender<CoreEvent>,
    invalidate_mood_snapshots: bool,
) {
    tokio::spawn(async move {
        let pending: Vec<(Track, String)> = {
            let existing_api_uris: HashSet<String> = if let Ok(guard) = cache.lock() {
                guard
                    .as_ref()
                    .and_then(|c| c.load_audio_profiles().ok())
                    .map(|profs| {
                        profs
                            .into_iter()
                            .filter(|p| {
                                p.sample_count >= MetadataCache::API_PROFILE_SAMPLE_COUNT
                                    && p.bpm >= 40.0
                            })
                            .map(|p| p.track_uri)
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                HashSet::new()
            };

            let Ok(mut inflight_guard) = in_flight.lock() else {
                return;
            };
            let mut out = Vec::new();
            for t in tracks {
                let Some(sp_id) = spotify_track_id_from_uri(&t.uri).map(str::to_string) else {
                    continue;
                };
                if existing_api_uris.contains(&t.uri) {
                    continue;
                }
                if inflight_guard.insert(t.uri.clone()) {
                    out.push((t, sp_id));
                }
            }
            out
        };

        if pending.is_empty() {
            return;
        }

        let mut resolved_uris: HashSet<String> = HashSet::new();

        // 1. Batch lookup via ReccoBeats API (up to 40 Spotify track IDs per call)
        for chunk in pending.chunks(40) {
            let ids_param: String = chunk
                .iter()
                .map(|(_, id)| id.as_str())
                .collect::<Vec<_>>()
                .join(",");
            let url = format!("https://api.reccobeats.com/v1/audio-features?ids={ids_param}");
            let mut batch_bpms: Vec<(String, u16)> = Vec::new();
            let mut batch_profiles: Vec<(String, f32, Option<f32>)> = Vec::new();

            if let Ok(resp) = http
                .get(&url)
                .timeout(Duration::from_secs(8))
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(val) = resp.json::<serde_json::Value>().await {
                        if let Some(items) = val.get("content").and_then(|v| v.as_array()) {
                            for item in items {
                                let Some(href) = item.get("href").and_then(|v| v.as_str()) else {
                                    continue;
                                };
                                let sp_id = href
                                    .rsplit('/')
                                    .next()
                                    .unwrap_or("")
                                    .split('?')
                                    .next()
                                    .unwrap_or("");
                                if sp_id.is_empty() {
                                    continue;
                                }
                                let tempo = item
                                    .get("tempo")
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.0) as f32;
                                if !(40.0..=240.0).contains(&tempo) {
                                    continue;
                                }
                                let energy = item
                                    .get("energy")
                                    .and_then(|v| v.as_f64())
                                    .map(|e| (e as f32).clamp(0.05, 1.0));
                                let uri = format!("spotify:track:{sp_id}");
                                resolved_uris.insert(uri.clone());
                                batch_bpms.push((uri.clone(), tempo.round() as u16));
                                batch_profiles.push((uri, tempo, energy));
                            }
                        }
                    }
                }
            }

            if !batch_profiles.is_empty() {
                let now_s = unix_now();
                if let Ok(mut guard) = cache.lock() {
                    if let Some(ref mut c) = *guard {
                        for (uri, tempo, energy) in &batch_profiles {
                            let _ = c.upsert_api_audio_profile(uri, *tempo, *energy, now_s);
                        }
                    }
                }
                let _ = event_tx
                    .send(CoreEvent::TrackMetadataSynced {
                        track_bpms: batch_bpms,
                        artist_genres: Vec::new(),
                    })
                    .await;
            }
        }

        // 2. Fallback via Deezer Public API for tracks not present in ReccoBeats (capped at 12 per call)
        let missing_for_deezer: Vec<&Track> = pending
            .iter()
            .filter(|(t, _)| !resolved_uris.contains(&t.uri))
            .map(|(t, _)| t)
            .take(12)
            .collect();

        let mut dz_bpms: Vec<(String, u16)> = Vec::new();
        for track in missing_for_deezer {
            let artist = track
                .artists
                .split(',')
                .next()
                .map(str::trim)
                .unwrap_or("");
            if artist.is_empty() || track.name.trim().is_empty() {
                continue;
            }
            let query = format!("{artist} {}", track.name.trim());
            let encoded =
                url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
            let search_url = format!("https://api.deezer.com/search?q={encoded}&limit=3");

            let dz_id: Option<u64> = if let Ok(resp) = http
                .get(&search_url)
                .timeout(Duration::from_secs(5))
                .send()
                .await
            {
                if resp.status().is_success() {
                    resp.json::<serde_json::Value>()
                        .await
                        .ok()
                        .and_then(|v| {
                            v.get("data")
                                .and_then(|d| d.as_array())
                                .and_then(|arr| arr.first())
                                .and_then(|first| first.get("id"))
                                .and_then(|id| id.as_u64())
                        })
                } else {
                    None
                }
            } else {
                None
            };

            if let Some(id) = dz_id {
                let track_url = format!("https://api.deezer.com/track/{id}");
                if let Ok(resp) = http
                    .get(&track_url)
                    .timeout(Duration::from_secs(5))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(val) = resp.json::<serde_json::Value>().await {
                            let bpm = val
                                .get("bpm")
                                .and_then(|v| v.as_f64())
                                .unwrap_or(0.0) as f32;
                            if (40.0..=240.0).contains(&bpm) {
                                let now_s = unix_now();
                                if let Ok(mut guard) = cache.lock() {
                                    if let Some(ref mut c) = *guard {
                                        let _ =
                                            c.upsert_api_audio_profile(&track.uri, bpm, None, now_s);
                                    }
                                }
                                dz_bpms.push((track.uri.clone(), bpm.round() as u16));
                                if dz_bpms.len() >= 4 {
                                    let flush = std::mem::take(&mut dz_bpms);
                                    let _ = event_tx
                                        .send(CoreEvent::TrackMetadataSynced {
                                            track_bpms: flush,
                                            artist_genres: Vec::new(),
                                        })
                                        .await;
                                }
                            }
                        }
                    }
                }
            }

            tokio::time::sleep(Duration::from_millis(140)).await;
        }

        if !dz_bpms.is_empty() {
            let _ = event_tx
                .send(CoreEvent::TrackMetadataSynced {
                    track_bpms: dz_bpms,
                    artist_genres: Vec::new(),
                })
                .await;
        }

        // If startup enrichment populated fresh API BPMs, clear stale mood snapshots so
        // Chill / Energy / Focus / Night pick tracks strictly within their true BPM ranges.
        if invalidate_mood_snapshots && !resolved_uris.is_empty() {
            if let Ok(mut guard) = cache.lock() {
                if let Some(ref mut c) = *guard {
                    for mood in MoodPreset::ALL {
                        let _ = c.clear_rec_playlist_snapshots(Some(&mood.playlist_id()));
                    }
                }
            }
        }
    });
}

/// Merges local SQLite `play_history` (most recent first) on top of Spotify Web API / cached
/// `recent` tracks, deduplicating by URI and relink-safe track identity.
pub(crate) fn merge_recent_tracks(
    history: &[PlayHistoryEntry],
    fallback_recent: &[Track],
    limit: usize,
) -> Vec<Track> {
    let mut out: Vec<Track> = Vec::with_capacity(limit);
    for entry in history {
        if out.len() >= limit {
            break;
        }
        if !out.iter().any(|existing| existing.matches_playback(&entry.track)) {
            out.push(entry.track.clone());
        }
    }
    for track in fallback_recent {
        if out.len() >= limit {
            break;
        }
        if !out.iter().any(|existing| existing.matches_playback(track)) {
            out.push(track.clone());
        }
    }
    out
}

fn build_merged_recent_from_cache(
    cache: &MetadataCache,
    api_recent: Option<&[Track]>,
    limit: usize,
) -> Vec<Track> {
    let history = cache.load_play_history(limit * 2).unwrap_or_default();
    let fallback: Vec<Track> = match api_recent {
        Some(slice) => slice.to_vec(),
        None => cache.load_tracks("recent").unwrap_or_default(),
    };
    merge_recent_tracks(&history, &fallback, limit)
}

#[allow(clippy::too_many_arguments)]
async fn finalize_played_track(
    prev_track: Track,
    started_at: i64,
    started_inst: std::time::Instant,
    pending_user_skip: bool,
    reached_end_of_track: bool,
    context_uri: &Option<String>,
    last_completed_seeds: &mut Vec<Track>,
    viz_tap: &Arc<AudioVizTap>,
    cache: &SharedCache,
    event_tx: &EventSender<CoreEvent>,
    now_s: i64,
) {
    let listened_ms = started_inst
        .elapsed()
        .as_millis()
        .min(u32::MAX as u128) as u32;
    if listened_ms < 2_500 && !reached_end_of_track {
        viz_tap.reset_passive_profile();
        return;
    }

    let (mut completed, mut skipped_early) =
        classify_play(listened_ms, prev_track.duration_ms, pending_user_skip);
    if reached_end_of_track {
        completed = true;
        skipped_early = false;
    }

    let entry = PlayHistoryEntry {
        track: prev_track.clone(),
        started_at,
        listened_ms: listened_ms.max(if reached_end_of_track {
            prev_track.duration_ms
        } else {
            0
        }),
        completed,
        skipped_early,
        source_context: context_uri
            .clone()
            .unwrap_or_else(|| "queue".to_string()),
    };

    if completed && !skipped_early {
        last_completed_seeds.push(prev_track.clone());
        if last_completed_seeds.len() > 5 {
            last_completed_seeds.remove(0);
        }
    }

    let passive_prof = viz_tap.take_passive_profile();
    let mut saved_bpm: Option<(String, u16)> = None;
    let mut updated_recent: Option<Vec<Track>> = None;

    if let Ok(mut guard) = cache.lock() {
        if let Some(ref mut c) = *guard {
            let _ = c.record_play(&entry);
            let merged = build_merged_recent_from_cache(c, None, 50);
            let _ = c.save_tracks("recent", &merged);
            updated_recent = Some(merged);

            if let Some((bpm, energy, bass, mid, treble, sample_count)) = passive_prof {
                if listened_ms >= 15_000 {
                    let _ = c.upsert_audio_profile(&TrackAudioProfile {
                        track_uri: prev_track.uri.clone(),
                        bpm,
                        energy,
                        bass,
                        mid,
                        treble,
                        sample_count,
                        updated_at: now_s,
                    });
                    if bpm >= 50.0 {
                        saved_bpm = Some((prev_track.uri.clone(), bpm.round() as u16));
                    }
                }
            }
        }
    }

    if let Some(recent) = updated_recent {
        let _ = event_tx.send(CoreEvent::RecentTracksLoaded(recent)).await;
    }
    if let Some((uri, bpm_u16)) = saved_bpm {
        let _ = event_tx
            .send(CoreEvent::TrackMetadataSynced {
                track_bpms: vec![(uri, bpm_u16)],
                artist_genres: Vec::new(),
            })
            .await;
    }
}

fn load_rec_data_from_cache(c: &MetadataCache) -> RecEngineData {
    let audio_profiles = c
        .load_audio_profiles()
        .unwrap_or_default()
        .into_iter()
        .map(|p| (p.track_uri.clone(), p))
        .collect();
    RecEngineData {
        history: c.load_play_history(800).unwrap_or_default(),
        feedback: c.load_feedback().unwrap_or_default(),
        audio_profiles,
        artist_genres: c.load_artist_genres().unwrap_or_default(),
        liked_tracks: c.load_tracks("liked").unwrap_or_default(),
        top_tracks: c.load_tracks("top").unwrap_or_default(),
        recent_tracks: c.load_tracks("recent").unwrap_or_default(),
        candidates: c.load_rec_candidates(800).unwrap_or_default(),
    }
}

fn feedback_event_from_entries(entries: &[FeedbackEntry]) -> CoreEvent {
    let mut disliked_uris = Vec::new();
    let mut muted_artists = Vec::new();
    for e in entries {
        match e.kind {
            FeedbackKind::Dislike => disliked_uris.push(e.target_uri.clone()),
            FeedbackKind::MuteArtist => muted_artists.push(e.label.clone()),
        }
    }
    CoreEvent::FeedbackUpdated {
        disliked_uris,
        muted_artists,
        can_undo: !entries.is_empty(),
    }
}

fn spawn_autoplay_fetch(
    seed: Track,
    exclude_uris: HashSet<String>,
    session_opt: Option<Session>,
    web_api_opt: Option<SpotifyWebApi>,
    cache: SharedCache,
    live_vibe: Option<(u16, f32)>,
    autoplay_tx: UnboundedSender<(String, Vec<Track>)>,
) {
    tokio::spawn(async move {
        let mut raw_candidates = Vec::new();
        if let Some(ref sess) = session_opt {
            raw_candidates = fetch_radio_tracks_via_librespot(sess, &seed, 20).await;
            if !raw_candidates.is_empty() {
                if let Ok(mut guard) = cache.lock() {
                    if let Some(ref mut c) = *guard {
                        let _ = c.save_rec_candidates(
                            &seed.uri,
                            "autoplay_radio",
                            &raw_candidates,
                            unix_now(),
                        );
                    }
                }
            }
        }
        if raw_candidates.is_empty() {
            if let Some(ref api) = web_api_opt {
                if let Ok(sim) = api.similar_tracks(&seed, 16).await {
                    raw_candidates = sim;
                }
            }
        }

        let ranked = if let Ok(guard) = cache.lock() {
            if let Some(ref c) = *guard {
                let data = load_rec_data_from_cache(c);
                let vibe_tuple = live_vibe.and_then(|(bpm, energy)| {
                    (bpm > 0 || energy > 0.01)
                        .then_some((bpm as f32, energy, energy * 0.9, energy * 0.8, energy * 0.6))
                });
                data.rank_autoplay_candidates(&raw_candidates, &exclude_uris, unix_now(), vibe_tuple, 8)
            } else {
                raw_candidates.into_iter().take(8).collect()
            }
        } else {
            raw_candidates.into_iter().take(8).collect()
        };

        let _ = autoplay_tx.send((seed.name, ranked));
    });
}

#[cfg(test)]
mod tests {
    use super::merge_recent_tracks;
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
