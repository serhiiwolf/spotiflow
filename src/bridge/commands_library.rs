use super::history::{
    build_merged_recent_from_cache,
    load_rec_data_from_cache,
};
use super::library::{
    spawn_cover_prefetch, spawn_liked_pagination, spawn_playlist_tracks_pagination,
    spawn_playlists_refresh,
};
use super::mixes::{
    get_or_generate_virtual_playlist,
    spawn_bpm_enrichment, spawn_home_mixes_refresh, unix_now,
};
use super::playback::ensure_fresh_token;
use super::CoreState;
use crate::models::{
    ArtistProfile, CoreEvent, UiCommand,
};
use crate::spotify::player::{
    fetch_album_tracks_via_librespot, fetch_artist_profile_via_librespot,
};
use std::sync::atomic::Ordering;

impl CoreState {
    pub(super) async fn handle_library_cmd(&mut self, cmd: UiCommand) -> bool {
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
            rec_rotation_salt,
            liked_gen,
            playlist_gen,
            playlists_gen,
            home_gen,
            auth_gen,
            ..
        } = self;
        match cmd {
            UiCommand::ToggleLikeTrack { uri, save } => {
                ensure_fresh_token(config, web_api, event_tx).await;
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
                ensure_fresh_token(config, web_api, event_tx).await;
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
                ensure_fresh_token(config, web_api, event_tx).await;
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
                ensure_fresh_token(config, web_api, event_tx).await;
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
                ensure_fresh_token(config, web_api, event_tx).await;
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
                        cache,
                        &playlist_id,
                        now_s,
                        cur_track.as_ref(),
                        cur_vibe,
                        25,
                        false,
                        *rec_rotation_salt,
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
                    return true;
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
                ensure_fresh_token(config, web_api, event_tx).await;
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
                    (*rec_rotation_salt) = (*rec_rotation_salt).wrapping_add(1);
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
                        return true;
                    }
                }
                ensure_fresh_token(config, web_api, event_tx).await;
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

            UiCommand::SearchMore { query, offset } => {
                let trimmed = query.trim().to_string();
                if trimmed.is_empty() {
                    return true;
                }
                ensure_fresh_token(config, web_api, event_tx).await;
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
                    return true;
                }
                ensure_fresh_token(config, web_api, event_tx).await;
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
                ensure_fresh_token(config, web_api, event_tx).await;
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

            UiCommand::LoadAlbumTracks {
                album_id,
                album_name,
                cover_url,
            } => {
                let sess_opt = player
                    .as_ref()
                    .filter(|p| p.is_alive())
                    .map(|p| p.session());
                ensure_fresh_token(config, web_api, event_tx).await;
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
                    return true;
                }
                ensure_fresh_token(config, web_api, event_tx).await;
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

            UiCommand::CreatePlaylist {
                name,
                is_public,
                initial_track,
            } => {
                ensure_fresh_token(config, web_api, event_tx).await;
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
                ensure_fresh_token(config, web_api, event_tx).await;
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
                ensure_fresh_token(config, web_api, event_tx).await;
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
                ensure_fresh_token(config, web_api, event_tx).await;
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


            _ => {}
        }
        true
    }
}
