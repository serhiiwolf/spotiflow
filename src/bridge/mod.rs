mod history;
mod library;
mod mixes;
mod playback;

use history::{
    build_merged_recent_from_cache, feedback_event_from_entries, finalize_played_track,
    load_rec_data_from_cache, spawn_autoplay_fetch, ActiveTrackTimer,
};
use library::{
    spawn_cover_prefetch, spawn_liked_pagination, spawn_playlist_tracks_pagination,
    spawn_playlists_refresh,
};
use mixes::{
    get_or_generate_virtual_playlist, monogram_for_track, spawn_artist_genre_enrichment,
    spawn_bpm_enrichment, spawn_home_mixes_refresh, unix_now,
};
use playback::{ensure_fresh_token, ensure_player_ready, reconnect_player, PlaybackResumeState};

use crate::audio_output::{list_output_devices, AudioOutputControl};
use crate::audio_viz::AudioVizTap;
use crate::cache::MetadataCache;
use crate::config::AppConfig;
use crate::models::{
    ArtistProfile, ConnectionState, CoreEvent, FeedbackEntry, FeedbackKind, HomeMixSource,
    MoodPreset, RepeatMode, Track, TrackAudioProfile, UiCommand,
};
use crate::recommendations::primary_artist_key as rec_artist_key;
use crate::spotify::api::SpotifyWebApi;
use crate::spotify::auth;
use crate::spotify::player::{
    fetch_album_tracks_via_librespot, fetch_artist_profile_via_librespot,
    fetch_radio_playlist_tracks_via_librespot, is_recoverable_player_error,
    resolve_artist_radio_via_librespot, resolve_radio_mix_via_librespot, NativePlayer,
    PlayerInternalEvent,
};
use crate::ui::theme::{load_saved_audio_output, save_audio_output_pref};
use async_channel::{Receiver as EventReceiver, Sender as EventSender};
use reqwest::Client;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::thread;
use std::time::Duration;
use tokio::sync::{
    mpsc::{self, UnboundedReceiver, UnboundedSender},
    Semaphore,
};
use tracing::{error, info, warn};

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
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(20))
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
    let mut conn_seq: u64 = 0;
    let mut oauth_in_flight = false;
    let (oauth_tx, mut oauth_rx) = mpsc::unbounded_channel::<anyhow::Result<(String, SpotifyWebApi)>>();
    let mut user_stopped = false;
    let (disconnected_tx, mut disconnected_rx) = mpsc::unbounded_channel::<PlayerInternalEvent>();
    let mut pending_reconnect_at: Option<tokio::time::Instant> = None;
    let mut reconnect_attempts: u32 = 0;

    // Recommendation & Autoplay runtime state
    let mut autoplay_enabled = true;
    let mut autoplay_in_flight = false;
    let mut autoplay_gen: u64 = 0;
    let mut autoplay_in_flight_gen: Option<u64> = None;
    let mut queue_hydrate_gen: u64 = 0;
    let mut queue_hydrating = false;
    let mut hydrate_track_changed = false;
    let mut rec_rotation_salt: u64 = 0;
    let mut session_played_uris: Vec<String> = Vec::new();
    let (autoplay_tx, mut autoplay_rx) = mpsc::unbounded_channel::<(String, Vec<Track>)>();
    let (queue_hydrate_tx, mut queue_hydrate_rx) =
        mpsc::unbounded_channel::<(u64, Vec<Track>)>();
    let mut staged_autoplay: Vec<Track> = Vec::new();
    let mut user_queued: Vec<Track> = Vec::new();
    let mut queue_reordered: bool = false;
    let mut active_track_started: Option<(Track, ActiveTrackTimer)> = None;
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

    loop {
        let cmd = tokio::select! {
            _ = vibe_tick.tick() => {
                if let Some((ref cur_track, _)) = active_track_started {
                    if let Some(ref p) = player {
                        let snap = p.snapshot().await;
                        viz_tap.update_waveform_position(snap.position_ms, snap.duration_ms);
                    }
                    if let Some((wf_uri, wf_dur, wf_bins)) = viz_tap.take_dirty_waveform() {
                        if let Ok(mut guard) = cache.lock() {
                            if let Some(ref mut c) = *guard {
                                let _ = c.upsert_track_waveform(&wf_uri, wf_dur, &wf_bins, unix_now());
                            }
                        }
                        if wf_uri == cur_track.uri {
                            let _ = event_tx
                                .send(CoreEvent::WaveformUpdated {
                                    track_uri: wf_uri,
                                    bins: wf_bins,
                                })
                                .await;
                        }
                    }
                }
                if let Some((bpm, energy)) = viz_tap.current_passive_snapshot() {
                    if bpm > 0 {
                        // Persist passive PCM BPM mid-song once >= 10s have elapsed
                        // (upsert_audio_profile never overwrites an authoritative API BPM).
                        if let Some((ref cur_track, ref timer)) = active_track_started {
                            if bpm >= 50 && timer.elapsed_ms() >= 10_000 {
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
                                                    sample_count: pcnt.min(MetadataCache::API_PROFILE_SAMPLE_COUNT - 1),
                                                    updated_at: unix_now(),
                                                    musical_key: None,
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
            maybe_oauth = oauth_rx.recv() => {
                oauth_in_flight = false;
                if let Some(res) = maybe_oauth {
                    match res {
                        Ok((name, api)) => {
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
                                playlists_gen.clone(),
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
                                in_flight_bpm.clone(),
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
                continue;
            }
            maybe_hydrated = queue_hydrate_rx.recv() => {
                if let Some((gen_id, tracks)) = maybe_hydrated {
                    if gen_id == queue_hydrate_gen {
                        queue_hydrating = false;
                        if !tracks.is_empty() {
                            if let Some(ref p) = player {
                                let snap = p
                                    .replace_queue_state(tracks, hydrate_track_changed)
                                    .await;
                                let _ = event_tx.send(CoreEvent::PlaybackUpdated(snap)).await;
                            }
                        }
                    }
                }
                continue;
            }
            maybe_auto = autoplay_rx.recv() => {
                autoplay_in_flight = false;
                let matches_gen = autoplay_in_flight_gen.take() == Some(autoplay_gen);
                if matches_gen {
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
                        PlayerInternalEvent::PlaybackStateChanged(ev_conn_id, is_playing) => {
                            if player.as_ref().map(|p| p.conn_id()) != Some(ev_conn_id) {
                                continue;
                            }
                            if let Some((_, ref mut timer)) = active_track_started {
                                timer.set_playing(is_playing);
                            }
                        }
                        PlayerInternalEvent::TrackChanged(ev_conn_id, new_track) => {
                            if player.as_ref().map(|p| p.conn_id()) != Some(ev_conn_id) {
                                continue;
                            }
                            if queue_hydrating {
                                hydrate_track_changed = true;
                            }
                            let now_s = unix_now();
                            // 1. Finalize previous track history + passive audio profile + live Recent sync
                            if let Some((prev_track, timer)) = active_track_started.take() {
                                if prev_track.uri != new_track.uri {
                                    finalize_played_track(
                                        prev_track,
                                        timer,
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
                                    active_track_started = Some((prev_track, timer));
                                }
                            } else {
                                viz_tap.reset_passive_profile();
                            }
                            pending_user_skip = false;
                            // Remove played track from user_queued / staged_autoplay if it came from there
                            user_queued.retain(|t| t.uri != new_track.uri);
                            staged_autoplay.retain(|t| t.uri != new_track.uri);
                            if session_played_uris.last().map(String::as_str) != Some(new_track.uri.as_str()) {
                                session_played_uris.push(new_track.uri.clone());
                                if session_played_uris.len() > 120 {
                                    session_played_uris.remove(0);
                                }
                            }
                            if active_track_started.is_none() {
                                active_track_started = Some((new_track.clone(), ActiveTrackTimer::new(now_s)));
                            }
                            // Flush previous track's dirty waveform & load cached waveform for the new track
                            if let Some((wf_uri, wf_dur, wf_bins)) = viz_tap.take_dirty_waveform() {
                                if let Ok(mut guard) = cache.lock() {
                                    if let Some(ref mut c) = *guard {
                                        let _ = c.upsert_track_waveform(&wf_uri, wf_dur, &wf_bins, now_s);
                                    }
                                }
                            }
                            let cached_wf = cache
                                .lock()
                                .ok()
                                .and_then(|g| g.as_ref().and_then(|c| c.get_track_waveform(&new_track.uri).ok().flatten()));
                            viz_tap.reset_waveform(&new_track.uri, new_track.duration_ms, cached_wf);
                            let _ = event_tx
                                .send(CoreEvent::WaveformUpdated {
                                    track_uri: new_track.uri.clone(),
                                    bins: cached_wf.unwrap_or([0; 240]),
                                })
                                .await;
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
                            if autoplay_enabled
                                && !autoplay_in_flight
                                && !queue_hydrating
                                && resume.repeat_mode == RepeatMode::Off
                            {
                                if let Some(ref p) = player {
                                    let snap = p.snapshot().await;
                                    let remaining = snap
                                        .queue_index
                                        .map(|ix| snap.queue.len().saturating_sub(ix + 1))
                                        .unwrap_or(0);
                                    if remaining <= 2 && staged_autoplay.len() < 4 {
                                        autoplay_in_flight = true;
                                        autoplay_in_flight_gen = Some(autoplay_gen);
                                        let seed = last_completed_seeds
                                            .last()
                                            .cloned()
                                            .unwrap_or_else(|| new_track.clone());
                                        let exclude: HashSet<String> = snap
                                            .queue
                                            .iter()
                                            .map(|t| t.uri.clone())
                                            .chain(session_played_uris.iter().cloned())
                                            .chain(std::iter::once(new_track.uri.clone()))
                                            .collect();
                                        let recent_uris = collect_autoplay_recent_uris(
                                            &session_played_uris,
                                            &snap.queue,
                                            &cache,
                                        );
                                        spawn_autoplay_fetch(
                                            seed,
                                            exclude,
                                            recent_uris,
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
                        PlayerInternalEvent::EndOfTrack(ev_conn_id) => {
                            if player.as_ref().map(|p| p.conn_id()) != Some(ev_conn_id) {
                                continue;
                            }
                            viz_tap.finalize_waveform_tail();
                            if let Some((wf_uri, wf_dur, wf_bins)) = viz_tap.take_dirty_waveform() {
                                if let Ok(mut guard) = cache.lock() {
                                    if let Some(ref mut c) = *guard {
                                        let _ = c.upsert_track_waveform(&wf_uri, wf_dur, &wf_bins, unix_now());
                                    }
                                }
                                let _ = event_tx
                                    .send(CoreEvent::WaveformUpdated {
                                        track_uri: wf_uri,
                                        bins: wf_bins,
                                    })
                                    .await;
                            }
                            // Record the completed track immediately into play_history & Recently Played
                            if let Some((prev_track, timer)) = active_track_started.take() {
                                finalize_played_track(
                                    prev_track,
                                    timer,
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
                            // Transition seamlessly into reordered queue, manually queued tracks, or Smart Autoplay
                            let mut handled_end_transition = false;
                            if queue_reordered && resume.repeat_mode == RepeatMode::Off {
                                queue_reordered = false;
                                if let Some(ref p) = player {
                                    let snap = p.snapshot().await;
                                    let base = snap.queue_index.unwrap_or(0);
                                    let upcoming: Vec<Track> =
                                        snap.queue.iter().skip(base + 1).cloned().collect();
                                    if !upcoming.is_empty() {
                                        handled_end_transition = true;
                                        user_queued.retain(|u| {
                                            !upcoming.iter().any(|t| t.uri == u.uri)
                                        });
                                        resume.record_play_tracks(&upcoming, 0, None, false);
                                        if let Err(e) = p.play_tracks(upcoming, 0, None, false).await
                                        {
                                            warn!("Reordered queue transition failed: {e}");
                                        }
                                    }
                                }
                            }
                            if !handled_end_transition
                                && resume.repeat_mode == RepeatMode::Off
                                && !user_queued.is_empty()
                            {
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
                            } else if !handled_end_transition
                                && autoplay_enabled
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
                    true,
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
                    true,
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
                        ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                        if let Some(ref api) = web_api {
                                spawn_home_mixes_refresh(
                                    api.clone(),
                                    Some(session_clone),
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
                if oauth_in_flight {
                    let _ = event_tx
                        .send(CoreEvent::StatusMessage(
                            "Spotify OAuth is already waiting in browser...".to_string(),
                        ))
                        .await;
                    continue;
                }
                oauth_in_flight = true;

                let _ = event_tx
                    .send(CoreEvent::StatusMessage(
                        "Opening browser for Spotify OAuth PKCE...".to_string(),
                    ))
                    .await;

                let client_id_owned = client_id.clone();
                let redirect_uri = config.redirect_uri.clone();
                let token_path = config.web_api_token_path();
                let oauth_tx_c = oauth_tx.clone();
                tokio::spawn(async move {
                    let res = match auth::authorize_pkce_interactive(
                        &client_id_owned,
                        &redirect_uri,
                        &token_path,
                    )
                    .await
                    {
                        Ok(token) => match SpotifyWebApi::new(token) {
                            Ok(api) => {
                                let api = api.with_auth_refresh(client_id_owned, token_path);
                                api.current_user_name().await.map(|name| (name, api))
                            }
                            Err(e) => Err(e),
                        },
                        Err(e) => Err(e),
                    };
                    let _ = oauth_tx_c.send(res);
                });
            }

            UiCommand::PlayTracks {
                tracks,
                start_index,
                context_uri,
                shuffle,
            } => {
                queue_reordered = false;
                user_queued.clear();
                staged_autoplay.clear();
                autoplay_gen = autoplay_gen.wrapping_add(1);
                queue_hydrate_gen = queue_hydrate_gen.wrapping_add(1);
                queue_hydrating = false;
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
                resume.record_play_tracks(&tracks, start_index, context_uri.clone(), shuffle);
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
                                false,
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
                queue_reordered = false;
                user_queued.clear();
                staged_autoplay.clear();
                autoplay_gen = autoplay_gen.wrapping_add(1);
                queue_hydrate_gen = queue_hydrate_gen.wrapping_add(1);
                queue_hydrating = false;
                hydrate_track_changed = false;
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
                        rec_rotation_salt,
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
                    let mut play_ok = false;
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
                                false,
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
                                        play_ok = true;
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
                        play_ok = true;
                    }

                    if play_ok {
                        if let Some(ref active_p) = player {
                            if let Some(pl_id) = uri.strip_prefix("spotify:playlist:") {
                                let cache_key = format!("playlist:{pl_id}");
                                let cached_pl_tracks = cache
                                    .lock()
                                    .ok()
                                    .and_then(|g| g.as_ref().and_then(|c| c.load_tracks(&cache_key).ok()))
                                    .unwrap_or_default();
                                if !cached_pl_tracks.is_empty() {
                                    spawn_bpm_enrichment(
                                        cached_pl_tracks.iter().take(40).cloned().collect(),
                                        cache.clone(),
                                        cover_http.clone(),
                                        in_flight_bpm.clone(),
                                        event_tx.clone(),
                                        false,
                                    );
                                    let snap = active_p
                                        .replace_queue_state(cached_pl_tracks, false)
                                        .await;
                                    let _ = event_tx.send(CoreEvent::PlaybackUpdated(snap)).await;
                                } else {
                                    // Uncached playlist (e.g. fresh Track/Artist Radio): resolve full
                                    // tracklist in background via librespot so Queue shows all ~50 tracks.
                                    queue_hydrating = true;
                                    let my_gen = queue_hydrate_gen;
                                    let sess = active_p.session();
                                    let pl_id_owned = pl_id.to_string();
                                    let pl_uri_owned = uri.clone();
                                    let cache_c = cache.clone();
                                    let http_c = cover_http.clone();
                                    let bpm_inflight_c = in_flight_bpm.clone();
                                    let tx_ev = event_tx.clone();
                                    let hydrate_tx = queue_hydrate_tx.clone();
                                    tokio::spawn(async move {
                                        let tracks = fetch_radio_playlist_tracks_via_librespot(
                                            &sess,
                                            &pl_id_owned,
                                            50,
                                        )
                                        .await;
                                        if !tracks.is_empty() {
                                            if let Ok(mut guard) = cache_c.lock() {
                                                if let Some(ref mut c) = *guard {
                                                    let _ = c.save_tracks(&cache_key, &tracks);
                                                    if pl_id_owned.starts_with("37i9d") {
                                                        let _ = c.save_rec_candidates(
                                                            &pl_uri_owned,
                                                            "spotify_radio_playlist",
                                                            &tracks,
                                                            unix_now(),
                                                        );
                                                    }
                                                }
                                            }
                                            spawn_bpm_enrichment(
                                                tracks.iter().take(40).cloned().collect(),
                                                cache_c,
                                                http_c,
                                                bpm_inflight_c,
                                                tx_ev,
                                                false,
                                            );
                                        }
                                        let _ = hydrate_tx.send((my_gen, tracks));
                                    });
                                }
                            } else if let Some(al_id) = uri.strip_prefix("spotify:album:") {
                                queue_hydrating = true;
                                let my_gen = queue_hydrate_gen;
                                let sess = active_p.session();
                                let al_id_owned = al_id.to_string();
                                let cache_c = cache.clone();
                                let http_c = cover_http.clone();
                                let bpm_inflight_c = in_flight_bpm.clone();
                                let tx_ev = event_tx.clone();
                                let hydrate_tx = queue_hydrate_tx.clone();
                                tokio::spawn(async move {
                                    let tracks = fetch_album_tracks_via_librespot(
                                        &sess,
                                        &al_id_owned,
                                        "",
                                        None,
                                    )
                                    .await
                                    .unwrap_or_default();
                                    if !tracks.is_empty() {
                                        spawn_bpm_enrichment(
                                            tracks.iter().take(40).cloned().collect(),
                                            cache_c,
                                            http_c,
                                            bpm_inflight_c,
                                            tx_ev,
                                            false,
                                        );
                                    }
                                    let _ = hydrate_tx.send((my_gen, tracks));
                                });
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

            UiCommand::TogglePlayPause | UiCommand::Play => {
                let is_explicit_play = matches!(cmd, UiCommand::Play);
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
                    } else if let Err(e) = if is_explicit_play {
                        p.play()
                    } else {
                        p.toggle_play_pause()
                    } {
                        if is_recoverable_player_error(&e) {
                            warn!(
                                "{} hit dead channel ({e}); reconnecting and resuming",
                                if is_explicit_play {
                                    "Play"
                                } else {
                                    "TogglePlayPause"
                                }
                            );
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
                                true,
                            )
                            .await
                            .is_ok()
                            {
                                if let Some(ref p2) = player {
                                    let retry = if resume.has_playable_state() {
                                        resume.resume_on(p2, true).await.map(|_| ())
                                    } else if is_explicit_play {
                                        p2.play()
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

            UiCommand::Pause => {
                if let Some(ref p) = player {
                    if let Err(e) = p.pause() {
                        if !is_recoverable_player_error(&e) {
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
                    if queue_reordered {
                        queue_reordered = false;
                        let snap = p.snapshot().await;
                        let base = snap.queue_index.unwrap_or(0);
                        let upcoming: Vec<Track> =
                            snap.queue.iter().skip(base + 1).cloned().collect();
                        if !upcoming.is_empty() {
                            user_queued
                                .retain(|u| !upcoming.iter().any(|t| t.uri == u.uri));
                            resume.record_play_tracks(&upcoming, 0, None, false);
                            match p.play_tracks(upcoming, 0, None, false).await {
                                Ok(()) => pending_user_skip = true,
                                Err(e) => {
                                    let _ = event_tx
                                        .send(CoreEvent::ErrorMessage(e.to_string()))
                                        .await;
                                }
                            }
                            continue;
                        }
                    }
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
                                match p.play_tracks(batch, 0, None, false).await {
                                    Ok(()) => pending_user_skip = true,
                                    Err(e) => {
                                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                                    }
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
                            if p.play_tracks(batch, 0, None, false).await.is_ok() {
                                pending_user_skip = true;
                            }
                            continue;
                        }
                    }
                    if resume.needs_reload_on_play && !resume.tracks.is_empty() {
                        resume.start_index = (resume.start_index + 1) % resume.tracks.len();
                        resume.position_ms = 0;
                        match resume.resume_on(p, true).await {
                            Ok(_) => pending_user_skip = true,
                            Err(e) => {
                                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    } else {
                        match p.next() {
                            Ok(()) => pending_user_skip = true,
                            Err(e) => {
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
                                        true,
                                    )
                                    .await
                                    .is_ok()
                                    {
                                        if let Some(ref p2) = player {
                                            if !resume.tracks.is_empty() {
                                                resume.start_index =
                                                    (resume.start_index + 1) % resume.tracks.len();
                                                resume.position_ms = 0;
                                                if resume.resume_on(p2, true).await.is_ok() {
                                                    pending_user_skip = true;
                                                }
                                            } else if p2.next().is_ok() {
                                                pending_user_skip = true;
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
                                true,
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
                resume.position_ms = ms;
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
                                false,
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
                resume.volume = vol.clamp(0.0, 1.0);
                if let Some(ref p) = player {
                    if let Err(e) = p.set_volume(vol).await {
                        if is_recoverable_player_error(&e) {
                            resume.sync_from_player(p).await;
                            resume.volume = vol.clamp(0.0, 1.0);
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
                                false,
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
                resume.shuffle = shuffle;
                if let Some(ref p) = player {
                    if let Err(e) = p.set_shuffle(shuffle).await {
                        if is_recoverable_player_error(&e) {
                            resume.sync_from_player(p).await;
                            resume.shuffle = shuffle;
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
                                false,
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
                resume.repeat_mode = mode;
                if let Some(ref p) = player {
                    if let Err(e) = p.set_repeat(mode).await {
                        if is_recoverable_player_error(&e) {
                            resume.sync_from_player(p).await;
                            resume.repeat_mode = mode;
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
                                false,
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
                        autoplay_in_flight_gen = Some(autoplay_gen);
                        let queue_tracks = if let Some(ref p) = player {
                            p.snapshot().await.queue
                        } else {
                            Vec::new()
                        };
                        let exclude: HashSet<String> = queue_tracks
                            .iter()
                            .map(|t| t.uri.clone())
                            .chain(session_played_uris.iter().cloned())
                            .collect();
                        let recent_uris = collect_autoplay_recent_uris(
                            &session_played_uris,
                            &queue_tracks,
                            &cache,
                        );
                        spawn_autoplay_fetch(
                            seed,
                            exclude,
                            recent_uris,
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

            UiCommand::RemoveFeedback { target_uri } => {
                let removed = if let Ok(mut guard) = cache.lock() {
                    if let Some(ref mut c) = *guard {
                        let entry = c.remove_feedback(&target_uri).ok().flatten();
                        let evt = c
                            .load_feedback()
                            .ok()
                            .map(|f| feedback_event_from_entries(&f));
                        (entry, evt)
                    } else {
                        (None, None)
                    }
                } else {
                    (None, None)
                };
                if let Some(evt) = removed.1 {
                    let _ = event_tx.send(evt).await;
                }
                if let Some(entry) = removed.0 {
                    let _ = event_tx
                        .send(CoreEvent::StatusMessage(format!(
                            "↩ Restored «{}» to recommendations",
                            entry.label
                        )))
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
                    rec_rotation_salt,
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
                        queue_reordered = false;
                        user_queued.clear();
                        staged_autoplay.clear();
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
                let summary_opt = cache
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().map(|c| load_rec_data_from_cache(c).summarize(now_s)));
                if let Some(summary) = summary_opt {
                    let _ = event_tx.send(CoreEvent::TasteSummaryLoaded(summary)).await;
                }
            }

            UiCommand::QueueSimilar { seed, count } => {
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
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
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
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
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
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
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    let cache_c = cache.clone();
                    let auth_gen_c = auth_gen.clone();
                    let my_auth_gen = auth_gen.load(Ordering::Relaxed);
                    tokio::spawn(async move {
                        match api_clone.recently_played(50).await {
                            Ok(api_tracks) => {
                                if auth_gen_c.load(Ordering::Relaxed) != my_auth_gen {
                                    return;
                                }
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
                                if auth_gen_c.load(Ordering::Relaxed) != my_auth_gen {
                                    return;
                                }
                                let _ = tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    });
                }
            }

            UiCommand::LoadTopTracks => {
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    let cache_c = cache.clone();
                    let auth_gen_c = auth_gen.clone();
                    let my_auth_gen = auth_gen.load(Ordering::Relaxed);
                    tokio::spawn(async move {
                        match api_clone.top_tracks(50).await {
                            Ok(tracks) => {
                                if auth_gen_c.load(Ordering::Relaxed) != my_auth_gen {
                                    return;
                                }
                                if let Ok(mut guard) = cache_c.lock() {
                                    if let Some(ref mut c) = *guard {
                                        let _ = c.save_tracks("top", &tracks);
                                    }
                                }
                                let _ = tx.send(CoreEvent::TopTracksLoaded(tracks)).await;
                            }
                            Err(e) => {
                                if auth_gen_c.load(Ordering::Relaxed) != my_auth_gen {
                                    return;
                                }
                                let _ = tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    });
                }
            }

            UiCommand::LoadPlaylists => {
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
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
                        rec_rotation_salt,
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
                let cached_tracks = cache.lock().ok().and_then(|guard| {
                    let c = guard.as_ref()?;
                    c.load_tracks(&cache_key).ok().filter(|t| !t.is_empty())
                });
                if let Some(cached_tracks) = cached_tracks {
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

                let session_opt = player.as_ref().map(|p| p.session());
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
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
                    rec_rotation_salt = rec_rotation_salt.wrapping_add(1);
                    if let Ok(mut guard) = cache.lock() {
                        if let Some(ref mut c) = *guard {
                            let _ = c.clear_rec_playlist_snapshots(None);
                        }
                    }
                } else {
                    let cached_home = cache.lock().ok().and_then(|guard| {
                        let c = guard.as_ref()?;
                        let (cached_mixes, Some(updated_at)) = c.load_home_mixes().ok()? else {
                            return None;
                        };
                        if cached_mixes.is_empty() {
                            return None;
                        }
                        let rec_data = load_rec_data_from_cache(c);
                        let mut mixes = rec_data.build_virtual_mixes(
                            unix_now(),
                            None,
                            viz_tap.current_passive_snapshot(),
                        );
                        mixes.extend(cached_mixes);
                        Some((mixes, updated_at))
                    });
                    if let Some((mixes, updated_at)) = cached_home {
                        let _ = event_tx
                            .send(CoreEvent::HomeMixesLoaded { mixes, updated_at })
                            .await;
                        continue;
                    }
                }
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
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
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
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
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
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

            UiCommand::SearchMore { query, offset } => {
                let trimmed = query.trim().to_string();
                if trimmed.is_empty() {
                    continue;
                }
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    let covers_dir = config.covers_cache_dir();
                    let http_c = cover_http.clone();
                    let sem_c = cover_sem.clone();
                    let inflight_c = in_flight_covers.clone();
                    tokio::spawn(async move {
                        match api_clone.search_tracks_page(&trimmed, offset).await {
                            Ok((tracks, has_more)) => {
                                let urls: Vec<String> = tracks
                                    .iter()
                                    .take(20)
                                    .filter_map(|t| t.cover_url.clone())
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
                                    .send(CoreEvent::SearchResultsAppended {
                                        query: trimmed,
                                        tracks,
                                        has_more,
                                    })
                                    .await;
                            }
                            Err(e) => {
                                let _ = tx
                                    .send(CoreEvent::ErrorMessage(format!(
                                        "Failed to load more results: {e}"
                                    )))
                                    .await;
                                let _ = tx
                                    .send(CoreEvent::SearchResultsAppended {
                                        query: trimmed,
                                        tracks: Vec::new(),
                                        has_more: false,
                                    })
                                    .await;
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
                            artists: Vec::new(),
                        })
                        .await;
                    continue;
                }
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    let covers_dir = config.covers_cache_dir();
                    let http_c = cover_http.clone();
                    let sem_c = cover_sem.clone();
                    let inflight_c = in_flight_covers.clone();
                    let cache_c = cache.clone();
                    let bpm_inflight_c = in_flight_bpm.clone();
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
                                        http_c.clone(),
                                        sem_c,
                                        inflight_c,
                                        tx.clone(),
                                    );
                                }
                                if !output.tracks.is_empty() {
                                    spawn_bpm_enrichment(
                                        output.tracks.iter().take(40).cloned().collect(),
                                        cache_c,
                                        http_c,
                                        bpm_inflight_c,
                                        tx.clone(),
                                        false,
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
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                let api_opt = web_api.clone();
                let tx = event_tx.clone();
                let covers_dir = config.covers_cache_dir();
                let http_c = cover_http.clone();
                let sem_c = cover_sem.clone();
                let inflight_c = in_flight_covers.clone();
                let cache_c = cache.clone();
                let bpm_inflight_c = in_flight_bpm.clone();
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
                            http_c.clone(),
                            sem_c,
                            inflight_c,
                            tx.clone(),
                        );
                    }
                    if !profile.top_tracks.is_empty() {
                        spawn_bpm_enrichment(
                            profile.top_tracks.clone(),
                            cache_c,
                            http_c,
                            bpm_inflight_c,
                            tx.clone(),
                            false,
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
                        queue_reordered = true;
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

            UiCommand::MoveQueueItem {
                from_offset,
                to_offset,
            } => {
                if let Some(ref p) = player {
                    let (moved, updated) = p.move_queue_item_state(from_offset, to_offset).await;
                    if moved {
                        queue_reordered = true;
                        let _ = event_tx.send(CoreEvent::PlaybackUpdated(updated)).await;
                    }
                }
            }

            UiCommand::PlayNext(track) => {
                if let Some(ref p) = player {
                    let updated = p.play_next_in_queue_state(track.clone()).await;
                    queue_reordered = true;
                    let _ = event_tx.send(CoreEvent::PlaybackUpdated(updated)).await;
                    let _ = event_tx
                        .send(CoreEvent::StatusMessage(format!(
                            "Playing '{}' next",
                            track.name
                        )))
                        .await;
                }
            }

            UiCommand::CreatePlaylist {
                name,
                is_public,
                initial_track,
            } => {
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match api_clone.create_playlist(&name, is_public).await {
                            Ok(mut pl) => {
                                if let Some(ref track) = initial_track {
                                    if api_clone
                                        .add_track_to_playlist(&pl.id, &track.uri)
                                        .await
                                        .is_ok()
                                    {
                                        pl.track_count = pl.track_count.saturating_add(1);
                                        let _ = tx
                                            .send(CoreEvent::StatusMessage(format!(
                                                "Created '{}' and added '{}'",
                                                pl.name, track.name
                                            )))
                                            .await;
                                    } else {
                                        let _ = tx
                                            .send(CoreEvent::StatusMessage(format!(
                                                "Created playlist '{}'",
                                                pl.name
                                            )))
                                            .await;
                                    }
                                } else {
                                    let _ = tx
                                        .send(CoreEvent::StatusMessage(format!(
                                            "Created playlist '{}'",
                                            pl.name
                                        )))
                                        .await;
                                }
                                let _ = tx.send(CoreEvent::PlaylistCreated(pl)).await;
                            }
                            Err(e) => {
                                let _ = tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    });
                } else {
                    let _ = event_tx
                        .send(CoreEvent::ErrorMessage(
                            "Connect Spotify Web API (:auth) to create playlists.".to_string(),
                        ))
                        .await;
                }
            }

            UiCommand::AddTrackToPlaylist {
                playlist_id,
                playlist_name,
                track,
            } => {
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match api_clone
                            .add_track_to_playlist(&playlist_id, &track.uri)
                            .await
                        {
                            Ok(()) => {
                                let _ = tx
                                    .send(CoreEvent::StatusMessage(format!(
                                        "Added '{}' to '{}'",
                                        track.name, playlist_name
                                    )))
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
                            "Connect Spotify Web API (:auth) to edit playlists.".to_string(),
                        ))
                        .await;
                }
            }

            UiCommand::RemoveTrackFromPlaylist {
                playlist_id,
                track_uri,
                track_name,
            } => {
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match api_clone
                            .remove_track_from_playlist(&playlist_id, &track_uri)
                            .await
                        {
                            Ok(()) => {
                                let _ = tx
                                    .send(CoreEvent::PlaylistTrackRemoved {
                                        playlist_id,
                                        track_uri,
                                    })
                                    .await;
                                let _ = tx
                                    .send(CoreEvent::StatusMessage(format!(
                                        "Removed '{}' from playlist",
                                        track_name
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

            UiCommand::DeletePlaylist {
                playlist_id,
                playlist_name,
            } => {
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                if let Some(ref api) = web_api {
                    let api_clone = api.clone();
                    let tx = event_tx.clone();
                    tokio::spawn(async move {
                        match api_clone.unfollow_playlist(&playlist_id).await {
                            Ok(()) => {
                                let _ = tx
                                    .send(CoreEvent::PlaylistDeleted { playlist_id })
                                    .await;
                                let _ = tx
                                    .send(CoreEvent::StatusMessage(format!(
                                        "Deleted playlist '{playlist_name}'"
                                    )))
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
                            "Connect Spotify Web API (:auth) to delete playlists.".to_string(),
                        ))
                        .await;
                }
            }

            UiCommand::ClearQueue => {
                queue_reordered = false;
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
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                let api_opt = web_api.clone();
                let tx = event_tx.clone();
                let covers_dir = config.covers_cache_dir();
                let http_c = cover_http.clone();
                let sem_c = cover_sem.clone();
                let inflight_c = in_flight_covers.clone();
                let cache_c = cache.clone();
                let bpm_inflight_c = in_flight_bpm.clone();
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
                        spawn_cover_prefetch(
                            urls,
                            covers_dir,
                            http_c.clone(),
                            sem_c,
                            inflight_c,
                            tx.clone(),
                        );
                    }
                    if !tracks.is_empty() {
                        spawn_bpm_enrichment(
                            tracks.iter().take(40).cloned().collect(),
                            cache_c,
                            http_c,
                            bpm_inflight_c,
                            tx.clone(),
                            false,
                        );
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
                ensure_fresh_token(&config, &mut web_api, &event_tx).await;
                let api_opt = web_api.clone();
                let sess_opt = player
                    .as_ref()
                    .filter(|p| p.is_alive())
                    .map(|p| p.session());
                let tx = event_tx.clone();
                let covers_dir = config.covers_cache_dir();
                let http_c = cover_http.clone();
                let sem_c = cover_sem.clone();
                let inflight_c = in_flight_covers.clone();
                let cache_c = cache.clone();
                let bpm_inflight_c = in_flight_bpm.clone();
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
                        spawn_cover_prefetch(
                            urls,
                            covers_dir,
                            http_c.clone(),
                            sem_c,
                            inflight_c,
                            tx.clone(),
                        );
                    }
                    if !profile.top_tracks.is_empty() {
                        spawn_bpm_enrichment(
                            profile.top_tracks.clone(),
                            cache_c,
                            http_c,
                            bpm_inflight_c,
                            tx.clone(),
                            false,
                        );
                    }
                    let _ = tx.send(CoreEvent::ArtistProfileLoaded(profile)).await;
                });
            }

            UiCommand::Logout => {
                user_stopped = true;
                pending_reconnect_at = None;
                liked_gen.fetch_add(1, Ordering::Relaxed);
                playlist_gen.fetch_add(1, Ordering::Relaxed);
                playlists_gen.fetch_add(1, Ordering::Relaxed);
                home_gen.fetch_add(1, Ordering::Relaxed);
                auth_gen.fetch_add(1, Ordering::Relaxed);
                autoplay_gen = autoplay_gen.wrapping_add(1);
                autoplay_in_flight = false;
                autoplay_in_flight_gen = None;
                queue_hydrate_gen = queue_hydrate_gen.wrapping_add(1);
                queue_hydrating = false;
                viz_tap.reset_passive_profile();
                viz_tap.reset();
                queue_reordered = false;
                active_track_started = None;
                last_completed_seeds.clear();
                session_played_uris.clear();
                rec_rotation_salt = 0;
                resume = PlaybackResumeState::default();
                user_queued.clear();
                staged_autoplay.clear();
                if let Some(p) = player.take() {
                    p.shutdown();
                }
                web_api = None;
                crate::secrets::clear_all(&config);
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
                if trimmed.is_empty() || trimmed.len() < 16 || trimmed.contains(['\n', '\r']) {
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
                match crate::config::atomic_write(&env_path, content.as_bytes()) {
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

            UiCommand::LoadLyrics {
                track,
                force_refresh,
            } => {
                let cache_clone = cache.clone();
                let event_tx_clone = event_tx.clone();
                tokio::spawn(async move {
                    if !force_refresh {
                        let cached = {
                            cache_clone
                                .lock()
                                .ok()
                                .and_then(|guard| {
                                    guard
                                        .as_ref()
                                        .and_then(|c| c.load_lyrics(&track.uri).ok().flatten())
                                })
                        };
                        if let Some(entry) = cached {
                            let age = crate::lyrics::now_unix_secs() - entry.fetched_at;
                            let stale_miss =
                                matches!(entry.kind, crate::models::LyricsKind::NotFound)
                                    && age > 86_400;
                            if !stale_miss {
                                let _ = event_tx_clone.send(CoreEvent::LyricsLoaded(entry)).await;
                                return;
                            }
                        }
                    }

                    match crate::lyrics::fetch_lyrics(&track).await {
                        Ok(fetched) => {
                            if let Ok(guard) = cache_clone.lock() {
                                if let Some(c) = guard.as_ref() {
                                    let _ = c.save_lyrics(&fetched);
                                }
                            }
                            let _ = event_tx_clone.send(CoreEvent::LyricsLoaded(fetched)).await;
                        }
                        Err(e) => {
                            warn!("LRCLIB fetch failed for {}: {e}", track.name);
                            let _ = event_tx_clone
                                .send(CoreEvent::LyricsLoaded(crate::models::TrackLyrics {
                                    track_uri: track.uri.clone(),
                                    track_name: track.name.clone(),
                                    artist_name: crate::lyrics::primary_artist(&track.artists),
                                    kind: crate::models::LyricsKind::NotFound,
                                    from_cache: false,
                                    fetched_at: crate::lyrics::now_unix_secs(),
                                }))
                                .await;
                        }
                    }
                });
            }

            UiCommand::SetWaveformRecording(enabled) => {
                viz_tap.set_waveform_recording(enabled);
                if !enabled {
                    if let Some((wf_uri, wf_dur, wf_bins)) = viz_tap.take_dirty_waveform() {
                        if let Ok(mut guard) = cache.lock() {
                            if let Some(ref mut c) = *guard {
                                let _ = c.upsert_track_waveform(&wf_uri, wf_dur, &wf_bins, unix_now());
                            }
                        }
                    }
                }
            }

            UiCommand::LoadWaveform {
                track_uri,
                duration_ms,
            } => {
                let cached_wf = cache
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().and_then(|c| c.get_track_waveform(&track_uri).ok().flatten()));
                let bins = match viz_tap.peek_waveform() {
                    Some((live_uri, live_bins)) if live_uri == track_uri => live_bins,
                    Some(_) => cached_wf.unwrap_or([0; 240]),
                    None => {
                        if let Some((wf_uri, wf_dur, wf_bins)) = viz_tap.take_dirty_waveform() {
                            if let Ok(mut guard) = cache.lock() {
                                if let Some(ref mut c) = *guard {
                                    let _ = c.upsert_track_waveform(&wf_uri, wf_dur, &wf_bins, unix_now());
                                }
                            }
                        }
                        viz_tap.reset_waveform(&track_uri, duration_ms, cached_wf);
                        cached_wf.unwrap_or([0; 240])
                    }
                };
                let _ = event_tx
                    .send(CoreEvent::WaveformUpdated { track_uri, bins })
                    .await;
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
                if let Some((wf_uri, wf_dur, wf_bins)) = viz_tap.take_dirty_waveform() {
                    if let Ok(mut guard) = cache.lock() {
                        if let Some(ref mut c) = *guard {
                            let _ = c.upsert_track_waveform(&wf_uri, wf_dur, &wf_bins, unix_now());
                        }
                    }
                }
                if let Some((prev_track, timer)) = active_track_started.take() {
                    finalize_played_track(
                        prev_track,
                        timer,
                        false,
                        false,
                        &resume.context_uri,
                        &mut last_completed_seeds,
                        &viz_tap,
                        &cache,
                        &event_tx,
                        unix_now(),
                    )
                    .await;
                }
                liked_gen.fetch_add(1, Ordering::Relaxed);
                playlist_gen.fetch_add(1, Ordering::Relaxed);
                playlists_gen.fetch_add(1, Ordering::Relaxed);
                home_gen.fetch_add(1, Ordering::Relaxed);
                auth_gen.fetch_add(1, Ordering::Relaxed);
                if let Some(p) = player.take() {
                    p.shutdown();
                }
                break;
            }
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
