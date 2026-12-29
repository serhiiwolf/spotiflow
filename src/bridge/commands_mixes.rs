use super::history::{
    feedback_event_from_entries,
    load_rec_data_from_cache, spawn_autoplay_fetch,
};
use super::library::spawn_cover_prefetch;
use super::mixes::{
    get_or_generate_virtual_playlist, monogram_for_track, unix_now,
};
use super::playback::{ensure_fresh_token, ensure_player_ready};
use super::{collect_autoplay_recent_uris, CoreState};
use crate::models::{
    CoreEvent, FeedbackEntry, FeedbackKind, HomeMixSource,
    MoodPreset, UiCommand,
};
use crate::recommendations::primary_artist_key as rec_artist_key;
use crate::spotify::player::{
    resolve_artist_radio_via_librespot, resolve_radio_mix_via_librespot,
};
use std::collections::HashSet;

impl CoreState {
    pub(super) async fn handle_mixes_cmd(&mut self, cmd: UiCommand) -> bool {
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
            autoplay_enabled,
            autoplay_in_flight,
            autoplay_gen,
            autoplay_in_flight_gen,
            rec_rotation_salt,
            session_played_uris,
            autoplay_tx,
            staged_autoplay,
            user_queued,
            queue_reordered,
            pending_user_skip,
            last_completed_seeds,
            audio_output,
            ..
        } = self;
        match cmd {
            UiCommand::SetAutoplay(enabled) => {
                (*autoplay_enabled) = enabled;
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
                if !(*autoplay_in_flight) {
                    let seed_opt = if let Some(ref p) = player {
                        p.snapshot().await.current_track
                    } else {
                        None
                    }
                    .or_else(|| last_completed_seeds.last().cloned());

                    if let Some(seed) = seed_opt {
                        (*autoplay_in_flight) = true;
                        (*autoplay_in_flight_gen) = Some(*autoplay_gen);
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
                            session_played_uris,
                            &queue_tracks,
                            cache,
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
                        (*pending_user_skip) = true;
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
                    cache,
                    &mood.playlist_id(),
                    now_s,
                    cur_track.as_ref(),
                    cur_vibe,
                    25,
                    force_regen,
                    *rec_rotation_salt,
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
                        (*queue_reordered) = false;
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
                ensure_fresh_token(config, web_api, event_tx).await;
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


            _ => {}
        }
        true
    }
}
