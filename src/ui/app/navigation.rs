use super::{push_nav_history, HomeShelfSections, InputMode, OverlayKind, SpotiflowApp};
use crate::models::{
    ArtistAlbum, ArtistAlbumFilter, ArtistProfile, ArtistSummary, HomeMix, HomeMixFilter,
    HomeMixSource, LyricsKind, NavSection, Playlist, Track, UiCommand,
};
use crate::ui::lyrics::{LYRICS_ROW_HEIGHT, LYRICS_SYNCED_PAD_ROWS};
use gpui::{point, px, AsyncApp, Context, ScrollStrategy, UniformListScrollHandle, WeakEntity};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

impl SpotiflowApp {
    pub fn queue_start_index(&self) -> usize {
        let len = self.playback.queue.len();
        if len == 0 {
            return 0;
        }
        self.playback
            .queue_index
            .map(|ix| ix.min(len.saturating_sub(1)))
            .unwrap_or(0)
    }

    pub fn visible_tracks(&self) -> &[Track] {
        match &self.active_section {
            NavSection::LikedSongs => &self.liked_songs,
            NavSection::Recent => &self.recent_tracks,
            NavSection::TopTracks => &self.top_tracks,
            NavSection::Queue => {
                let start = self.queue_start_index();
                &self.playback.queue[start..]
            }
            NavSection::Playlist { .. } => &self.active_playlist_tracks,
            NavSection::Search => &self.search_results,
            NavSection::Artist { .. } => self
                .active_artist_profile
                .as_ref()
                .map(|p| p.top_tracks.as_slice())
                .unwrap_or(&[]),
            NavSection::Album { .. } => &self.active_album_tracks,
            NavSection::Home
            | NavSection::PlaylistsOverview
            | NavSection::Lyrics
            | NavSection::Waveform
            | NavSection::Settings => &[],
        }
    }

    pub(super) fn sync_selected_row_to_current_track(&mut self) {
        if matches!(self.active_section, NavSection::Queue) {
            self.selected_row = (!self.visible_tracks().is_empty()).then_some(0);
            return;
        }
        if let Some(ref cur) = self.playback.current_track {
            if let Some(pos) = self
                .visible_tracks()
                .iter()
                .position(|t| t.matches_playback(cur))
            {
                self.selected_row = Some(pos);
                self.track_list_scroll
                    .scroll_to_item(pos, ScrollStrategy::Center);
                return;
            }
        }
        if self.selected_row.is_none() && !self.visible_tracks().is_empty() {
            self.selected_row = Some(0);
        }
    }

    pub(super) fn follow_selected_row_on_track_change(&mut self, prev_track: Option<&Track>) {
        if matches!(self.active_section, NavSection::Queue) {
            self.selected_row = (!self.visible_tracks().is_empty()).then_some(0);
            return;
        }
        let Some(cur) = self.playback.current_track.clone() else {
            return;
        };
        let tracks = self.visible_tracks();
        let Some(new_ix) = tracks.iter().position(|t| t.matches_playback(&cur)) else {
            return;
        };
        let cursor_was_on_prev = match (self.selected_row, prev_track) {
            (Some(sel), Some(prev)) => tracks.get(sel).is_some_and(|t| t.matches_playback(prev)),
            _ => false,
        };
        if self.selected_row.is_none() || self.selected_row == Some(0) || cursor_was_on_prev {
            self.selected_row = Some(new_ix);
            self.track_list_scroll
                .scroll_to_item(new_ix, ScrollStrategy::Center);
        }
    }

    pub fn home_shelf_sections(&self) -> HomeShelfSections<'_> {
        let filter = self.home_filter;
        let all_for_you: Vec<&HomeMix> = self
            .home_mixes
            .iter()
            .filter(|m| m.source == HomeMixSource::ForYou)
            .collect();
        let all_moods: Vec<&HomeMix> = self
            .home_mixes
            .iter()
            .filter(|m| m.source == HomeMixSource::Mood)
            .collect();
        let all_top: Vec<&HomeMix> = self
            .home_mixes
            .iter()
            .filter(|m| m.source == HomeMixSource::TopTrack)
            .collect();
        let all_artists: Vec<&HomeMix> = self
            .home_mixes
            .iter()
            .filter(|m| m.source == HomeMixSource::TopArtist)
            .collect();
        let all_recent: Vec<&HomeMix> = self
            .home_mixes
            .iter()
            .filter(|m| m.source == HomeMixSource::RecentTrack)
            .collect();

