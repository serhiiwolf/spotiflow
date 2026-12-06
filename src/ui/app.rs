use crate::audio_viz::{VizMode, VizState};
use crate::bridge::CoreBridge;
use crate::models::{
    ConnectionState, CoreEvent, HomeMix, HomeMixFilter, HomeMixSource, NavSection,
    PlaybackSnapshot, Playlist, SpotifyDevice, Track, UiCommand,
};
use crate::ui::components::UI_FONT;
use crate::ui::image_cache::BoundedLruImageCache;
use crate::ui::theme::{load_saved_theme, save_theme_pref, ThemeKind, ThemePalette};
use gpui::{
    div, image_cache, prelude::*, px, AsyncApp, Context, Entity, FocusHandle, KeyDownEvent, Render,
    ScrollStrategy, Task, UniformListScrollHandle, WeakEntity, Window,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Normal,
    Search,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayKind {
    None,
    BrandMenu,
    ThemeMenu,
    DevicesMenu,
    Manual,
    CommandPalette,
    Visualizer,
}

pub struct SpotiflowApp {
    pub bridge: CoreBridge,
    pub focus_handle: FocusHandle,
    pub theme_kind: ThemeKind,
    pub ui_prefs_path: PathBuf,
    pub active_section: NavSection,
    pub overlay: OverlayKind,
    pub input_mode: InputMode,
    pub player_connection: ConnectionState,
    pub web_api_user: Option<String>,
    pub has_client_id: bool,
    pub playback: PlaybackSnapshot,
    pub liked_songs: Vec<Track>,
    pub liked_total: usize,
    pub liked_uris: HashSet<String>,
    pub recent_tracks: Vec<Track>,
    pub top_tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub home_mixes: Vec<HomeMix>,
    pub home_updated_at: Option<i64>,
    pub home_filter: HomeMixFilter,
    pub selected_mix_index: usize,
    pub is_loading_home: bool,
    pub active_playlist_tracks: Vec<Track>,
    pub active_playlist_total: usize,
    pub is_loading_collection: bool,
    pub search_results: Vec<Track>,
    pub search_query: String,
    pub command_input: String,
    pub last_command_hint: String,
    pub selected_row: Option<usize>,
    pub status_banner: Option<(String, bool)>,
    pub track_list_scroll: UniformListScrollHandle,
    pub playlist_scroll: UniformListScrollHandle,
    pub cover_paths: HashMap<String, Arc<Path>>,
    pub requested_covers: HashSet<String>,
    pub cover_image_cache: Entity<BoundedLruImageCache>,
    pub device_name: String,
    pub devices: Vec<SpotifyDevice>,
    pub is_loading_devices: bool,
    pub active_radio_uri: Option<String>,
    pub viz: VizState,
    pub viz_last_mouse_move: Instant,
    pub viz_hud_visible: bool,
    viz_task: Option<Task<()>>,
    pre_mute_volume: f32,
}

impl SpotiflowApp {
    pub fn new(
        bridge: CoreBridge,
        device_name: String,
        ui_prefs_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window);
        let theme_kind = load_saved_theme(&ui_prefs_path);
        let cover_image_cache = BoundedLruImageCache::new(128, cx);

        let event_rx = bridge.events();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            while let Ok(event) = event_rx.recv().await {
                let alive = this
                    .update(cx, |app, cx| {
                        app.handle_core_event(event, cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        Self {
            bridge,
            focus_handle,
            theme_kind,
            ui_prefs_path,
            active_section: NavSection::Home,
            overlay: OverlayKind::None,
            input_mode: InputMode::Normal,
            player_connection: ConnectionState::Disconnected,
            web_api_user: None,
            has_client_id: false,
            playback: PlaybackSnapshot::default(),
            liked_songs: Vec::new(),
            liked_total: 0,
            liked_uris: HashSet::new(),
            recent_tracks: Vec::new(),
            top_tracks: Vec::new(),
            playlists: Vec::new(),
            home_mixes: Vec::new(),
            home_updated_at: None,
            home_filter: HomeMixFilter::All,
            selected_mix_index: 0,
            is_loading_home: true,
            active_playlist_tracks: Vec::new(),
            active_playlist_total: 0,
            is_loading_collection: false,
            search_results: Vec::new(),
            search_query: String::new(),
            command_input: String::new(),
            last_command_hint: "recently".to_string(),
            selected_row: Some(0),
            status_banner: None,
            track_list_scroll: UniformListScrollHandle::new(),
            playlist_scroll: UniformListScrollHandle::new(),
            cover_paths: HashMap::new(),
            requested_covers: HashSet::new(),
            cover_image_cache,
            device_name,
            devices: Vec::new(),
            is_loading_devices: false,
            active_radio_uri: None,
            viz: VizState::new(),
            viz_last_mouse_move: Instant::now(),
            viz_hud_visible: true,
            viz_task: None,
            pre_mute_volume: 0.7,
        }
    }

    pub fn theme(&self) -> ThemePalette {
        self.theme_kind.palette()
    }

    pub fn set_theme(&mut self, kind: ThemeKind, cx: &mut Context<Self>) {
        self.theme_kind = kind;
        save_theme_pref(&self.ui_prefs_path, kind);
        self.last_command_hint = format!("theme {}", kind.slug());
        self.status_banner = None;
        cx.notify();
    }

    pub fn open_search_focus(&mut self, cx: &mut Context<Self>) {
        self.stop_visualizer_engine();
        self.overlay = OverlayKind::None;
        self.active_section = NavSection::Search;
        self.input_mode = InputMode::Search;
        cx.notify();
    }

    pub fn open_command_palette(&mut self, cx: &mut Context<Self>) {
        self.stop_visualizer_engine();
        self.input_mode = InputMode::Normal;
        self.overlay = OverlayKind::CommandPalette;
        self.command_input.clear();
        cx.notify();
    }

    pub fn close_overlays(&mut self, cx: &mut Context<Self>) {
        self.stop_visualizer_engine();
        self.overlay = OverlayKind::None;
        self.input_mode = InputMode::Normal;
        cx.notify();
    }

    pub fn toggle_devices_menu(&mut self, cx: &mut Context<Self>) {
        if self.overlay == OverlayKind::DevicesMenu {
            self.overlay = OverlayKind::None;
        } else {
            self.stop_visualizer_engine();
            self.input_mode = InputMode::Normal;
            self.overlay = OverlayKind::DevicesMenu;
            self.is_loading_devices = true;
            self.last_command_hint = "devices".to_string();
            self.bridge.send(UiCommand::LoadDevices);
        }
        cx.notify();
    }

    pub fn toggle_manual(&mut self, cx: &mut Context<Self>) {
        if self.overlay == OverlayKind::Manual {
            self.overlay = OverlayKind::None;
        } else {
            self.stop_visualizer_engine();
            self.input_mode = InputMode::Normal;
            self.overlay = OverlayKind::Manual;
            self.last_command_hint = "man".to_string();
        }
        cx.notify();
    }

    pub fn play_instant_flow(&mut self, cx: &mut Context<Self>) {
        if !self.home_mixes.is_empty() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as usize)
                .unwrap_or(0);
            let ix = nanos % self.home_mixes.len();
            let mix = self.home_mixes[ix].clone();
            self.active_radio_uri = Some(mix.playlist_uri.clone());
            self.status_banner = Some((format!("Instant Flow: playing '{}'...", mix.title), false));
            self.bridge.send(UiCommand::PlayUri(mix.playlist_uri));
            cx.notify();
        } else if !self.liked_songs.is_empty() {
            self.status_banner = Some(("Instant Flow: shuffling Liked Songs...".to_string(), false));
            self.bridge.send(UiCommand::PlayTracks {
                tracks: self.liked_songs.clone(),
                start_index: 0,
                context_uri: None,
                shuffle: true,
            });
            cx.notify();
        } else {
            self.refresh_home_mixes(cx);
        }
    }

    fn stop_visualizer_engine(&mut self) {
        self.bridge.viz_tap().set_enabled(false);
        self.viz_task = None;
    }

    pub fn open_visualizer(&mut self, cx: &mut Context<Self>) {
        self.input_mode = InputMode::Normal;
        self.overlay = OverlayKind::Visualizer;
        self.viz_last_mouse_move = Instant::now();
        self.viz_hud_visible = true;
        self.last_command_hint = format!("viz {}", self.viz.mode.label().to_lowercase());
        let tap = self.bridge.viz_tap();
        tap.set_enabled(true);

        if self.viz_task.is_none() {
            let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let mut last_tick = Instant::now();
                loop {
                    let frame_start = Instant::now();
                    let dt = (frame_start - last_tick).as_secs_f32();
                    last_tick = frame_start;

                    let (keep_running, idle_paused) = this
                        .update(cx, |app, cx| {
                            if app.overlay != OverlayKind::Visualizer {
                                app.bridge.viz_tap().set_enabled(false);
                                app.viz_task = None;
                                return (false, false);
                            }
                            let hud_was_visible = app.viz_hud_visible;
                            let hud_now_visible =
                                app.viz_last_mouse_move.elapsed() < Duration::from_millis(2200);
                            app.viz_hud_visible = hud_now_visible;

                            let is_idle_silent = !app.playback.is_playing
                                && app.viz.rms < 0.002
                                && app.viz.beat_pulse < 0.01
                                && app.viz.bars.iter().all(|&b| b < 0.005);

                            if is_idle_silent && !hud_now_visible {
                                if hud_was_visible {
                                    cx.notify();
                                }
                                return (true, true);
                            }

                            let tap = app.bridge.viz_tap();
                            app.viz.update(&tap, app.playback.is_playing, dt);
                            cx.notify();
                            (true, false)
                        })
                        .unwrap_or((false, false));
                    if !keep_running {
                        break;
                    }
                    // Adaptive pacing: 100ms when completely paused & HUD hidden,
                    // otherwise ~22ms (~45 FPS) after work finishes so UI events never starve.
                    let sleep_ms = if idle_paused { 100 } else { 22 };
                    cx.background_executor()
                        .timer(Duration::from_millis(sleep_ms))
                        .await;
                }
            });
            self.viz_task = Some(task);
        }
        cx.notify();
    }

    pub fn notify_visualizer_mouse_move(&mut self, cx: &mut Context<Self>) {
        self.viz_last_mouse_move = Instant::now();
        if !self.viz_hud_visible {
            self.viz_hud_visible = true;
            cx.notify();
        }
    }

    pub fn close_visualizer(&mut self, cx: &mut Context<Self>) {
        self.stop_visualizer_engine();
        if self.overlay == OverlayKind::Visualizer {
            self.overlay = OverlayKind::None;
        }
        cx.notify();
    }

    pub fn toggle_visualizer(&mut self, cx: &mut Context<Self>) {
        if self.overlay == OverlayKind::Visualizer {
            self.close_visualizer(cx);
        } else {
            self.open_visualizer(cx);
        }
    }

    fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        if self.playback.volume > 0.005 {
            self.pre_mute_volume = self.playback.volume;
            self.playback.volume = 0.0;
            self.bridge.send(UiCommand::SetVolume(0.0));
        } else {
            let restore = self.pre_mute_volume.clamp(0.1, 1.0);
            self.playback.volume = restore;
            self.bridge.send(UiCommand::SetVolume(restore));
        }
        cx.notify();
    }

    fn handle_core_event(&mut self, event: CoreEvent, cx: &mut Context<Self>) {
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
                self.status_banner = Some((msg, false));
            }
            CoreEvent::ErrorMessage(err) => {
                self.is_loading_collection = false;
                self.is_loading_home = false;
                self.is_loading_devices = false;
                self.status_banner = Some((err, true));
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
                self.viz
                    .set_track(snapshot.current_track.as_ref().map(|t| t.uri.as_str()));
                self.playback = snapshot;
            }
            CoreEvent::PositionTick {
                position_ms,
                duration_ms,
            } => {
                self.playback.position_ms = position_ms;
                if duration_ms > 0 {
                    self.playback.duration_ms = duration_ms;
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
                        self.active_playlist_tracks.extend(tracks);
                        self.active_playlist_total =
                            total.max(self.active_playlist_tracks.len());
                        self.is_loading_collection =
                            self.active_playlist_tracks.len() < self.active_playlist_total;
                    }
                }
            }
            CoreEvent::SearchResultsLoaded { query, tracks } => {
                if query.is_empty() || query == self.search_query.trim() {
                    self.search_results = tracks;
                    self.is_loading_collection = false;
                }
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
            CoreEvent::TrackLikeUpdated { uri, liked } => {
                if liked {
                    self.liked_uris.insert(uri);
                } else {
                    self.liked_uris.remove(&uri);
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
            CoreEvent::SeedRadioReady(mix) => {
                let uri = mix.playlist_uri.clone();
                let title = mix.title.clone();
                self.home_mixes.retain(|m| m.playlist_id != mix.playlist_id);
                self.home_mixes.insert(0, mix);
                self.active_radio_uri = Some(uri.clone());
                self.status_banner = Some((format!("Started Radio: '{title}'"), false));
                self.bridge.send(UiCommand::PlayUri(uri));
            }
        }
        cx.notify();
    }

    pub fn visible_tracks(&self) -> &[Track] {
        match &self.active_section {
            NavSection::LikedSongs => &self.liked_songs,
            NavSection::Recent => &self.recent_tracks,
            NavSection::TopTracks => &self.top_tracks,
            NavSection::Queue => &self.playback.queue,
            NavSection::Playlist { .. } => &self.active_playlist_tracks,
            NavSection::Search => &self.search_results,
            NavSection::Home | NavSection::PlaylistsOverview | NavSection::Settings => &[],
        }
    }

    pub fn filtered_home_mixes(&self) -> Vec<&HomeMix> {
        self.home_mixes
            .iter()
            .filter(|m| match self.home_filter {
                HomeMixFilter::All => true,
                HomeMixFilter::TopSeeds => m.source == HomeMixSource::TopTrack,
                HomeMixFilter::ArtistSeeds => m.source == HomeMixSource::TopArtist,
                HomeMixFilter::RecentSeeds => m.source == HomeMixSource::RecentTrack,
                HomeMixFilter::LikedSeeds => m.source == HomeMixSource::LikedSeed,
            })
            .collect()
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
        self.overlay = OverlayKind::None;
        self.input_mode = match section {
            NavSection::Search => InputMode::Search,
            _ => InputMode::Normal,
        };
        if self.active_section != section {
            self.track_list_scroll = UniformListScrollHandle::new();
            self.selected_row = Some(0);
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
            }
        }
        self.active_section = section;
        cx.notify();
    }

    pub fn activate_visible_row(&mut self, index: usize, shuffle: bool, cx: &mut Context<Self>) {
        let tracks = self.visible_tracks();
        if tracks.is_empty() {
            return;
        }
        let ix = index.min(tracks.len() - 1);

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
            NavSection::Playlist { id, .. } => Some(format!("spotify:playlist:{id}")),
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

    fn execute_colon_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.command_input.trim().trim_start_matches(':').trim().to_string();
        self.overlay = OverlayKind::None;
        if raw.is_empty() {
            cx.notify();
            return;
        }
        self.last_command_hint = raw.clone();

        let (cmd_raw, rest) = match raw.split_once(char::is_whitespace) {
            Some((a, b)) => (a.to_lowercase(), b.trim().to_string()),
            None => (raw.to_lowercase(), String::new()),
        };
        let cmd = normalize_uk_command(&cmd_raw);

        match cmd.as_str() {
            "theme" | "colorscheme" => {
                if let Some(kind) = ThemeKind::from_name(&rest) {
                    self.set_theme(kind, cx);
                } else {
                    self.status_banner = Some((
                        "Themes: gruvbox-dark, gruvbox-light, redbull-suzuka".to_string(),
                        true,
                    ));
                }
            }
            "pl" | "playlist" | "playlists" => {
                if rest.is_empty() {
                    self.select_section(NavSection::PlaylistsOverview, cx);
                } else {
                    let needle = rest.to_lowercase();
                    if let Some(p) = self
                        .playlists
                        .iter()
                        .find(|p| p.name.to_lowercase().contains(&needle))
                        .cloned()
                    {
                        self.select_section(
                            NavSection::Playlist {
                                id: p.id,
                                name: p.name,
                            },
                            cx,
                        );
                    } else {
                        self.status_banner = Some((format!("Playlist '{rest}' not found"), true));
                    }
                }
            }
            "home" => {
                if rest.eq_ignore_ascii_case("refresh") {
                    self.select_section(NavSection::Home, cx);
                    self.refresh_home_mixes(cx);
                    return;
                }
                self.select_section(NavSection::Home, cx);
            }
            "liked" | "fav" => self.select_section(NavSection::LikedSongs, cx),
            "recently" | "recent" => self.select_section(NavSection::Recent, cx),
            "top" | "toptracks" => self.select_section(NavSection::TopTracks, cx),
            "q" | "queue" => self.select_section(NavSection::Queue, cx),
            "settings" | "config" => self.select_section(NavSection::Settings, cx),
            "man" | "help" | "keys" | "shortcuts" => {
                self.toggle_manual(cx);
                return;
            }
            "devices" | "device" | "dev" | "connect" => {
                self.toggle_devices_menu(cx);
                return;
            }
            "s" | "search" => {
                self.active_section = NavSection::Search;
                if rest.is_empty() {
                    self.input_mode = InputMode::Search;
                } else {
                    self.search_query = rest;
                    self.input_mode = InputMode::Normal;
                    self.submit_search(cx);
                }
            }
            "similar" | "radio" => {
                let n = rest.parse::<usize>().unwrap_or(5).clamp(1, 20);
                self.trigger_radio_similar(n, cx);
            }
            "viz" | "visualizer" => {
                let arg = normalize_uk_command(&rest.trim().to_lowercase());
                if arg == "off" || arg == "close" {
                    self.close_visualizer(cx);
                    return;
                }
                if let Some(ms_str) = arg.strip_prefix("sync") {
                    if let Ok(ms) = ms_str.trim().parse::<u32>() {
                        self.bridge.viz_tap().set_sync_delay_ms(ms);
                        self.status_banner = Some((format!("Visualizer sync delay: {ms} ms"), false));
                    }
                    self.open_visualizer(cx);
                    return;
                }
                match arg.as_str() {
                    "1" | "spectrum" => self.viz.mode = VizMode::Spectrum,
                    "2" | "waveform" | "wave" => self.viz.mode = VizMode::Waveform,
                    "3" | "radial" | "circle" => self.viz.mode = VizMode::Radial,
                    "4" | "particles" | "flow" => self.viz.mode = VizMode::Particles,
                    "5" | "plasma" => self.viz.mode = VizMode::Plasma,
                    "6" | "blackhole" | "hole" | "singularity" | "ncs" => {
                        self.viz.mode = VizMode::BlackHole
                    }
                    "7" | "fractal" => self.viz.mode = VizMode::Fractal,
                    "8" | "fluid" | "ink" => self.viz.mode = VizMode::Fluid,
                    "9" | "reaction" | "react" | "grayscott" => self.viz.mode = VizMode::Reaction,
                    _ => {}
                }
                self.open_visualizer(cx);
                return;
            }
            "v" | "vol" | "volume" => {
                if let Some(delta) = rest.strip_prefix('+') {
                    if let Ok(d) = delta.parse::<f32>() {
                        let next = (self.playback.volume + d / 100.0).clamp(0.0, 1.0);
                        self.playback.volume = next;
                        self.bridge.send(UiCommand::SetVolume(next));
                    }
                } else if let Some(delta) = rest.strip_prefix('-') {
                    if let Ok(d) = delta.parse::<f32>() {
                        let next = (self.playback.volume - d / 100.0).clamp(0.0, 1.0);
                        self.playback.volume = next;
                        self.bridge.send(UiCommand::SetVolume(next));
                    }
                } else if let Ok(pct) = rest.parse::<f32>() {
                    let next = (pct / 100.0).clamp(0.0, 1.0);
                    self.playback.volume = next;
                    self.bridge.send(UiCommand::SetVolume(next));
                }
            }
            "player" | "cmdplayer" => match rest.as_str() {
                "stop" => self.bridge.send(UiCommand::StopPlayer),
                _ => self.bridge.send(UiCommand::ConnectPlayer),
            },
            "play" | "pause" => self.bridge.send(UiCommand::TogglePlayPause),
            "n" | "next" => self.bridge.send(UiCommand::NextTrack),
            "prev" | "previous" => self.bridge.send(UiCommand::PrevTrack),
            "shuffle" => {
                let next = !self.playback.shuffle;
                self.playback.shuffle = next;
                self.bridge.send(UiCommand::SetShuffle(next));
            }
            "repeat" => {
                let next = self.playback.repeat_mode.next();
                self.playback.repeat_mode = next;
                self.bridge.send(UiCommand::SetRepeat(next));
            }
            "uri" => {
                if !rest.is_empty() {
                    self.bridge.send(UiCommand::PlayUri(rest));
                }
            }
            "fullscreen" | "fs" => {
                window.toggle_fullscreen();
            }
            "quit" | "exit" => {
                self.bridge.send(UiCommand::Shutdown);
                window.remove_window();
            }
            _ => {
                self.status_banner = Some((format!("Unknown command :{cmd}"), true));
            }
        }
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;

        if ctrl && key.eq_ignore_ascii_case("q") {
            self.bridge.send(UiCommand::Shutdown);
            window.remove_window();
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("k") {
            self.open_search_focus(cx);
            return;
        }
        if key == "f11" {
            window.toggle_fullscreen();
            return;
        }

        // 1. Command Palette mode
        if self.overlay == OverlayKind::CommandPalette {
            if key == "escape" {
                self.close_overlays(cx);
                return;
            }
            if key == "enter" {
                self.execute_colon_command(window, cx);
                return;
            }
            if key == "backspace" {
                self.command_input.pop();
                cx.notify();
                return;
            }
            if ctrl && key.eq_ignore_ascii_case("v") {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.command_input.push_str(&text.replace(['\r', '\n'], ""));
                    cx.notify();
                }
                return;
            }
            if !ctrl && !event.keystroke.modifiers.alt {
                if let Some(ch) = &event.keystroke.key_char {
                    if !ch.chars().any(|c| c.is_control()) {
                        self.command_input.push_str(ch);
                        cx.notify();
                    }
                } else if key == "space" {
                    self.command_input.push(' ');
                    cx.notify();
                }
            }
            return;
        }

        // 1b. Fullscreen Visualizer Overlay mode
        if self.overlay == OverlayKind::Visualizer {
            if key == "escape" {
                self.close_visualizer(cx);
                return;
            }
            if let Some(ch) = &event.keystroke.key_char {
                match ch.as_str() {
                    "v" | "м" => {
                        self.close_visualizer(cx);
                        return;
                    }
                    ":" | "Ж" => {
                        self.open_command_palette(cx);
                        return;
                    }
                    "1" => {
                        self.viz.mode = VizMode::Spectrum;
                        cx.notify();
                        return;
                    }
                    "2" => {
                        self.viz.mode = VizMode::Waveform;
                        cx.notify();
                        return;
                    }
                    "3" => {
                        self.viz.mode = VizMode::Radial;
                        cx.notify();
                        return;
                    }
                    "4" => {
                        self.viz.mode = VizMode::Particles;
                        cx.notify();
                        return;
                    }
                    "5" => {
                        self.viz.mode = VizMode::Plasma;
                        cx.notify();
                        return;
                    }
                    "6" => {
                        self.viz.mode = VizMode::BlackHole;
                        cx.notify();
                        return;
                    }
                    "7" => {
                        self.viz.mode = VizMode::Fractal;
                        cx.notify();
                        return;
                    }
                    "8" => {
                        self.viz.mode = VizMode::Fluid;
                        cx.notify();
                        return;
                    }
                    "9" => {
                        self.viz.mode = VizMode::Reaction;
                        cx.notify();
                        return;
                    }
                    "[" | "h" | "р" => {
                        self.viz.mode = self.viz.mode.prev();
                        cx.notify();
                        return;
                    }
                    "]" | "l" | "д" => {
                        self.viz.mode = self.viz.mode.next();
                        cx.notify();
                        return;
                    }
                    "m" | "ь" => {
                        self.toggle_mute(cx);
                        return;
                    }
                    "n" | "т" | ">" | "Ю" => {
                        self.bridge.send(UiCommand::NextTrack);
                        return;
                    }
                    "p" | "з" | "<" | "Б" => {
                        self.bridge.send(UiCommand::PrevTrack);
                        return;
                    }
                    "+" | "=" => {
                        let next = (self.playback.volume + 0.05).min(1.0);
                        self.playback.volume = next;
                        self.bridge.send(UiCommand::SetVolume(next));
                        cx.notify();
                        return;
                    }
                    "-" => {
                        let next = (self.playback.volume - 0.05).max(0.0);
                        self.playback.volume = next;
                        self.bridge.send(UiCommand::SetVolume(next));
                        cx.notify();
                        return;
                    }
                    _ => {}
                }
            }
            match key {
                "space" => self.bridge.send(UiCommand::TogglePlayPause),
                "left" => {
                    self.viz.mode = self.viz.mode.prev();
                    cx.notify();
                }
                "right" => {
                    self.viz.mode = self.viz.mode.next();
                    cx.notify();
                }
                _ => {}
            }
            return;
        }

        // 2. Search input mode
        if self.input_mode == InputMode::Search {
            if key == "escape" {
                self.input_mode = InputMode::Normal;
                cx.notify();
                return;
            }
            if key == "enter" {
                self.input_mode = InputMode::Normal;
                self.submit_search(cx);
                return;
            }
            if key == "backspace" {
                self.search_query.pop();
                cx.notify();
                return;
            }
            if ctrl && key.eq_ignore_ascii_case("v") {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.search_query.push_str(&text.replace(['\r', '\n'], ""));
                    cx.notify();
                }
                return;
            }
            if !ctrl && !event.keystroke.modifiers.alt {
                if let Some(ch) = &event.keystroke.key_char {
                    if ch == ":" && self.search_query.is_empty() {
                        self.open_command_palette(cx);
                        return;
                    }
                    if !ch.chars().any(|c| c.is_control()) {
                        self.search_query.push_str(ch);
                        cx.notify();
                    }
                } else if key == "space" {
                    self.search_query.push(' ');
                    cx.notify();
                }
            }
            return;
        }

        // Close modal/dropdown overlays cleanly on Esc or their toggle keys
        if self.overlay == OverlayKind::Manual {
            if key == "escape"
                || event.keystroke.key_char.as_deref() == Some("?")
            {
                self.overlay = OverlayKind::None;
                cx.notify();
            }
            return;
        }
        if self.overlay == OverlayKind::DevicesMenu {
            if key == "escape"
                || matches!(event.keystroke.key_char.as_deref(), Some("d" | "в"))
            {
                self.overlay = OverlayKind::None;
                cx.notify();
                return;
            }
        }

        // Close theme/brand menu on Esc, or exit fullscreen if active
        if key == "escape" {
            if self.overlay != OverlayKind::None {
                self.overlay = OverlayKind::None;
                cx.notify();
                return;
            }
            if window.is_fullscreen() {
                window.toggle_fullscreen();
                return;
            }
        }

        // 3. NORMAL TUI-hybrid mode (`SpotitUI` + Figma shortcuts, supporting both EN and UK keyboard layouts)
        if let Some(ch) = &event.keystroke.key_char {
            match ch.as_str() {
                ":" | "Ж" => {
                    self.open_command_palette(cx);
                    return;
                }
                "?" => {
                    self.toggle_manual(cx);
                    return;
                }
                "d" | "в" => {
                    self.toggle_devices_menu(cx);
                    return;
                }
                "m" | "ь" => {
                    self.toggle_mute(cx);
                    return;
                }
                "/" => {
                    self.open_search_focus(cx);
                    return;
                }
                "1" => {
                    self.select_section(NavSection::Home, cx);
                    return;
                }
                "2" => {
                    self.select_section(NavSection::LikedSongs, cx);
                    return;
                }
                "3" => {
                    self.select_section(NavSection::PlaylistsOverview, cx);
                    return;
                }
                "h" | "р" if self.active_section == NavSection::Home => {
                    self.move_home_cursor(-1, cx);
                    return;
                }
                "l" | "д" if self.active_section == NavSection::Home => {
                    self.move_home_cursor(1, cx);
                    return;
                }
                "j" | "о" => {
                    if self.active_section == NavSection::Home {
                        self.move_home_cursor(4, cx);
                    } else {
                        self.move_cursor(1, cx);
                    }
                    return;
                }
                "k" | "л" => {
                    if self.active_section == NavSection::Home {
                        self.move_home_cursor(-4, cx);
                    } else {
                        self.move_cursor(-1, cx);
                    }
                    return;
                }
                "v" | "м" => {
                    self.toggle_visualizer(cx);
                    return;
                }
                "s" | "і" => {
                    let next = !self.playback.shuffle;
                    self.playback.shuffle = next;
                    self.bridge.send(UiCommand::SetShuffle(next));
                    cx.notify();
                    return;
                }
                "r" | "к" => {
                    let next = self.playback.repeat_mode.next();
                    self.playback.repeat_mode = next;
                    self.bridge.send(UiCommand::SetRepeat(next));
                    cx.notify();
                    return;
                }
                "R" | "К" => {
                    if self.active_section == NavSection::Home {
                        self.refresh_home_mixes(cx);
                    } else {
                        self.trigger_radio_similar(5, cx);
                    }
                    return;
                }
                "n" | "т" | ">" | "Ю" => {
                    self.bridge.send(UiCommand::NextTrack);
                    return;
                }
                "p" | "з" | "<" | "Б" => {
                    self.bridge.send(UiCommand::PrevTrack);
                    return;
                }
                "+" | "=" => {
                    let next = (self.playback.volume + 0.05).min(1.0);
                    self.playback.volume = next;
                    self.bridge.send(UiCommand::SetVolume(next));
                    cx.notify();
                    return;
                }
                "-" => {
                    let next = (self.playback.volume - 0.05).max(0.0);
                    self.playback.volume = next;
                    self.bridge.send(UiCommand::SetVolume(next));
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }

        match key {
            "space" => self.bridge.send(UiCommand::TogglePlayPause),
            "left" if self.active_section == NavSection::Home => self.move_home_cursor(-1, cx),
            "right" if self.active_section == NavSection::Home => self.move_home_cursor(1, cx),
            "down" => {
                if self.active_section == NavSection::Home {
                    self.move_home_cursor(4, cx);
                } else {
                    self.move_cursor(1, cx);
                }
            }
            "up" => {
                if self.active_section == NavSection::Home {
                    self.move_home_cursor(-4, cx);
                } else {
                    self.move_cursor(-1, cx);
                }
            }
            "enter" => {
                if self.active_section == NavSection::Home {
                    let play_now = event.keystroke.modifiers.shift;
                    self.activate_home_mix(self.selected_mix_index, play_now, cx);
                } else if let Some(ix) = self.selected_row {
                    self.activate_visible_row(ix, false, cx);
                }
            }
            _ => {}
        }
    }

    fn move_home_cursor(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.filtered_home_mixes().len();
        if len == 0 {
            return;
        }
        let cur = self.selected_mix_index as isize;
        let next = (cur + delta).clamp(0, len as isize - 1) as usize;
        self.selected_mix_index = next;
        cx.notify();
    }

    fn move_cursor(&mut self, delta: isize, cx: &mut Context<Self>) {
        let len = self.visible_tracks().len();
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
}

/// Maps Ukrainian QWERTY keystrokes typed in `:` Command Palette back to ASCII command names
/// (e.g. `:рщьу` -> `home`, `:кусутедн` -> `recently`, `:ещз` -> `top`).
fn normalize_uk_command(cmd: &str) -> String {
    if cmd.is_ascii() {
        return cmd.to_string();
    }
    cmd.chars()
        .map(|c| match c {
            'й' => 'q',
            'ц' => 'w',
            'у' => 'e',
            'к' => 'r',
            'е' => 't',
            'н' => 'y',
            'г' => 'u',
            'ш' => 'i',
            'щ' => 'o',
            'з' => 'p',
            'ф' => 'a',
            'і' => 's',
            'в' => 'd',
            'а' => 'f',
            'п' => 'g',
            'р' => 'h',
            'о' => 'j',
            'л' => 'k',
            'д' => 'l',
            'я' => 'z',
            'ч' => 'x',
            'с' => 'c',
            'м' => 'v',
            'и' => 'b',
            'т' => 'n',
            'ь' => 'm',
            other => other,
        })
        .collect()
}

impl Render for SpotiflowApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let is_fullscreen = window.is_fullscreen();
        let is_maximized = window.is_maximized() || is_fullscreen;

        let mut root = div()
            .id("spotiflow-root")
            .on_key_down(cx.listener(Self::handle_key_down))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .font_family(UI_FONT)
            .bg(theme.surface_canvas)
            .text_color(theme.text_primary);

        if !is_maximized {
            root = root.border_1().border_color(theme.border_default);
        }

        if self.overlay == OverlayKind::Visualizer {
            // Fast path: skip building/laying out the hidden TopBar, Sidebar, Content & BottomBar
            // while the opaque fullscreen Visualizer is open (~70% less GPUI CPU per frame!).
            return image_cache(self.cover_image_cache.clone()).size_full().child(
                root.child(
                    div()
                        .id("spotiflow-viz-focus")
                        .track_focus(&self.focus_handle)
                        .relative()
                        .size_full()
                        .child(self.render_visualizer_overlay(is_fullscreen, cx)),
                ),
            );
        }

        let overlay = self.render_overlay(is_fullscreen, cx);

        image_cache(self.cover_image_cache.clone()).size_full().child(
            root.child(self.render_topbar(is_maximized, cx))
                .child(
                    // Keep `.track_focus` strictly on the middle content workspace so it never
                    // calls `window.prevent_default()` on Win32 non-client events (HTCAPTION,
                    // HTMAXBUTTON, HTMINBUTTON, HTCLOSE, HTTOP) in the top or bottom bars.
                    div()
                        .id("spotiflow-workspace")
                        .track_focus(&self.focus_handle)
                        .flex()
                        .flex_1()
                        .min_h(px(0.0))
                        .overflow_hidden()
                        .child(self.render_sidebar(cx))
                        .child(self.render_content(cx)),
                )
                .child(self.render_bottom_chrome(is_maximized, cx))
                .children(overlay),
        )
    }
}
