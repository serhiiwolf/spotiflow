use super::{push_nav_history, should_accept_artist_profile, InputMode, OverlayKind, SpotiflowApp};
use crate::models::{
    ArtistAlbumFilter, ConnectionState, CoreEvent, GenreCluster, NavSection, PlaybackSnapshot,
    UiCommand,
};
use gpui::{Context, ScrollStrategy, UniformListScrollHandle};
use std::collections::HashSet;
use std::sync::Arc;

impl SpotiflowApp {
    pub(super) fn handle_core_event(&mut self, event: CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::PlayerConnectionChanged(state) => {
                let newly_connected = matches!(state, ConnectionState::Connected { .. })
                    && !matches!(self.player_connection, ConnectionState::Connected { .. });
                self.player_connection = state;
                if newly_connected {
                    if let NavSection::Playlist { id, .. } = &self.active_section {
                        if self.active_playlist_tracks.len() <= 1 {
                            self.bridge.send(UiCommand::LoadPlaylistTracks(id.clone()));
                        }
                    }
                }
            }
            CoreEvent::WebApiConnected { display_name } => {
                self.web_api_user = Some(display_name);
                self.has_client_id = true;
            }
            CoreEvent::WebApiAuthRequired { has_client_id } => {
                self.has_client_id = has_client_id;
                self.is_loading_collection = false;
                self.is_loading_home = false;
                if !has_client_id {
                    self.active_section = NavSection::Settings;
                }
            }
            CoreEvent::StatusMessage(msg) => {
                let clean = msg.split_whitespace().collect::<Vec<_>>().join(" ");
                self.status_banner = Some((clean, false));
            }
            CoreEvent::ErrorMessage(err) => {
                self.is_loading_collection = false;
                self.is_loading_home = false;
                self.is_loading_devices = false;
                let clean = err.split_whitespace().collect::<Vec<_>>().join(" ");
                self.status_banner = Some((clean, true));
            }
            CoreEvent::PlaybackUpdated(mut snapshot) => {
                // Preserve displayed track metadata across silent reconnects before Play is pressed
                if snapshot.current_track.is_none()
                    && !snapshot.is_playing
                    && self.playback.current_track.is_some()
                {
                    snapshot.current_track = self.playback.current_track.clone();
                    snapshot.duration_ms = self.playback.duration_ms;
                    snapshot.position_ms = self.playback.position_ms;
                    snapshot.queue = self.playback.queue.clone();
                    snapshot.queue_index = self.playback.queue_index;
                }
                if snapshot.is_playing {
                    // Clear any stale error banner once playback is active again
                    if matches!(self.status_banner, Some((_, true))) {
                        self.status_banner = None;
                    }
                }
                if let Some(url) = snapshot
                    .current_track
                    .as_ref()
                    .and_then(|t| t.cover_url.as_ref())
                {
                    if !self.cover_paths.contains_key(url)
                        && self.requested_covers.insert(url.clone())
                    {
                        self.bridge
                            .send(UiCommand::PrefetchCovers(vec![url.clone()]));
                    }
                }
                let prev_track = self.playback.current_track.clone();
                let track_changed = match (&prev_track, &snapshot.current_track) {
                    (Some(a), Some(b)) => !a.matches_playback(b),
                    (None, Some(_)) => true,
                    _ => false,
                };
                self.viz
                    .set_track(snapshot.current_track.as_ref().map(|t| t.uri.as_str()));
                self.playback = snapshot;
                if let Some(ref mut mc) = self.media_controls {
                    mc.sync(&self.playback);
                }
                if track_changed {
                    if let Some(ref tray) = self.system_tray {
                        let tip = match &self.playback.current_track {
                            Some(t) => format!("Spotiflow — {} · {}", t.name, t.artists),
                            None => "Spotiflow".to_string(),
                        };
                        tray.update_tooltip(&tip);
                    }
                    self.follow_selected_row_on_track_change(prev_track.as_ref());
                    self.lyrics_offset_ms = 0;
                    self.lyrics_auto_scroll = true;
                    self.lyrics_cursor = None;
                    self.last_lyrics_scrolled_idx = None;
                    self.lyrics_anim_task = None;
                    if matches!(self.active_section, NavSection::Lyrics | NavSection::Waveform) {
                        self.request_lyrics_for_current(false, cx);
                    }
                    if let Some(ref cur) = self.playback.current_track {
                        if self.active_waveform_uri.as_deref() != Some(cur.uri.as_str()) {
                            self.active_waveform_uri = Some(cur.uri.clone());
                            self.active_waveform_bins = [0; 240];
                            self.waveform_scrubbing = None;
                            self.bridge.send(UiCommand::LoadWaveform {
                                track_uri: cur.uri.clone(),
                                duration_ms: cur.duration_ms,
                            });
                        }
                    }
                }
            }
            CoreEvent::PositionTick {
                position_ms,
                duration_ms,
            } => {
                self.playback.position_ms = position_ms;
                if duration_ms > 0 {
                    self.playback.duration_ms = duration_ms;
                }
                if self.active_section == NavSection::Lyrics && self.lyrics_auto_scroll {
                    self.sync_lyrics_scroll_to_position(cx);
                }
                if self.active_section == NavSection::Waveform {
                    if let Some((live_uri, live_bins)) = self.bridge.viz_tap().peek_waveform() {
                        let matches_cur = self
                            .playback
                            .current_track
                            .as_ref()
                            .map(|t| t.uri == live_uri)
                            .unwrap_or(false);
                        if matches_cur {
                            self.active_waveform_uri = Some(live_uri);
                            self.active_waveform_bins = live_bins;
                        }
                    }
                }
            }
            CoreEvent::LikedSongsLoaded { tracks, total } => {
                self.liked_uris = tracks.iter().map(|t| t.uri.clone()).collect();
                self.liked_total = total.max(tracks.len());
                self.liked_songs = tracks;
                if matches!(self.active_section, NavSection::LikedSongs) {
                    self.is_loading_collection = self.liked_songs.len() < self.liked_total;
                }
            }
            CoreEvent::LikedSongsAppended { tracks, total } => {
                for t in &tracks {
                    self.liked_uris.insert(t.uri.clone());
                }
                self.liked_songs.extend(tracks);
                self.liked_total = total.max(self.liked_songs.len());
                if matches!(self.active_section, NavSection::LikedSongs) {
                    self.is_loading_collection = self.liked_songs.len() < self.liked_total;
                }
            }
            CoreEvent::RecentTracksLoaded(tracks) => {
                self.recent_tracks = tracks;
                if matches!(self.active_section, NavSection::Recent) {
                    self.is_loading_collection = false;
                }
            }
            CoreEvent::TopTracksLoaded(tracks) => {
                self.top_tracks = tracks;
                if matches!(self.active_section, NavSection::TopTracks) {
                    self.is_loading_collection = false;
                }
            }
            CoreEvent::PlaylistsLoaded(playlists) => {
                self.playlists = playlists;
            }
            CoreEvent::HomeMixesLoaded { mixes, updated_at } => {
                self.home_mixes = mixes;
                self.home_updated_at = Some(updated_at);
                self.is_loading_home = false;
                let count = self.filtered_home_mixes().len();
                if count > 0 && self.selected_mix_index >= count {
                    self.selected_mix_index = 0;
                }
            }
            CoreEvent::PlaylistTracksLoaded {
                playlist_id,
                tracks,
                total,
            } => {
                if let NavSection::Playlist { id, .. } = &self.active_section {
                    if id == &playlist_id {
                        self.active_playlist_total = total.max(tracks.len());
                        self.active_playlist_tracks = tracks;
                        self.is_loading_collection =
                            self.active_playlist_tracks.len() < self.active_playlist_total;
                        self.sync_selected_row_to_current_track();
                    }
                }
            }
            CoreEvent::PlaylistTracksAppended {
                playlist_id,
                tracks,
                total,
            } => {
                if let NavSection::Playlist { id, .. } = &self.active_section {
                    if id == &playlist_id {
                        let prev_len = self.active_playlist_tracks.len();
                        self.active_playlist_tracks.extend(tracks);
                        self.active_playlist_total =
                            total.max(self.active_playlist_tracks.len());
                        self.is_loading_collection =
                            self.active_playlist_tracks.len() < self.active_playlist_total;
                        if self.selected_row.is_none() {
                            if let Some(ref cur) = self.playback.current_track {
                                if let Some(rel) = self.active_playlist_tracks[prev_len..]
                                    .iter()
                                    .position(|t| t.matches_playback(cur))
                                {
                                    let pos = prev_len + rel;
                                    self.selected_row = Some(pos);
                                    self.track_list_scroll
                                        .scroll_to_item(pos, ScrollStrategy::Center);
                                }
                            }
                        }
                    }
                }
            }
            CoreEvent::SearchResultsLoaded {
                query,
                tracks,
                artists,
            } => {
                if query.is_empty() || query == self.search_query.trim() {
                    let q_lower = query.trim().to_ascii_lowercase();
                    let is_special = q_lower.starts_with("-a ")
                        || q_lower == "-a"
                        || q_lower.starts_with("-p ")
                        || q_lower == "-p";
                    self.search_has_more = !tracks.is_empty() && !is_special;
                    self.search_loading_more = false;
                    self.search_results = tracks;
                    self.search_artists = artists;
                    self.is_loading_collection = false;
                }
            }
            CoreEvent::SearchResultsAppended {
                query,
                tracks,
                has_more,
            } => {
                if query == self.search_query.trim() {
                    let mut seen: HashSet<String> =
                        self.search_results.iter().map(|t| t.uri.clone()).collect();
                    for t in tracks {
                        if seen.insert(t.uri.clone()) {
                            self.search_results.push(t);
                        }
                    }
                    self.search_has_more = has_more;
                    self.search_loading_more = false;
                }
            }
            CoreEvent::ArtistProfileLoaded(profile) => {
                if self.pending_artist_lookup {
                    self.pending_artist_lookup = false;
                    let current = self.active_section.clone();
                    push_nav_history(&mut self.nav_history, current);
                    self.overlay = OverlayKind::None;
                    self.input_mode = InputMode::Normal;
                    self.last_command_hint = format!("artist {}", profile.artist.name.to_lowercase());
                    self.active_section = NavSection::Artist {
                        id: profile.artist.id.clone(),
                        name: profile.artist.name.clone(),
                    };
                    self.active_artist_profile = Some(profile);
                    self.artist_loading = false;
                    self.artist_album_filter = ArtistAlbumFilter::All;
                    self.selected_row = Some(0);
                    self.sync_selected_row_to_current_track();
                } else if should_accept_artist_profile(&self.active_section, &profile.artist.id) {
                    self.active_artist_profile = Some(profile);
                    self.artist_loading = false;
                    self.sync_selected_row_to_current_track();
                }
            }
            CoreEvent::AlbumTracksLoaded { album_id, tracks } => {
                if matches!(&self.active_section, NavSection::Album { id, .. } if id == &album_id) {
                    self.active_album_tracks = tracks;
                    self.album_loading = false;
                    self.is_loading_collection = false;
                    self.sync_selected_row_to_current_track();
                }
            }
            CoreEvent::LoggedOut => {
                self.web_api_user = None;
                self.liked_songs.clear();
                self.liked_uris.clear();
                self.liked_total = 0;
                self.recent_tracks.clear();
                self.top_tracks.clear();
                self.home_mixes.clear();
                self.playlists.clear();
                self.active_playlist_tracks.clear();
                self.active_playlist_total = 0;
                self.active_artist_profile = None;
                self.active_album_tracks.clear();
                self.active_radio_uri = None;
                self.autoplay_uris.clear();
                self.disliked_uris.clear();
                self.muted_artists.clear();
                self.feedback_entries.clear();
                self.can_undo_feedback = false;
                self.taste_summary = None;
                self.target_track_for_menu = None;
                self.target_track_row_index = None;
                self.confirm_delete_playlist_id = None;
                self.nav_history.clear();
                self.selected_row = None;
                self.selected_mix_index = 0;
                self.active_section = NavSection::Home;
                self.search_results.clear();
                self.search_artists.clear();
                self.devices.clear();
                self.active_lyrics = None;
                self.lyrics_loading = false;
                self.active_waveform_uri = None;
                self.active_waveform_bins = [0; 240];
                self.waveform_scrubbing = None;
                self.waveform_hover_ratio = None;
                self.playback = PlaybackSnapshot::default();
                self.viz.set_track(None);
                if let Some(ref mut mc) = self.media_controls {
                    mc.sync(&self.playback);
                }
                if let Some(ref tray) = self.system_tray {
                    tray.update_tooltip("Spotiflow");
                }
            }
            CoreEvent::ClientIdSaved => {
                self.has_client_id = true;
                self.client_id_input.clear();
                self.client_id_cursor = 0;
                self.input_mode = InputMode::Normal;
            }
            CoreEvent::SimilarTracksReady { seed_name, tracks } => {
                let added = tracks.len();
                self.playback.queue.extend(tracks.clone());
                self.bridge.send(UiCommand::PlayTracks {
                    tracks,
                    start_index: 0,
                    context_uri: None,
                    shuffle: false,
                });
                self.status_banner = Some((
                    format!("Started radio ({added} similar tracks to '{seed_name}')"),
                    false,
                ));
            }
            CoreEvent::AutoplayChanged(enabled) => {
                self.autoplay_enabled = enabled;
                if !enabled {
                    self.autoplay_uris.clear();
                }
            }
            CoreEvent::AutoplayQueued { seed_name, tracks } => {
                let count = tracks.len();
                for t in &tracks {
                    self.autoplay_uris.insert(t.uri.clone());
                }
                self.status_banner = Some((
                    format!("✦ Smart Queue queued {count} tracks from «{seed_name}»"),
                    false,
                ));
            }
            CoreEvent::FeedbackUpdated {
                disliked_uris,
                muted_artists,
                entries,
                can_undo,
            } => {
                self.disliked_uris = disliked_uris.into_iter().collect();
                self.muted_artists = muted_artists;
                self.feedback_entries = entries;
                self.can_undo_feedback = can_undo;
            }
            CoreEvent::TasteSummaryLoaded(summary) => {
                let artists = summary
                    .top_artists
                    .iter()
                    .take(3)
                    .map(|(n, _)| n.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                let bpm_str = if summary.avg_bpm > 0 {
                    format!(" · Avg {} BPM", summary.avg_bpm)
                } else {
                    String::new()
                };
                self.status_banner = Some((
                    format!(
                        "Taste Profile: {} plays ({}% skip) · {} profiled{} · Top: {}",
                        summary.total_plays,
                        summary.skip_rate_pct,
                        summary.profiled_tracks,
                        bpm_str,
                        if artists.is_empty() { "building..." } else { &artists }
                    ),
                    false,
                ));
                self.taste_summary = Some(summary);
            }
            CoreEvent::CurrentAudioProfileUpdated { bpm, energy } => {
                self.live_audio_vibe = Some((bpm, energy));
                if bpm >= 50 {
                    if let Some(ref t) = self.playback.current_track {
                        // Only fill in live PCM BPM if we don't already have an API/cached BPM
                        self.track_bpms.entry(t.uri.clone()).or_insert(bpm);
                    }
                }
                if let Some(m) = self
                    .home_mixes
                    .iter_mut()
                    .find(|m| m.playlist_id == "rec:mood:match")
                {
                    let lvl = if energy > 0.65 {
                        "HIGH"
                    } else if energy < 0.35 {
                        "LOW"
                    } else {
                        "MID"
                    };
                    m.seed_badge = format!("◉ {bpm} BPM · {lvl}");
                }
            }
            CoreEvent::TrackMetadataSynced {
                track_bpms,
                track_keys,
                artist_genres,
            } => {
                for (uri, bpm) in track_bpms {
                    if bpm >= 50 {
                        self.track_bpms.insert(uri, bpm);
                    }
                }
                for (uri, key) in track_keys {
                    self.track_keys.insert(uri, key);
                }
                for (artist_key, cluster) in artist_genres {
                    if cluster != GenreCluster::Unknown {
                        self.artist_genres.insert(artist_key, cluster);
                    }
                }
            }
            CoreEvent::PlaylistCreated(pl) => {
                if !self.playlists.iter().any(|p| p.id == pl.id) {
                    self.playlists.insert(0, pl);
                }
            }
            CoreEvent::PlaylistTrackRemoved {
                playlist_id,
                track_uri,
            } => {
                if let NavSection::Playlist { ref id, .. } = self.active_section {
                    if id == &playlist_id {
                        if let Some(pos) = self
                            .active_playlist_tracks
                            .iter()
                            .position(|t| t.uri == track_uri)
                        {
                            self.active_playlist_tracks.remove(pos);
                            self.active_playlist_total =
                                self.active_playlist_total.saturating_sub(1);
                            if self.active_playlist_tracks.is_empty() {
                                self.selected_row = None;
                            } else if let Some(sel) = self.selected_row {
                                if sel >= self.active_playlist_tracks.len() {
                                    self.selected_row = Some(self.active_playlist_tracks.len() - 1);
                                }
                            }
                        }
                    }
                }
                if let Some(pl) = self.playlists.iter_mut().find(|p| p.id == playlist_id) {
                    pl.track_count = pl.track_count.saturating_sub(1);
                }
            }
            CoreEvent::PlaylistDeleted { playlist_id } => {
                self.playlists.retain(|p| p.id != playlist_id);
                if self.confirm_delete_playlist_id.as_deref() == Some(playlist_id.as_str()) {
                    self.confirm_delete_playlist_id = None;
                }
                if matches!(&self.active_section, NavSection::Playlist { id, .. } if id == &playlist_id)
                {
                    self.active_playlist_tracks.clear();
                    self.active_playlist_total = 0;
                    self.active_section = NavSection::PlaylistsOverview;
                }
            }
            CoreEvent::LyricsLoaded(lyrics) => {
                let matches_current = self
                    .playback
                    .current_track
                    .as_ref()
                    .map(|t| t.uri == lyrics.track_uri)
                    .unwrap_or(false);
                if matches_current {
                    self.lyrics_loading = false;
                    self.lyrics_scroll = UniformListScrollHandle::new();
                    self.last_lyrics_scrolled_idx = None;
                    self.lyrics_anim_task = None;
                    self.lyrics_cursor = None;
                    self.lyrics_auto_scroll = true;
                    let cache_note = if lyrics.from_cache {
                        "lrclib.net (cached)"
                    } else {
                        "lrclib.net"
                    };
                    if self.active_section == NavSection::Lyrics {
                        self.last_command_hint = format!("synced lyrics · {cache_note}");
                    }
                    self.active_lyrics = Some(lyrics);
                    if self.active_section == NavSection::Lyrics {
                        self.sync_lyrics_scroll_to_position(cx);
                    }
                }
            }
            CoreEvent::WaveformUpdated { track_uri, bins } => {
                let matches_current = self
                    .playback
                    .current_track
                    .as_ref()
                    .map(|t| t.uri == track_uri)
                    .unwrap_or(false);
                if matches_current {
                    self.active_waveform_uri = Some(track_uri);
                    self.active_waveform_bins = bins;
                }
            }
            CoreEvent::TrackLikeUpdated { uri, liked } => {
                if liked {
                    self.liked_uris.insert(uri.clone());
                    if !self.liked_songs.iter().any(|t| t.uri == uri) {
                        let found = self
                            .playback
                            .current_track
                            .as_ref()
                            .filter(|t| t.uri == uri)
                            .cloned()
                            .or_else(|| {
                                self.visible_tracks()
                                    .iter()
                                    .find(|t| t.uri == uri)
                                    .cloned()
                            });
                        if let Some(track) = found {
                            self.liked_songs.insert(0, track);
                            self.liked_total = (self.liked_total + 1).max(self.liked_songs.len());
                        }
                    }
                } else {
                    self.liked_uris.remove(&uri);
                    let before = self.liked_songs.len();
                    self.liked_songs.retain(|t| t.uri != uri);
                    let removed = before.saturating_sub(self.liked_songs.len());
                    if removed > 0 {
                        self.liked_total = self.liked_total.saturating_sub(removed);
                    }
                }
            }
            CoreEvent::CoversCached(entries) => {
                for (url, path) in entries {
                    self.cover_paths.insert(url, Arc::from(path.as_path()));
                }
            }
            CoreEvent::DevicesLoaded(list) => {
                self.devices = list;
                self.is_loading_devices = false;
            }
            CoreEvent::AudioOutputsLoaded {
                devices,
                selected,
                active,
            } => {
                self.audio_outputs = devices;
                self.selected_audio_output = selected;
                self.active_audio_output = active;
            }
            CoreEvent::SeedRadioReady(mix) => {
                let uri = mix.playlist_uri.clone();
                let title = mix.title.clone();
                let mix_id = mix.playlist_id.clone();
                let removed_idx = self
                    .filtered_home_mixes()
                    .iter()
                    .position(|m| m.playlist_id == mix_id);
                self.home_mixes.retain(|m| m.playlist_id != mix_id);
                self.home_mixes.insert(0, mix);
                let filtered = self.filtered_home_mixes();
                let filtered_len = filtered.len();
                let inserted_at_top = filtered
                    .first()
                    .map(|m| m.playlist_id == mix_id)
                    .unwrap_or(false);
                if inserted_at_top
                    && removed_idx
                        .map(|i| i > self.selected_mix_index)
                        .unwrap_or(true)
                {
                    self.selected_mix_index =
                        (self.selected_mix_index + 1).min(filtered_len.saturating_sub(1));
                }
                self.active_radio_uri = Some(uri.clone());
                self.status_banner = Some((format!("Started Radio: '{title}'"), false));
                self.bridge.send(UiCommand::PlayUri(uri));
            }
        }
        cx.notify();
    }
}