        let featured = if filter == HomeMixFilter::All {
            all_top
                .first()
                .copied()
                .or_else(|| all_for_you.first().copied())
                .or_else(|| self.home_mixes.first())
        } else {
            None
        };

        let for_you = if matches!(filter, HomeMixFilter::All | HomeMixFilter::ForYou) {
            all_for_you.into_iter().take(4).collect()
        } else {
            Vec::new()
        };
        let moods = if matches!(filter, HomeMixFilter::All | HomeMixFilter::Moods) {
            all_moods.into_iter().take(5).collect()
        } else {
            Vec::new()
        };
        let top = if matches!(filter, HomeMixFilter::All | HomeMixFilter::TopSeeds) {
            if featured.is_some() && all_top.len() > 1 {
                all_top[1..].iter().copied().take(4).collect()
            } else {
                all_top.into_iter().take(4).collect()
            }
        } else {
            Vec::new()
        };
        let artists = if matches!(filter, HomeMixFilter::All | HomeMixFilter::ArtistSeeds) {
            all_artists.into_iter().take(4).collect()
        } else {
            Vec::new()
        };
        let recent = if matches!(filter, HomeMixFilter::All | HomeMixFilter::RecentSeeds) {
            all_recent.into_iter().take(4).collect()
        } else {
            Vec::new()
        };

