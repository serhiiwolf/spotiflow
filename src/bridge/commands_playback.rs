use super::mixes::{
    get_or_generate_virtual_playlist,
    spawn_bpm_enrichment, spawn_home_mixes_refresh, unix_now,
};
use super::playback::{ensure_fresh_token, ensure_player_ready, reconnect_player};
use super::{persist_playback_session, CoreState};
use crate::models::{
    ConnectionState, CoreEvent, Track, UiCommand,
};
use crate::spotify::api::SpotifyWebApi;
use crate::spotify::auth;
use crate::spotify::player::{
    fetch_album_tracks_via_librespot,
    fetch_radio_playlist_tracks_via_librespot, is_recoverable_player_error,
};
use tracing::{error, warn};

impl CoreState {
    pub(super) async fn handle_playback_cmd(&mut self, cmd: UiCommand) -> bool {
        let CoreState {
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
            autoplay_gen,
            queue_hydrate_gen,
            queue_hydrating,
            hydrate_track_changed,
            rec_rotation_salt,
            queue_hydrate_tx,
            staged_autoplay,
            user_queued,
            queue_reordered,
            pending_user_skip,
            audio_output,
            home_gen,
            ..
        } = self;
        match cmd {
            UiCommand::ConnectPlayer => {
                (*user_stopped) = false;
                (*pending_reconnect_at) = None;
                (*reconnect_attempts) = 0;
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
                        if let Some(ref p) = player {
                            let _ = event_tx
                                .send(CoreEvent::StatusMessage(format!(
                                    "{} · connected as {}",
                                    config.device_name,
                                    p.username()
                                )))
                                .await;
                            let session_clone = p.session();
                        ensure_fresh_token(config, web_api, event_tx).await;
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
                (*user_stopped) = true;
                (*pending_reconnect_at) = None;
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
                    return true;
                };
                if *oauth_in_flight {
                    let _ = event_tx
                        .send(CoreEvent::StatusMessage(
                            "Spotify OAuth is already waiting in browser...".to_string(),
                        ))
                        .await;
                    return true;
                }
                (*oauth_in_flight) = true;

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
                (*queue_reordered) = false;
                user_queued.clear();
                staged_autoplay.clear();
                (*autoplay_gen) = (*autoplay_gen).wrapping_add(1);
                (*queue_hydrate_gen) = (*queue_hydrate_gen).wrapping_add(1);
                (*queue_hydrating) = false;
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
                resume.record_play_tracks(&tracks, start_index, context_uri.clone(), shuffle);
                if let Some(ref p) = player {
                    let res = p
                        .play_tracks(tracks.clone(), start_index, context_uri.clone(), shuffle)
                        .await;
                    if let Err(e) = res {
                        if is_recoverable_player_error(&e) {
                            warn!("PlayTracks hit dead channel ({e}); reconnecting and retrying");
                            (*conn_seq) += 1;
                            if reconnect_player(
                                config,
                                event_tx,
                                viz_tap,
                    audio_output,
                                player,
                                resume,
                                *conn_seq,
                                disconnected_tx,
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
                (*queue_reordered) = false;
                user_queued.clear();
                staged_autoplay.clear();
                (*autoplay_gen) = (*autoplay_gen).wrapping_add(1);
                (*queue_hydrate_gen) = (*queue_hydrate_gen).wrapping_add(1);
                (*queue_hydrating) = false;
                (*hydrate_track_changed) = false;
                if uri.starts_with("rec:") {
                    let now_s = unix_now();
                    let cur_track = if let Some(ref p) = player {
                        p.snapshot().await.current_track
                    } else {
                        None
                    };
                    let cur_vibe = viz_tap.current_passive_snapshot();
                    let tracks = get_or_generate_virtual_playlist(
                        cache,
                        &uri,
                        now_s,
                        cur_track.as_ref(),
                        cur_vibe,
                        25,
                        false,
                        *rec_rotation_salt,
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
                            resume.record_play_tracks(&tracks, 0, None, false);
                            if let Err(e) = p.play_tracks(tracks, 0, None, false).await {
                                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    }
                    return true;
                }
                resume.record_play_uri(&uri);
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
                    let mut play_ok = false;
                    if let Err(e) = p.play_uri(&uri) {
                        if is_recoverable_player_error(&e) {
                            warn!("PlayUri hit dead channel ({e}); reconnecting and retrying");
                            (*conn_seq) += 1;
                            if reconnect_player(
                                config,
                                event_tx,
                                viz_tap,
                                audio_output,
                                player,
                                resume,
                                *conn_seq,
                                disconnected_tx,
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
                                    (*queue_hydrating) = true;
                                    let my_gen = *queue_hydrate_gen;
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
                                (*queue_hydrating) = true;
                                let my_gen = *queue_hydrate_gen;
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
                            (*conn_seq) += 1;
                            if reconnect_player(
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
                    if *queue_reordered {
                        (*queue_reordered) = false;
                        let snap = p.snapshot().await;
                        let base = snap.queue_index.unwrap_or(0);
                        let upcoming: Vec<Track> =
                            snap.queue.iter().skip(base + 1).cloned().collect();
                        if !upcoming.is_empty() {
                            user_queued
                                .retain(|u| !upcoming.iter().any(|t| t.uri == u.uri));
                            resume.record_play_tracks(&upcoming, 0, None, false);
                            match p.play_tracks(upcoming, 0, None, false).await {
                                Ok(()) => (*pending_user_skip) = true,
                                Err(e) => {
                                    let _ = event_tx
                                        .send(CoreEvent::ErrorMessage(e.to_string()))
                                        .await;
                                }
                            }
                            return true;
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
                                let batch = std::mem::take(user_queued);
                                resume.record_play_tracks(&batch, 0, None, false);
                                match p.play_tracks(batch, 0, None, false).await {
                                    Ok(()) => (*pending_user_skip) = true,
                                    Err(e) => {
                                        let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                                    }
                                }
                                return true;
                            }
                        }
                    }
                    if (*autoplay_enabled) && !staged_autoplay.is_empty() {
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
                            let batch = std::mem::take(staged_autoplay);
                            resume.record_play_tracks(&batch, 0, None, false);
                            if p.play_tracks(batch, 0, None, false).await.is_ok() {
                                (*pending_user_skip) = true;
                            }
                            return true;
                        }
                    }
                    if resume.needs_reload_on_play && !resume.tracks.is_empty() {
                        resume.start_index = (resume.start_index + 1) % resume.tracks.len();
                        resume.position_ms = 0;
                        match resume.resume_on(p, true).await {
                            Ok(_) => (*pending_user_skip) = true,
                            Err(e) => {
                                let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                            }
                        }
                    } else {
                        match p.next() {
                            Ok(()) => (*pending_user_skip) = true,
                            Err(e) => {
                                if is_recoverable_player_error(&e) {
                                    warn!("NextTrack hit dead channel ({e}); reconnecting");
                                    (*conn_seq) += 1;
                                    if reconnect_player(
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
                                    .is_ok()
                                    {
                                        if let Some(ref p2) = player {
                                            if !resume.tracks.is_empty() {
                                                resume.start_index =
                                                    (resume.start_index + 1) % resume.tracks.len();
                                                resume.position_ms = 0;
                                                if resume.resume_on(p2, true).await.is_ok() {
                                                    (*pending_user_skip) = true;
                                                }
                                            } else if p2.next().is_ok() {
                                                (*pending_user_skip) = true;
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
                    if resume.needs_reload_on_play && !resume.tracks.is_empty() {
                        resume.start_index = resume.start_index.saturating_sub(1);
                        resume.position_ms = 0;
                        if let Err(e) = resume.resume_on(p, true).await {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    } else if let Err(e) = p.prev() {
                        if is_recoverable_player_error(&e) {
                            warn!("PrevTrack hit dead channel ({e}); reconnecting");
                            (*conn_seq) += 1;
                            if reconnect_player(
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
                resume.position_ms = ms;
                persist_playback_session(cache, resume);
                if let Some(ref p) = player {
                    if resume.needs_reload_on_play && resume.has_playable_state() {
                        if let Err(e) = resume.resume_on(p, true).await {
                            let _ = event_tx.send(CoreEvent::ErrorMessage(e.to_string())).await;
                        }
                    } else if let Err(e) = p.seek_ms(ms) {
                        if is_recoverable_player_error(&e) {
                            warn!("SeekMs hit dead channel ({e}); reconnecting");
                            (*conn_seq) += 1;
                            if reconnect_player(
                                config,
                                event_tx,
                                viz_tap,
                    audio_output,
                                player,
                                resume,
                                *conn_seq,
                                disconnected_tx,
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
                resume.volume = vol.clamp(0.0, 1.0);
                if let Some(ref p) = player {
                    if let Err(e) = p.set_volume(vol).await {
                        if is_recoverable_player_error(&e) {
                            resume.sync_from_player(p).await;
                            resume.volume = vol.clamp(0.0, 1.0);
                            (*conn_seq) += 1;
                            if reconnect_player(
                                config,
                                event_tx,
                                viz_tap,
                                audio_output,
                                player,
                                resume,
                                *conn_seq,
                                disconnected_tx,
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
                resume.shuffle = shuffle;
                if let Some(ref p) = player {
                    if let Err(e) = p.set_shuffle(shuffle).await {
                        if is_recoverable_player_error(&e) {
                            resume.sync_from_player(p).await;
                            resume.shuffle = shuffle;
                            (*conn_seq) += 1;
                            if reconnect_player(
                                config,
                                event_tx,
                                viz_tap,
                                audio_output,
                                player,
                                resume,
                                *conn_seq,
                                disconnected_tx,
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
                resume.repeat_mode = mode;
                if let Some(ref p) = player {
                    if let Err(e) = p.set_repeat(mode).await {
                        if is_recoverable_player_error(&e) {
                            resume.sync_from_player(p).await;
                            resume.repeat_mode = mode;
                            (*conn_seq) += 1;
                            if reconnect_player(
                                config,
                                event_tx,
                                viz_tap,
                                audio_output,
                                player,
                                resume,
                                *conn_seq,
                                disconnected_tx,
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


            _ => {}
        }
        true
    }
}
