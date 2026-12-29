use super::history::{
    finalize_played_track, spawn_autoplay_fetch, ActiveTrackTimer,
};
use super::library::{
    spawn_liked_pagination,
    spawn_playlists_refresh,
};
use super::mixes::{
    spawn_bpm_enrichment, spawn_home_mixes_refresh, unix_now,
};
use super::playback::reconnect_player;
use super::{collect_autoplay_recent_uris, persist_playback_session, CoreState};
use crate::audio_output::list_output_devices;
use crate::cache::MetadataCache;
use crate::models::{
    ConnectionState, CoreEvent, RepeatMode, Track, TrackAudioProfile,
};
use crate::spotify::api::SpotifyWebApi;
use crate::spotify::player::PlayerInternalEvent;
use std::collections::HashSet;
use std::time::Duration;
use tracing::{info, warn};

impl CoreState {
    pub(super) async fn handle_vibe_tick(&mut self) {
        let CoreState {
            event_tx,
            viz_tap,
            cache,
            player,
            resume,
            active_track_started,
            audio_output,
            last_reported_active_audio,
            ..
        } = self;
                if !resume.needs_reload_on_play {
                    if let Some(ref p) = player {
                        resume.sync_from_player(p).await;
                        persist_playback_session(cache, resume);
                    }
                }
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
                if cur_active != *last_reported_active_audio {
                    *last_reported_active_audio = cur_active.clone();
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
                return;

    }

    pub(super) async fn handle_oauth_result(
        &mut self,
        maybe_oauth: Option<anyhow::Result<(String, SpotifyWebApi)>>,
    ) {
        let CoreState {
            config,
            event_tx,
            cache,
            cover_http,
            cover_sem,
            in_flight_covers,
            in_flight_bpm,
            player,
            web_api,
            oauth_in_flight,
            liked_gen,
            playlists_gen,
            home_gen,
            ..
        } = self;
                (*oauth_in_flight) = false;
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
                            *web_api = Some(api);
                        }
                        Err(e) => {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    }
                }
                return;

    }

    pub(super) async fn handle_queue_hydrate_result(&mut self, maybe_hydrated: Option<(u64, Vec<Track>)>) {
        let CoreState {
            event_tx,
            player,
            queue_hydrate_gen,
            queue_hydrating,
            hydrate_track_changed,
            ..
        } = self;
                if let Some((gen_id, tracks)) = maybe_hydrated {
                    if gen_id == (*queue_hydrate_gen) {
                        (*queue_hydrating) = false;
                        if !tracks.is_empty() {
                            if let Some(ref p) = player {
                                let snap = p
                                    .replace_queue_state(tracks, *hydrate_track_changed)
                                    .await;
                                let _ = event_tx.send(CoreEvent::PlaybackUpdated(snap)).await;
                            }
                        }
                    }
                }
                return;

    }

    pub(super) async fn handle_autoplay_result(&mut self, maybe_auto: Option<(String, Vec<Track>)>) {
        let CoreState {
            event_tx,
            player,
            autoplay_enabled,
            autoplay_in_flight,
            autoplay_gen,
            autoplay_in_flight_gen,
            staged_autoplay,
            ..
        } = self;
                (*autoplay_in_flight) = false;
                let matches_gen = (*autoplay_in_flight_gen).take() == Some(*autoplay_gen);
                if matches_gen {
                    if let Some((seed_name, tracks)) = maybe_auto {
                        if !tracks.is_empty() && (*autoplay_enabled) {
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
                return;

    }

    pub(super) async fn handle_player_event(&mut self, maybe_internal: Option<PlayerInternalEvent>) {
        let CoreState {
            event_tx,
            viz_tap,
            cache,
            cover_http,
            in_flight_bpm,
            player,
            web_api,
            resume,
            user_stopped,
            pending_reconnect_at,
            reconnect_attempts,
            autoplay_enabled,
            autoplay_in_flight,
            autoplay_gen,
            autoplay_in_flight_gen,
            queue_hydrating,
            hydrate_track_changed,
            session_played_uris,
            autoplay_tx,
            staged_autoplay,
            user_queued,
            queue_reordered,
            active_track_started,
            pending_user_skip,
            last_completed_seeds,
            ..
        } = self;
                if let Some(ev) = maybe_internal {
                    match ev {
                        PlayerInternalEvent::Disconnected(dead_id) => {
                            if !(*user_stopped) && player.as_ref().map(|p| p.conn_id()) == Some(dead_id) {
                                if let Some(old) = player.take() {
                                    resume.sync_from_player(&old).await;
                                    old.shutdown();
                                }
                                if resume.has_playable_state() {
                                    resume.needs_reload_on_play = true;
                                }
                                warn!("librespot Spirc session #{dead_id} disconnected (idle/network); scheduling auto-reconnect");
                                (*reconnect_attempts) = 0;
                                (*pending_reconnect_at) = Some(tokio::time::Instant::now() + Duration::from_secs(1));
                            }
                        }
                        PlayerInternalEvent::PlaybackStateChanged(ev_conn_id, is_playing) => {
                            if player.as_ref().map(|p| p.conn_id()) != Some(ev_conn_id) {
                                return;
                            }
                            if let Some((_, ref mut timer)) = active_track_started {
                                timer.set_playing(is_playing);
                            }
                        }
                        PlayerInternalEvent::TrackChanged(ev_conn_id, new_track) => {
                            if player.as_ref().map(|p| p.conn_id()) != Some(ev_conn_id) {
                                return;
                            }
                            if *queue_hydrating {
                                (*hydrate_track_changed) = true;
                            }
                            let now_s = unix_now();
                            // 1. Finalize previous track history + passive audio profile + live Recent sync
                            if let Some((prev_track, timer)) = active_track_started.take() {
                                if prev_track.uri != new_track.uri {
                                    finalize_played_track(
                                        prev_track,
                                        timer,
                                        *pending_user_skip,
                                        false,
                                        &resume.context_uri,
                                        last_completed_seeds,
                                        viz_tap,
                                        cache,
                                        event_tx,
                                        now_s,
                                    )
                                    .await;
                                } else {
                                    // Same track re-emitted (e.g. metadata refresh): keep original start timer
                                    *active_track_started = Some((prev_track, timer));
                                }
                            } else {
                                viz_tap.reset_passive_profile();
                            }
                            (*pending_user_skip) = false;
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
                                *active_track_started = Some((new_track.clone(), ActiveTrackTimer::new(now_s)));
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
                            if (*autoplay_enabled)
                                && !(*autoplay_in_flight)
                                && !(*queue_hydrating)
                                && resume.repeat_mode == RepeatMode::Off
                            {
                                if let Some(ref p) = player {
                                    let snap = p.snapshot().await;
                                    let remaining = snap
                                        .queue_index
                                        .map(|ix| snap.queue.len().saturating_sub(ix + 1))
                                        .unwrap_or(0);
                                    if remaining <= 2 && staged_autoplay.len() < 4 {
                                        (*autoplay_in_flight) = true;
                                        (*autoplay_in_flight_gen) = Some(*autoplay_gen);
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
                                            session_played_uris,
                                            &snap.queue,
                                            cache,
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
                                return;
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
                                    last_completed_seeds,
                                    viz_tap,
                                    cache,
                                    event_tx,
                                    unix_now(),
                                )
                                .await;
                            }
                            // Transition seamlessly into reordered queue, manually queued tracks, or Smart Autoplay
                            let mut handled_end_transition = false;
                            if (*queue_reordered) && resume.repeat_mode == RepeatMode::Off {
                                (*queue_reordered) = false;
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
                                        let batch = std::mem::take(user_queued);
                                        resume.record_play_tracks(&batch, 0, None, false);
                                        if let Err(e) = p.play_tracks(batch, 0, None, false).await {
                                            warn!("User queue transition failed: {e}");
                                        }
                                    }
                                }
                            } else if !handled_end_transition
                                && (*autoplay_enabled)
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
                                        let batch = std::mem::take(staged_autoplay);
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
                return;

    }

    pub(super) async fn handle_pending_reconnect(&mut self) {
        let CoreState {
            config,
            event_tx,
            viz_tap,
            player,
            resume,
            conn_seq,
            user_stopped,
            disconnected_tx,
            pending_reconnect_at,
            reconnect_attempts,
            audio_output,
            ..
        } = self;
                (*pending_reconnect_at) = None;
                if (*user_stopped) || player.as_ref().map(|p| p.is_alive()).unwrap_or(false) {
                    return;
                }
                (*conn_seq) += 1;
                match reconnect_player(
                    config,
                    event_tx,
                    viz_tap,
                    audio_output,
                    player,
                    resume,
                    *conn_seq,
                    disconnected_tx,
                    true,
                )
                .await
                {
                    Ok(()) => {
                        info!("Auto-reconnected librespot session #{conn_seq}");
                        (*reconnect_attempts) = 0;
                        if resume.was_playing {
                            if let Some(ref p) = player {
                                let _ = resume.resume_on(p, true).await;
                            }
                        }
                    }
                    Err(e) => {
                        (*reconnect_attempts) = (*reconnect_attempts).saturating_add(1);
                        warn!("Auto-reconnect attempt #{reconnect_attempts} failed: {e}");
                        if (*reconnect_attempts) < 5 {
                            let delay_secs = (2_u64 << (*reconnect_attempts).min(3)).min(15);
                            (*pending_reconnect_at) =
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
                return;

    }
}