        HomeShelfSections {
            featured,
            for_you,
            moods,
            top,
            artists,
            recent,
        }
    }

    pub fn filtered_home_mixes(&self) -> Vec<&HomeMix> {
        self.home_shelf_sections().ordered_shelf_cards()
    }

    pub fn open_home_mix(&mut self, mix: HomeMix, play_immediately: bool, cx: &mut Context<Self>) {
        if play_immediately {
            self.active_radio_uri = Some(mix.playlist_uri.clone());
            self.status_banner = Some((format!("Playing mix '{}'...", mix.title), false));
            self.bridge.send(UiCommand::PlayUri(mix.playlist_uri));
            cx.notify();
        } else {
            self.select_section(
                NavSection::Playlist {
                    id: mix.playlist_id,
                    name: mix.title,
                },
                cx,
            );
        }
    }

    pub fn refresh_home_mixes(&mut self, cx: &mut Context<Self>) {
        self.is_loading_home = true;
        self.last_command_hint = "home refresh".to_string();
        self.status_banner = Some((
            "Refreshing personalized mixes via librespot spclient...".to_string(),
            false,
        ));
        self.bridge
            .send(UiCommand::LoadHomeMixes { force_refresh: true });
        cx.notify();
    }

    pub fn activate_home_mix(&mut self, index: usize, play_immediately: bool, cx: &mut Context<Self>) {
        let Some(mix) = self.filtered_home_mixes().get(index).cloned().cloned() else {
            return;
        };
        self.open_home_mix(mix, play_immediately, cx);
    }

    pub fn visible_total(&self) -> usize {
        match &self.active_section {
            NavSection::LikedSongs => self.liked_total.max(self.liked_songs.len()),
            NavSection::Playlist { .. } => self
                .active_playlist_total
                .max(self.active_playlist_tracks.len()),
            _ => self.visible_tracks().len(),
        }
    }

    pub fn select_section(&mut self, section: NavSection, cx: &mut Context<Self>) {
        self.pending_artist_lookup = false;
        self.overlay = OverlayKind::None;
        self.input_mode = match section {
            NavSection::Search => InputMode::Search,
            _ => InputMode::Normal,
        };
        if self.active_section != section {
            self.track_list_scroll = UniformListScrollHandle::new();
            self.selected_row = Some(0);
            self.confirm_delete_playlist_id = None;
            self.dragging_queue_row = None;
            self.drag_queue_target = None;
        }

        match &section {
            NavSection::Home => {
                self.last_command_hint = "recently".to_string();
                if self.home_mixes.is_empty() {
                    self.is_loading_home = true;
                    self.bridge
                        .send(UiCommand::LoadHomeMixes { force_refresh: false });
                }
            }
            NavSection::LikedSongs => {
                self.last_command_hint = "liked".to_string();
                if self.liked_songs.is_empty() {
                    self.is_loading_collection = true;
                    self.bridge.send(UiCommand::LoadLikedSongs);
                } else {
                    self.is_loading_collection = self.liked_songs.len() < self.liked_total;
                }
            }
            NavSection::Recent => {
                self.last_command_hint = "recently".to_string();
                self.is_loading_collection = self.recent_tracks.is_empty();
                self.bridge.send(UiCommand::LoadRecentTracks);
            }
            NavSection::TopTracks => {
                self.last_command_hint = "top".to_string();
                self.is_loading_collection = self.top_tracks.is_empty();
                self.bridge.send(UiCommand::LoadTopTracks);
            }
            NavSection::Queue => {
                self.last_command_hint = "queue".to_string();
                self.is_loading_collection = false;
            }
            NavSection::Lyrics => {
                self.last_command_hint = "synced lyrics · lrclib.net".to_string();
                self.is_loading_collection = false;
                self.lyrics_auto_scroll = true;
                self.lyrics_cursor = None;
                self.last_lyrics_scrolled_idx = None;
                let needs_fetch = match (&self.playback.current_track, &self.active_lyrics) {
                    (Some(cur), Some(ly)) => ly.track_uri != cur.uri,
                    (Some(_), None) => true,
                    (None, _) => false,
                };
                if needs_fetch {
                    self.request_lyrics_for_current(false, cx);
                } else {
                    self.sync_lyrics_scroll_to_position(cx);
                }
            }
            NavSection::Waveform => {
                self.last_command_hint = "waveform view · W (480ms sync · 240 bins)".to_string();
                self.status_banner = None;
                self.waveform_scrubbing = None;
                self.is_loading_collection = false;
                if let Some(cur) = self.playback.current_track.clone() {
                    self.bridge.send(UiCommand::LoadWaveform {
                        track_uri: cur.uri,
                        duration_ms: cur.duration_ms,
                    });
                    let needs_lyrics = match (&self.playback.current_track, &self.active_lyrics) {
                        (Some(t), Some(ly)) => ly.track_uri != t.uri,
                        (Some(_), None) => true,
                        (None, _) => false,
                    };
                    if needs_lyrics {
                        self.request_lyrics_for_current(false, cx);
                    }
                }
            }
            NavSection::Playlist { id, name } => {
                self.last_command_hint = format!("pl {}", name.to_lowercase());
                self.active_playlist_tracks.clear();
                self.active_playlist_total = 0;
                self.is_loading_collection = true;
                self.bridge.send(UiCommand::LoadPlaylistTracks(id.clone()));
            }
            NavSection::PlaylistsOverview => {
                self.last_command_hint = "playlist".to_string();
                self.is_loading_collection = false;
            }
            NavSection::Search => {
                self.last_command_hint = "search".to_string();
                self.is_loading_collection = false;
            }
            NavSection::Settings => {
                self.last_command_hint = "settings".to_string();
                self.is_loading_collection = false;
                self.bridge.send(UiCommand::LoadAudioOutputs);
            }
            NavSection::Artist { name, .. } => {
                self.last_command_hint = format!("artist {}", name.to_lowercase());
                self.is_loading_collection = false;
            }
            NavSection::Album {
                id,
                name,
                cover_url,
                ..
            } => {
                self.last_command_hint = format!("album {}", name.to_lowercase());
                self.active_album_tracks.clear();
                self.album_loading = true;
                self.is_loading_collection = true;
                self.bridge.send(UiCommand::LoadAlbumTracks {
                    album_id: id.clone(),
                    album_name: name.clone(),
                    cover_url: cover_url.clone(),
                });
            }
        }
        self.active_section = section;
        self.sync_selected_row_to_current_track();
        cx.notify();
    }

    pub fn open_album(
        &mut self,
        album: ArtistAlbum,
        artist_name: String,
        cx: &mut Context<Self>,
    ) {
        self.pending_artist_lookup = false;
        let current = self.active_section.clone();
        push_nav_history(&mut self.nav_history, current);
        self.overlay = OverlayKind::None;
        self.input_mode = InputMode::Normal;
        self.last_command_hint = format!("album {}", album.name.to_lowercase());
        self.active_album_tracks.clear();
        self.album_loading = true;
        self.is_loading_collection = true;
        self.selected_row = Some(0);
        self.active_section = NavSection::Album {
            id: album.id.clone(),
            name: album.name.clone(),
            artist_name: artist_name.clone(),
            release_year: album.release_year,
            cover_url: album.cover_url.clone(),
        };
        self.bridge.send(UiCommand::LoadAlbumTracks {
            album_id: album.id,
            album_name: album.name,
            cover_url: album.cover_url,
        });
        cx.notify();
    }

    pub fn open_artist_by_name(&mut self, name: String, cx: &mut Context<Self>) {
        let primary = name
            .split(',')
            .next()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        if primary.is_empty() {
            return;
        }
        self.pending_artist_lookup = true;
        self.status_banner = Some((format!("Opening artist '{primary}'..."), false));
        self.bridge.send(UiCommand::OpenArtistByName(primary));
        cx.notify();
    }

    pub fn queue_track(&mut self, track: Track, cx: &mut Context<Self>) {
        self.bridge.send(UiCommand::AddToQueue(vec![track]));
        cx.notify();
    }

    pub fn queue_selected_track(&mut self, cx: &mut Context<Self>) {
        let target = self
            .selected_row
            .and_then(|ix| self.visible_tracks().get(ix).cloned())
            .or_else(|| self.playback.current_track.clone());
        if let Some(track) = target {
            self.queue_track(track, cx);
        }
    }

    pub fn queue_all_visible(&mut self, cx: &mut Context<Self>) {
        let tracks = self.visible_tracks().to_vec();
        if !tracks.is_empty() {
            self.bridge.send(UiCommand::AddToQueue(tracks));
            cx.notify();
        }
    }

    pub fn remove_from_queue(&mut self, offset: usize, cx: &mut Context<Self>) {
        if offset == 0 {
            self.status_banner = Some(("Cannot remove the currently playing track.".to_string(), false));
        } else {
            self.bridge.send(UiCommand::RemoveFromQueue(offset));
        }
        cx.notify();
    }

    pub fn clear_queue(&mut self, cx: &mut Context<Self>) {
        self.bridge.send(UiCommand::ClearQueue);
        cx.notify();
    }

    pub fn open_artist(&mut self, artist: ArtistSummary, cx: &mut Context<Self>) {
        self.pending_artist_lookup = false;
        let current = self.active_section.clone();
        push_nav_history(&mut self.nav_history, current);
        self.overlay = OverlayKind::None;
        self.input_mode = InputMode::Normal;
        self.last_command_hint = format!("artist {}", artist.name.to_lowercase());
        self.active_section = NavSection::Artist {
            id: artist.id.clone(),
            name: artist.name.clone(),
        };
        self.active_artist_profile = Some(ArtistProfile {
            artist: artist.clone(),
            top_tracks: Vec::new(),
            albums: Vec::new(),
            related_artists: Vec::new(),
        });
        self.artist_loading = true;
        self.artist_album_filter = ArtistAlbumFilter::All;
        self.selected_row = Some(0);
        self.bridge.send(UiCommand::LoadArtistProfile { artist });
        cx.notify();
    }

    pub fn navigate_back(&mut self, cx: &mut Context<Self>) -> bool {
        let prev = self.nav_history.pop().unwrap_or(NavSection::Search);
        match prev {
            NavSection::Artist { id, name } => {
                let seed = ArtistSummary {
                    id: id.clone(),
                    uri: format!("spotify:artist:{id}"),
                    name: name.clone(),
                    image_url: None,
                    genres: Vec::new(),
                    followers: None,
                };
                self.overlay = OverlayKind::None;
                self.input_mode = InputMode::Normal;
                self.active_section = NavSection::Artist { id, name };
                self.active_artist_profile = Some(ArtistProfile {
                    artist: seed.clone(),
                    top_tracks: Vec::new(),
                    albums: Vec::new(),
                    related_artists: Vec::new(),
                });
                self.artist_loading = true;
                self.artist_album_filter = ArtistAlbumFilter::All;
                self.selected_row = Some(0);
                self.bridge.send(UiCommand::LoadArtistProfile { artist: seed });
                cx.notify();
            }
            other => {
                self.select_section(other, cx);
                // Keep Normal mode when returning to Search so the user can browse results right away
                if self.active_section == NavSection::Search {
                    self.input_mode = InputMode::Normal;
                    cx.notify();
                }
            }
        }
        true
    }

    pub fn activate_visible_row(&mut self, index: usize, shuffle: bool, cx: &mut Context<Self>) {
        let tracks = self.visible_tracks();
        if tracks.is_empty() {
            return;
        }
        let ix = index.min(tracks.len() - 1);

        if matches!(self.active_section, NavSection::Queue) {
            let start = self.queue_start_index();
            let abs_ix = (start + ix).min(self.playback.queue.len().saturating_sub(1));
            self.selected_row = Some(0);
            self.bridge.send(UiCommand::PlayTracks {
                tracks: self.playback.queue.clone(),
                start_index: abs_ix,
                context_uri: None,
                shuffle,
            });
            cx.notify();
            return;
        }

        if matches!(self.active_section, NavSection::Search)
            && tracks[ix].uri.starts_with("spotify:playlist:")
        {
            let id = tracks[ix].id.clone();
            let name = tracks[ix]
                .name
                .trim_start_matches("▶ Плейліст: ")
                .trim_start_matches("▶ Playlist: ")
                .to_string();
            self.select_section(NavSection::Playlist { id, name }, cx);
            return;
        }

        let context_uri = match &self.active_section {
            NavSection::Playlist { id, .. } if !id.starts_with("rec:") => {
                Some(format!("spotify:playlist:{id}"))
            }
            NavSection::Album { id, .. } => Some(format!("spotify:album:{id}")),
            _ => None,
        };

        self.bridge.send(UiCommand::PlayTracks {
            tracks: tracks.to_vec(),
            start_index: ix,
            context_uri,
            shuffle,
        });
    }

    pub fn toggle_like_uri(&mut self, uri: &str, cx: &mut Context<Self>) {
        let save = !self.liked_uris.contains(uri);
        if save {
            self.liked_uris.insert(uri.to_string());
        } else {
            self.liked_uris.remove(uri);
        }
        self.bridge.send(UiCommand::ToggleLikeTrack {
            uri: uri.to_string(),
            save,
        });
        cx.notify();
    }

    pub fn trigger_radio_similar(&mut self, count: usize, cx: &mut Context<Self>) {
        let seed = self
            .selected_row
            .and_then(|ix| self.visible_tracks().get(ix).cloned())
            .or_else(|| self.playback.current_track.clone())
            .or_else(|| self.visible_tracks().first().cloned());

        if let Some(track) = seed {
            self.last_command_hint = format!("similar {count}");
            self.status_banner = Some((
                format!("Finding {count} tracks similar to '{}'...", track.name),
                false,
            ));
            self.bridge.send(UiCommand::QueueSimilar { seed: track, count });
            cx.notify();
        }
    }

    pub fn submit_search(&mut self, cx: &mut Context<Self>) {
        let q = self.search_query.trim().to_string();
        if !q.is_empty() {
            self.last_command_hint = format!("search {q}");
            self.is_loading_collection = true;
            self.track_list_scroll = UniformListScrollHandle::new();
            self.selected_row = Some(0);
            self.bridge.send(UiCommand::Search(q));
            cx.notify();
        }
    }

    pub(super) fn move_home_cursor(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.filtered_home_mixes().len();
        if len == 0 {
            return;
        }
        let cur = self.selected_mix_index as isize;
        let next = (cur + delta).clamp(0, len as isize - 1) as usize;
        self.selected_mix_index = next;
        cx.notify();
    }

    pub(super) fn move_cursor(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = if self.active_section == NavSection::PlaylistsOverview {
            self.playlists.len()
        } else {
            self.visible_tracks().len()
        };
        if len == 0 {
            return;
        }
        let cur = self.selected_row.unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, len as isize - 1) as usize;
        self.selected_row = Some(next);
        self.track_list_scroll
            .scroll_to_item(next, ScrollStrategy::Center);
        cx.notify();
    }

    pub fn selected_or_playing_track(&self) -> Option<Track> {
        self.selected_row
            .and_then(|ix| self.visible_tracks().get(ix).cloned())
            .or_else(|| self.playback.current_track.clone())
    }

    pub fn is_owned_playlist(&self, playlist_id: &str) -> bool {
        if playlist_id.starts_with("rec:") {
            return false;
        }
        let Some(pl) = self.playlists.iter().find(|p| p.id == playlist_id) else {
            return false;
        };
        if pl.owner.eq_ignore_ascii_case("You") {
            return true;
        }
        if let Some(ref user) = self.web_api_user {
            return pl.owner.eq_ignore_ascii_case(user);
        }
        false
    }

    pub fn owned_playlists_filtered(&self, query: &str) -> Vec<Playlist> {
        let q = query.trim().to_lowercase();
        let owned: Vec<Playlist> = self
            .playlists
            .iter()
            .filter(|p| self.is_owned_playlist(&p.id))
            .filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q))
            .cloned()
            .collect();
        if !owned.is_empty() || self.web_api_user.is_some() {
            owned
        } else {
            self.playlists
                .iter()
                .filter(|p| !p.id.starts_with("rec:"))
                .filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q))
                .cloned()
                .collect()
        }
    }

    pub fn open_add_to_playlist(&mut self, track: Track, cx: &mut Context<Self>) {
        self.stop_visualizer_engine();
        self.input_mode = InputMode::Normal;
        self.target_track_for_menu = Some(track);
        self.playlist_modal_input.clear();
        self.playlist_modal_cursor = 0;
        self.overlay_cursor = 0;
        self.overlay = OverlayKind::AddToPlaylist;
        cx.notify();
    }

    pub fn open_create_playlist(&mut self, cx: &mut Context<Self>) {
        self.stop_visualizer_engine();
        self.input_mode = InputMode::Normal;
        self.playlist_modal_input.clear();
        self.playlist_modal_cursor = 0;
        self.playlist_create_public = false;
        self.overlay = OverlayKind::CreatePlaylist;
        cx.notify();
    }

    pub fn open_track_context_menu(
        &mut self,
        track: Track,
        row_index: Option<usize>,
        pos: Option<(f32, f32)>,
        cx: &mut Context<Self>,
    ) {
        self.input_mode = InputMode::Normal;
        self.target_track_for_menu = Some(track);
        self.target_track_row_index = row_index;
        self.context_menu_pos = pos;
        self.overlay = OverlayKind::TrackContextMenu;
        cx.notify();
    }

    pub fn remove_selected_from_owned_playlist(&mut self, cx: &mut Context<Self>) {
        let NavSection::Playlist { ref id, .. } = self.active_section else {
            return;
        };
        if !self.is_owned_playlist(id) {
            return;
        }
        let Some(ix) = self.selected_row else {
            return;
        };
        let Some(track) = self.active_playlist_tracks.get(ix).cloned() else {
            return;
        };
        self.bridge.send(UiCommand::RemoveTrackFromPlaylist {
            playlist_id: id.clone(),
            track_uri: track.uri,
            track_name: track.name,
        });
        cx.notify();
    }

    pub fn finish_queue_drag(&mut self, cx: &mut Context<Self>) {
        let Some(from) = self.dragging_queue_row.take() else {
            return;
        };
        let target = self.drag_queue_target.take();
        if let Some(to) = target {
            if from >= 1 && to >= 1 && from != to {
                self.selected_row = Some(to);
                self.bridge.send(UiCommand::MoveQueueItem {
                    from_offset: from,
                    to_offset: to,
                });
            }
        }
        cx.notify();
    }

    pub fn toggle_minimize_to_tray(&mut self, cx: &mut Context<Self>) {
        self.minimize_to_tray = !self.minimize_to_tray;
        self.minimize_to_tray_flag
            .store(self.minimize_to_tray, Ordering::Relaxed);
        cx.notify();
    }

    pub fn remove_feedback_entry(&mut self, target_uri: String, cx: &mut Context<Self>) {
        self.bridge.send(UiCommand::RemoveFeedback { target_uri });
        cx.notify();
    }

    pub fn load_more_search_results(&mut self, cx: &mut Context<Self>) {
        if self.search_loading_more || !self.search_has_more {
            return;
        }
        let q = self.search_query.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.search_loading_more = true;
        self.bridge.send(UiCommand::SearchMore {
            query: q,
            offset: self.search_results.len(),
        });
        cx.notify();
    }

    pub fn reorder_queue_item(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.active_section != NavSection::Queue {
            return;
        }
        let len = self.visible_tracks().len();
        if len < 3 {
            return;
        }
        let Some(ix) = self.selected_row else {
            return;
        };
        if ix == 0 || ix >= len {
            return;
        }
        let target = (ix as isize + delta).clamp(1, len as isize - 1) as usize;
        if target == ix {
            return;
        }
        self.selected_row = Some(target);
        self.track_list_scroll
            .scroll_to_item(target, ScrollStrategy::Center);
        self.bridge.send(UiCommand::MoveQueueItem {
            from_offset: ix,
            to_offset: target,
        });
        cx.notify();
    }

    pub fn toggle_lyrics(&mut self, cx: &mut Context<Self>) {
        if self.active_section == NavSection::Lyrics {
            if !self.navigate_back(cx) {
                self.select_section(NavSection::Home, cx);
            }
        } else {
            let prev = self.active_section.clone();
            push_nav_history(&mut self.nav_history, prev);
            self.select_section(NavSection::Lyrics, cx);
        }
    }

    pub fn toggle_waveform(&mut self, cx: &mut Context<Self>) {
        if self.active_section == NavSection::Waveform {
            if !self.navigate_back(cx) {
                self.select_section(NavSection::Home, cx);
            }
        } else {
            let prev = self.active_section.clone();
            push_nav_history(&mut self.nav_history, prev);
            self.select_section(NavSection::Waveform, cx);
        }
    }

    pub fn set_waveform_recording(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.waveform_recording = enabled;
        self.bridge
            .send(UiCommand::SetWaveformRecording(enabled));
        self.status_banner = Some((
            if enabled {
                "Waveform recording: ON (240 bins cached in SQLite)".to_string()
            } else {
                "Waveform recording: OFF".to_string()
            },
            false,
        ));
        cx.notify();
    }

    pub fn toggle_waveform_recording(&mut self, cx: &mut Context<Self>) {
        self.set_waveform_recording(!self.waveform_recording, cx);
    }

    pub fn request_lyrics_for_current(&mut self, force_refresh: bool, cx: &mut Context<Self>) {
        let Some(track) = self.playback.current_track.clone() else {
            self.active_lyrics = None;
            self.lyrics_loading = false;
            cx.notify();
            return;
        };
        self.lyrics_loading = true;
        self.bridge.send(UiCommand::LoadLyrics {
            track,
            force_refresh,
        });
        cx.notify();
    }

    pub fn adjust_lyrics_offset(&mut self, delta_ms: i32, cx: &mut Context<Self>) {
        self.lyrics_offset_ms = (self.lyrics_offset_ms + delta_ms).clamp(-5_000, 5_000);
        if self.lyrics_auto_scroll {
            self.sync_lyrics_scroll_to_position(cx);
        }
        cx.notify();
    }

    pub fn resume_lyrics_sync(&mut self, cx: &mut Context<Self>) {
        self.lyrics_auto_scroll = true;
        self.lyrics_cursor = None;
        self.last_lyrics_scrolled_idx = None;
        self.sync_lyrics_scroll_to_position(cx);
        cx.notify();
    }

    /// Smoothly glides the synced lyrics list so `slot` lands at the exact vertical center
    /// (360ms cubic ease-out, 60fps while moving, 0% CPU once settled).
    pub(crate) fn animate_lyrics_to_slot(&mut self, slot: usize, cx: &mut Context<Self>) {
        let (start_x, start_y, list_height, max_y) = {
            let state = self.lyrics_scroll.0.borrow();
            let offset = state.base_handle.offset();
            let list_h: f32 = state
                .last_item_size
                .map(|s| f32::from(s.item.height))
                .filter(|&h| h > 1.0)
                .unwrap_or_else(|| f32::from(state.base_handle.bounds().size.height));
            let content_h: f32 = state
                .last_item_size
                .map(|s| f32::from(s.contents.height))
                .filter(|&h| h > 1.0)
                .unwrap_or_else(|| f32::from(state.base_handle.max_offset().height) + list_h);
            (offset.x, f32::from(offset.y), list_h, (content_h - list_h).max(0.0))
        };

        // Before the list has laid out once, snap immediately via GPUI's deferred scroll.
        if list_height <= 1.0 || max_y <= 0.0 {
            self.lyrics_anim_task = None;
            self.lyrics_scroll
                .scroll_to_item_strict(slot, ScrollStrategy::Center);
            return;
        }

        let target_y = compute_lyrics_center_offset_y(slot, LYRICS_ROW_HEIGHT, list_height, max_y);

        if (target_y - start_y).abs() < 0.75 {
            self.lyrics_anim_task = None;
            self.lyrics_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(point(start_x, px(target_y)));
            return;
        }

        // Clear any pending deferred jump so our eased offset owns the scroll position.
        self.lyrics_scroll.0.borrow_mut().deferred_scroll_to_item = None;

        const ANIM_DURATION_SECS: f32 = 0.36;
        let started_at = Instant::now();
        let task = cx.spawn(async move |weak: WeakEntity<SpotiflowApp>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let elapsed = started_at.elapsed().as_secs_f32();
                let t = (elapsed / ANIM_DURATION_SECS).clamp(0.0, 1.0);
                // Smooth cubic ease-out: fast responsive start, gentle deceleration into center
                let ease = 1.0 - (1.0 - t).powi(3);
                let cur_y = start_y + (target_y - start_y) * ease;

                let keep_going = weak
                    .update(cx, |this, cx| {
                        if this.active_section != NavSection::Lyrics {
                            this.lyrics_anim_task = None;
                            return false;
                        }
                        this.lyrics_scroll
                            .0
                            .borrow()
                            .base_handle
                            .set_offset(point(start_x, px(cur_y)));
                        cx.notify();
                        if t >= 1.0 {
                            this.lyrics_anim_task = None;
                            false
                        } else {
                            true
                        }
                    })
                    .unwrap_or(false);

                if !keep_going {
                    break;
                }
            }
        });
        self.lyrics_anim_task = Some(task);
    }

    pub(crate) fn sync_lyrics_scroll_to_position(&mut self, cx: &mut Context<Self>) {
        let Some(ref ly) = self.active_lyrics else {
            return;
        };
        if let LyricsKind::Synced(ref lines) = ly.kind {
            if lines.is_empty() {
                return;
            }
            let idx = crate::lyrics::active_lyric_index(
                lines,
                self.playback.position_ms,
                self.lyrics_offset_ms,
            )
            .unwrap_or(0);
            if self.last_lyrics_scrolled_idx != Some(idx) {
                self.last_lyrics_scrolled_idx = Some(idx);
                self.animate_lyrics_to_slot(idx + LYRICS_SYNCED_PAD_ROWS, cx);
            }
        }
    }

    pub(super) fn move_lyrics_cursor(&mut self, delta: isize, cx: &mut Context<Self>) {
        let (len, is_synced) = match self.active_lyrics.as_ref().map(|l| &l.kind) {
            Some(LyricsKind::Synced(v)) => (v.len(), true),
            Some(LyricsKind::Plain(v)) => (v.len(), false),
            _ => (0, false),
        };
        if len == 0 {
            return;
        }
        let base = self.lyrics_cursor.or_else(|| {
            if let Some(LyricsKind::Synced(ref lines)) =
                self.active_lyrics.as_ref().map(|l| &l.kind)
            {
                crate::lyrics::active_lyric_index(
                    lines,
                    self.playback.position_ms,
                    self.lyrics_offset_ms,
                )
            } else {
                None
            }
        });
        let cur = base.unwrap_or(0) as isize;
        let next = (cur + delta).clamp(0, len as isize - 1) as usize;
        self.lyrics_auto_scroll = false;
        self.lyrics_cursor = Some(next);
        if is_synced {
            self.animate_lyrics_to_slot(next + LYRICS_SYNCED_PAD_ROWS, cx);
        } else {
            self.lyrics_scroll
                .scroll_to_item(next, ScrollStrategy::Center);
        }
        cx.notify();
    }

    pub(super) fn seek_selected_lyric(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.lyrics_cursor else {
            return;
        };
        if let Some(LyricsKind::Synced(ref lines)) = self.active_lyrics.as_ref().map(|l| &l.kind) {
            if let Some(line) = lines.get(ix) {
                let target_ms = line.time_ms;
                self.playback.position_ms = target_ms;
                self.lyrics_auto_scroll = true;
                self.lyrics_cursor = None;
                self.last_lyrics_scrolled_idx = Some(ix);
                self.bridge.send(UiCommand::SeekMs(target_ms));
                self.animate_lyrics_to_slot(ix + LYRICS_SYNCED_PAD_ROWS, cx);
                cx.notify();
            }
        }
    }
}

