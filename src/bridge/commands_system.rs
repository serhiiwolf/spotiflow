use super::history::finalize_played_track;
use super::library::spawn_cover_prefetch;
use super::mixes::unix_now;
use super::playback::{ensure_fresh_token, ensure_player_ready, PlaybackResumeState};
use super::{persist_playback_session, CoreState};
use crate::audio_output::list_output_devices;
use crate::models::{
    ConnectionState, CoreEvent, UiCommand,
};
use crate::ui::theme::save_audio_output_pref;
use std::sync::atomic::Ordering;
use tracing::warn;

impl CoreState {
    pub(super) async fn handle_system_cmd(&mut self, cmd: UiCommand) -> bool {
        let CoreState {
            config,
            event_tx,
            viz_tap,
            cache,
            cover_http,
            cover_sem,
            in_flight_covers,
            player,
            web_api,
            resume,
            conn_seq,
            user_stopped,
            disconnected_tx,
            pending_reconnect_at,
            autoplay_in_flight,
            autoplay_gen,
            autoplay_in_flight_gen,
            queue_hydrate_gen,
            queue_hydrating,
            rec_rotation_salt,
            session_played_uris,
            staged_autoplay,
            user_queued,
            queue_reordered,
            active_track_started,
            last_completed_seeds,
            audio_output,
            liked_gen,
            playlist_gen,
            playlists_gen,
            home_gen,
            auth_gen,
            ..
        } = self;
        match cmd {
            UiCommand::LoadDevices => {
                ensure_fresh_token(config, web_api, event_tx).await;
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
                ensure_fresh_token(config, web_api, event_tx).await;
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

            UiCommand::AddToQueue(tracks) => {
                if tracks.is_empty() {
                    return true;
                }
                ensure_player_ready(
                    config,
                    event_tx,
                    viz_tap,
                    audio_output,
                    player,
                    resume,
                    &mut (*conn_seq),
                    disconnected_tx,
                    &mut (*pending_reconnect_at),
                    *user_stopped,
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
                        (*queue_reordered) = true;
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
                        (*queue_reordered) = true;
                        let _ = event_tx.send(CoreEvent::PlaybackUpdated(updated)).await;
                    }
                }
            }

            UiCommand::PlayNext(track) => {
                if let Some(ref p) = player {
                    let updated = p.play_next_in_queue_state(track.clone()).await;
                    (*queue_reordered) = true;
                    let _ = event_tx.send(CoreEvent::PlaybackUpdated(updated)).await;
                    let _ = event_tx
                        .send(CoreEvent::StatusMessage(format!(
                            "Playing '{}' next",
                            track.name
                        )))
                        .await;
                }
            }

            UiCommand::ClearQueue => {
                (*queue_reordered) = false;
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

            UiCommand::Logout => {
                (*user_stopped) = true;
                (*pending_reconnect_at) = None;
                liked_gen.fetch_add(1, Ordering::Relaxed);
                playlist_gen.fetch_add(1, Ordering::Relaxed);
                playlists_gen.fetch_add(1, Ordering::Relaxed);
                home_gen.fetch_add(1, Ordering::Relaxed);
                auth_gen.fetch_add(1, Ordering::Relaxed);
                (*autoplay_gen) = (*autoplay_gen).wrapping_add(1);
                (*autoplay_in_flight) = false;
                (*autoplay_in_flight_gen) = None;
                (*queue_hydrate_gen) = (*queue_hydrate_gen).wrapping_add(1);
                (*queue_hydrating) = false;
                viz_tap.reset_passive_profile();
                viz_tap.reset();
                (*queue_reordered) = false;
                *active_track_started = None;
                last_completed_seeds.clear();
                session_played_uris.clear();
                (*rec_rotation_salt) = 0;
                *resume = PlaybackResumeState::default();
                if let Ok(mut guard) = cache.lock() {
                    if let Some(ref mut c) = *guard {
                        let _ = c.clear_playback_session();
                    }
                }
                user_queued.clear();
                staged_autoplay.clear();
                if let Some(p) = player.take() {
                    p.shutdown();
                }
                *web_api = None;
                crate::secrets::clear_all(config);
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
                    return true;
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
                        last_completed_seeds,
                        viz_tap,
                        cache,
                        event_tx,
                        unix_now(),
                    )
                    .await;
                }
                liked_gen.fetch_add(1, Ordering::Relaxed);
                playlist_gen.fetch_add(1, Ordering::Relaxed);
                playlists_gen.fetch_add(1, Ordering::Relaxed);
                home_gen.fetch_add(1, Ordering::Relaxed);
                auth_gen.fetch_add(1, Ordering::Relaxed);
                if !resume.needs_reload_on_play {
                    if let Some(ref p) = player {
                        resume.sync_from_player(p).await;
                    }
                }
                persist_playback_session(cache, resume);
                if let Some(p) = player.take() {
                    p.shutdown();
                }
                return false;
            }

            _ => {}
        }
        true
    }
}