pub(crate) fn compute_lyrics_center_offset_y(
    slot: usize,
    row_height: f32,
    list_height: f32,
    max_y: f32,
) -> f32 {
    let item_center = (slot as f32 + 0.5) * row_height;
    -(item_center - list_height * 0.5).clamp(0.0, max_y)
}

#[cfg(test)]
mod tests {
    use super::compute_lyrics_center_offset_y;
    use crate::ui::lyrics::{LYRICS_ROW_HEIGHT, LYRICS_SYNCED_PAD_ROWS};

    #[test]
    fn lyrics_center_offset_advances_by_one_row_per_line() {
        let list_h = 600.0;
        let total_slots = 40 + LYRICS_SYNCED_PAD_ROWS * 2;
        let max_y = (total_slots as f32 * LYRICS_ROW_HEIGHT - list_h).max(0.0);

        let y0 = compute_lyrics_center_offset_y(LYRICS_SYNCED_PAD_ROWS, LYRICS_ROW_HEIGHT, list_h, max_y);
        let y1 = compute_lyrics_center_offset_y(LYRICS_SYNCED_PAD_ROWS + 1, LYRICS_ROW_HEIGHT, list_h, max_y);
        let y_last = compute_lyrics_center_offset_y(
            LYRICS_SYNCED_PAD_ROWS + 39,
            LYRICS_ROW_HEIGHT,
            list_h,
            max_y,
        );

        assert!((y0 - (-176.0)).abs() < 0.01);
        assert!((y1 - (y0 - LYRICS_ROW_HEIGHT)).abs() < 0.01);
        assert!(y_last < y1 && y_last >= -max_y);
    }
}
