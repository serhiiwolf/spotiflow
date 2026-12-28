mod commands;
mod events;
mod input;
mod navigation;

pub use input::format_with_cursor;

use crate::audio_viz::{VizMode, VizState};
use crate::bridge::CoreBridge;
use crate::media_controls::OsMediaControls;
use crate::models::{
    ArtistAlbumFilter, ArtistProfile, ArtistSummary, AudioOutputDevice, ConnectionState,
    FeedbackEntry, GenreCluster, HomeMix, HomeMixFilter, MusicalKey, NavSection, PlaybackSnapshot,
    Playlist, SpotifyDevice, TasteSummary, Track, TrackLyrics, UiCommand,
};
use crate::tray::{SystemTray, TrayCommand};
use crate::ui::components::UI_FONT;
use crate::ui::image_cache::BoundedLruImageCache;
use crate::ui::theme::{
    load_ui_prefs, save_ui_prefs, SavedUiPrefs, ThemeKind, ThemePalette,
};
use crate::viz_sims::{FluidSnapshot, ReactionSnapshot, VizQuality};
use gpui::{
    div, image_cache, prelude::*, px, AsyncApp, Bounds, Context, Entity, FocusHandle, MouseButton,
    Pixels, Render, Task, UniformListScrollHandle, WeakEntity, Window,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Normal,
    Search,
    ClientId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayKind {
    None,
    BrandMenu,
    ThemeMenu,
    DevicesMenu,
    Manual,
    CommandPalette,
    AddToPlaylist,
    CreatePlaylist,
    TrackContextMenu,
    Visualizer,
}

pub struct HomeShelfSections<'a> {
    pub featured: Option<&'a HomeMix>,
    pub for_you: Vec<&'a HomeMix>,
    pub moods: Vec<&'a HomeMix>,
    pub top: Vec<&'a HomeMix>,
    pub artists: Vec<&'a HomeMix>,
    pub recent: Vec<&'a HomeMix>,
}

impl<'a> HomeShelfSections<'a> {
    pub fn ordered_shelf_cards(&self) -> Vec<&'a HomeMix> {
        let mut out = Vec::with_capacity(
            self.for_you.len()
                + self.moods.len()
                + self.top.len()
                + self.artists.len()
                + self.recent.len(),
        );
        out.extend(self.for_you.iter().copied());
        out.extend(self.moods.iter().copied());
        out.extend(self.top.iter().copied());
        out.extend(self.artists.iter().copied());
        out.extend(self.recent.iter().copied());
        out
    }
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
    pub search_artists: Vec<ArtistSummary>,
    pub search_has_more: bool,
    pub search_loading_more: bool,
    pub active_artist_profile: Option<ArtistProfile>,
    pub artist_loading: bool,
    pub artist_album_filter: ArtistAlbumFilter,
    pub active_album_tracks: Vec<Track>,
    pub album_loading: bool,
    pub pending_artist_lookup: bool,
    pub client_id_input: String,
    pub client_id_cursor: usize,
    pub nav_history: Vec<NavSection>,
    pub search_query: String,
    pub search_cursor: usize,
    pub command_input: String,
    pub command_cursor: usize,
    pub command_history: Vec<String>,
    pub command_history_index: Option<usize>,
    pub command_history_draft: String,
    pub playlist_modal_input: String,
    pub playlist_modal_cursor: usize,
    pub playlist_create_public: bool,
    pub target_track_for_menu: Option<Track>,
    pub target_track_row_index: Option<usize>,
    pub context_menu_pos: Option<(f32, f32)>,
    pub dragging_queue_row: Option<usize>,
    pub drag_queue_target: Option<usize>,
    pub confirm_delete_playlist_id: Option<String>,
    pub last_command_hint: String,
    pub selected_row: Option<usize>,
    pub status_banner: Option<(String, bool)>,
    pub track_list_scroll: UniformListScrollHandle,
    pub playlist_scroll: UniformListScrollHandle,
    pub active_lyrics: Option<TrackLyrics>,
    pub lyrics_loading: bool,
    pub lyrics_offset_ms: i32,
    pub lyrics_auto_scroll: bool,
    pub lyrics_cursor: Option<usize>,
    pub lyrics_scroll: UniformListScrollHandle,
    pub last_lyrics_scrolled_idx: Option<usize>,
    pub(super) lyrics_anim_task: Option<Task<()>>,
    pub active_waveform_uri: Option<String>,
    pub active_waveform_bins: [u8; 240],
    pub waveform_recording: bool,
    pub waveform_hover_ratio: Option<f32>,
    pub waveform_scrubbing: Option<f32>,
    pub waveform_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub scrubbing_seek: Option<f32>,
    pub hover_seek_ratio: Option<f32>,
    pub dragging_volume: bool,
    pub hover_volume: bool,
    pub seek_bar_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub volume_bar_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub cover_paths: HashMap<String, Arc<Path>>,
    pub requested_covers: HashSet<String>,
    pub cover_image_cache: Entity<BoundedLruImageCache>,
    pub device_name: String,
    pub devices: Vec<SpotifyDevice>,
    pub is_loading_devices: bool,
    pub audio_outputs: Vec<AudioOutputDevice>,
    pub selected_audio_output: Option<String>,
    pub active_audio_output: Option<String>,
    pub active_radio_uri: Option<String>,
    pub autoplay_enabled: bool,
    pub autoplay_uris: HashSet<String>,
    pub disliked_uris: HashSet<String>,
    pub muted_artists: Vec<String>,
    pub feedback_entries: Vec<FeedbackEntry>,
    pub can_undo_feedback: bool,
    pub live_audio_vibe: Option<(u16, f32)>,
    pub track_bpms: HashMap<String, u16>,
    pub track_keys: HashMap<String, MusicalKey>,
    pub hovered_key_slot: Option<gpui::SharedString>,
    pub artist_genres: HashMap<String, GenreCluster>,
    pub taste_summary: Option<TasteSummary>,
    pub overlay_cursor: usize,
    pub viz: VizState,
    pub viz_fluid_snap: RefCell<Arc<FluidSnapshot>>,
    pub viz_reaction_snap: RefCell<Arc<ReactionSnapshot>>,
    pub viz_last_mouse_move: Instant,
    pub viz_hud_visible: bool,
    viz_task: Option<Task<()>>,
    pre_mute_volume: f32,
    last_saved_prefs: SavedUiPrefs,
    prefs_tx: mpsc::Sender<(PathBuf, SavedUiPrefs)>,
    media_controls: Option<OsMediaControls>,
    pub minimize_to_tray: bool,
    minimize_to_tray_flag: Arc<AtomicBool>,
    force_quit_flag: Arc<AtomicBool>,
    system_tray: Option<SystemTray>,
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
        let saved_prefs = load_ui_prefs(&ui_prefs_path);
        let theme_kind = saved_prefs.theme;
        let selected_audio_output = saved_prefs
            .audio_output_device
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let cover_image_cache = BoundedLruImageCache::new(128, cx);

        let mut playback = PlaybackSnapshot::default();
        playback.volume = saved_prefs.volume.clamp(0.0, 1.0);
        playback.shuffle = saved_prefs.shuffle;
        playback.repeat_mode = saved_prefs.repeat_mode_enum();
        let pre_mute_volume = if playback.volume > 0.05 {
            playback.volume
        } else {
            0.78
        };

        let mut viz = VizState::new();
        viz.mode = VizMode::from_index(saved_prefs.viz_mode_index);
        viz.set_quality(if saved_prefs.viz_extra_quality {
            VizQuality::Extra
        } else {
            VizQuality::Normal
        });
        bridge
            .viz_tap()
            .set_sync_delay_ms(saved_prefs.viz_sync_delay_ms);
        let waveform_recording = saved_prefs.waveform_recording;
        bridge.viz_tap().set_waveform_recording(waveform_recording);
        bridge.send(UiCommand::SetVolume(playback.volume));
        bridge.send(UiCommand::SetShuffle(playback.shuffle));
        bridge.send(UiCommand::SetRepeat(playback.repeat_mode));
        bridge.send(UiCommand::SetAutoplay(saved_prefs.autoplay_enabled));
        let autoplay_enabled = saved_prefs.autoplay_enabled;
        let minimize_to_tray = saved_prefs.minimize_to_tray;
        let minimize_to_tray_flag = Arc::new(AtomicBool::new(minimize_to_tray));
        let force_quit_flag = Arc::new(AtomicBool::new(false));

        let (tray_tx, tray_rx) = async_channel::bounded::<TrayCommand>(8);
        let system_tray = SystemTray::spawn(window, bridge.clone(), tray_tx);

        {
            let min_flag = minimize_to_tray_flag.clone();
            let quit_flag = force_quit_flag.clone();
            window.on_window_should_close(cx, move |window, _cx| {
                if !quit_flag.load(Ordering::Relaxed) && min_flag.load(Ordering::Relaxed) {
                    if let Some(hwnd) = crate::tray::extract_hwnd(window) {
                        crate::tray::hide_window_to_tray(hwnd);
                        return false;
                    }
                }
                true
            });
        }

        {
            let quit_flag = force_quit_flag.clone();
            let quit_bridge = bridge.clone();
            cx.spawn(async move |_this: WeakEntity<Self>, cx: &mut AsyncApp| {
                if let Ok(cmd) = tray_rx.recv().await {
                    match cmd {
                        TrayCommand::Quit => {
                            quit_flag.store(true, Ordering::Relaxed);
                            quit_bridge.send(UiCommand::Shutdown);
                            let _ = cx.update(|app| app.quit());
                        }
                    }
                }
            })
            .detach();
        }

        let (prefs_tx, prefs_rx) = mpsc::channel::<(PathBuf, SavedUiPrefs)>();
        let _ = std::thread::Builder::new()
            .name("spotiflow-prefs-writer".to_string())
            .spawn(move || {
                const DEBOUNCE: Duration = Duration::from_millis(250);
                while let Ok(mut pending) = prefs_rx.recv() {
                    loop {
                        match prefs_rx.recv_timeout(DEBOUNCE) {
                            Ok(newer) => pending = newer,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                save_ui_prefs(&pending.0, &pending.1);
                                break;
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => {
                                save_ui_prefs(&pending.0, &pending.1);
                                return;
                            }
                        }
                    }
                }
            });

        let media_controls = OsMediaControls::attach(window, bridge.clone());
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
            playback,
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
            search_artists: Vec::new(),
            search_has_more: false,
            search_loading_more: false,
            active_artist_profile: None,
            artist_loading: false,
            artist_album_filter: ArtistAlbumFilter::All,
            active_album_tracks: Vec::new(),
            album_loading: false,
            pending_artist_lookup: false,
            client_id_input: String::new(),
            client_id_cursor: 0,
            nav_history: Vec::new(),
            search_query: String::new(),
            search_cursor: 0,
            command_input: String::new(),
            command_cursor: 0,
            command_history: Vec::new(),
            command_history_index: None,
            command_history_draft: String::new(),
            playlist_modal_input: String::new(),
            playlist_modal_cursor: 0,
            playlist_create_public: false,
            target_track_for_menu: None,
            target_track_row_index: None,
            context_menu_pos: None,
            dragging_queue_row: None,
            drag_queue_target: None,
            confirm_delete_playlist_id: None,
            last_command_hint: "recently".to_string(),
            selected_row: Some(0),
            status_banner: None,
            track_list_scroll: UniformListScrollHandle::new(),
            playlist_scroll: UniformListScrollHandle::new(),
            active_lyrics: None,
            lyrics_loading: false,
            lyrics_offset_ms: 0,
            lyrics_auto_scroll: true,
            lyrics_cursor: None,
            lyrics_scroll: UniformListScrollHandle::new(),
            last_lyrics_scrolled_idx: None,
            lyrics_anim_task: None,
            active_waveform_uri: None,
            active_waveform_bins: [0; 240],
            waveform_recording,
            waveform_hover_ratio: None,
            waveform_scrubbing: None,
            waveform_bounds: Rc::new(Cell::new(Bounds::default())),
            scrubbing_seek: None,
            hover_seek_ratio: None,
            dragging_volume: false,
            hover_volume: false,
            seek_bar_bounds: Rc::new(Cell::new(Bounds::default())),
            volume_bar_bounds: Rc::new(Cell::new(Bounds::default())),
            cover_paths: HashMap::new(),
            requested_covers: HashSet::new(),
            cover_image_cache,
            device_name,
            devices: Vec::new(),
            is_loading_devices: false,
            audio_outputs: Vec::new(),
            selected_audio_output,
            active_audio_output: None,
            active_radio_uri: None,
            autoplay_enabled,
            autoplay_uris: HashSet::new(),
            disliked_uris: HashSet::new(),
            muted_artists: Vec::new(),
            feedback_entries: Vec::new(),
            can_undo_feedback: false,
            live_audio_vibe: None,
            track_bpms: HashMap::new(),
            track_keys: HashMap::new(),
            hovered_key_slot: None,
            artist_genres: HashMap::new(),
            taste_summary: None,
            overlay_cursor: 0,
            viz,
            viz_fluid_snap: RefCell::new(Arc::new(FluidSnapshot::empty())),
            viz_reaction_snap: RefCell::new(Arc::new(ReactionSnapshot::empty())),
            viz_last_mouse_move: Instant::now(),
            viz_hud_visible: true,
            viz_task: None,
            pre_mute_volume,
            last_saved_prefs: saved_prefs,
            prefs_tx,
            media_controls,
            minimize_to_tray,
            minimize_to_tray_flag,
            force_quit_flag,
            system_tray,
        }
    }

    fn sync_prefs_if_changed(&mut self, window: &Window) {
        let is_maximized = window.is_maximized();
        let bounds = window.bounds().size;
        let (win_w, win_h) = if is_maximized || window.is_fullscreen() {
            (
                self.last_saved_prefs.window_width,
                self.last_saved_prefs.window_height,
            )
        } else {
            let w: f32 = bounds.width.into();
            let h: f32 = bounds.height.into();
            (w.round().clamp(780.0, 3840.0), h.round().clamp(500.0, 2160.0))
        };

        let quantized_vol = (self.playback.volume.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        let next = SavedUiPrefs {
            theme: self.theme_kind,
            audio_output_device: self.selected_audio_output.clone(),
            volume: quantized_vol,
            shuffle: self.playback.shuffle,
            repeat_mode: SavedUiPrefs::repeat_slug(self.playback.repeat_mode),
            autoplay_enabled: self.autoplay_enabled,
            viz_mode_index: self.viz.mode.index(),
            viz_extra_quality: self.viz.quality == VizQuality::Extra,
            viz_sync_delay_ms: self.bridge.viz_tap().sync_delay_ms(),
            window_width: win_w,
            window_height: win_h,
            window_maximized: is_maximized,
            minimize_to_tray: self.minimize_to_tray,
            waveform_recording: self.waveform_recording,
        };

        if next != self.last_saved_prefs {
            let path = self.ui_prefs_path.clone();
            let to_save = next.clone();
            self.last_saved_prefs = next;
            let _ = self.prefs_tx.send((path, to_save));
        }
    }

    pub fn theme(&self) -> ThemePalette {
        self.theme_kind.palette()
    }

    pub fn set_theme(&mut self, kind: ThemeKind, cx: &mut Context<Self>) {
        self.theme_kind = kind;
        self.last_command_hint = format!("theme {}", kind.slug());
        self.status_banner = None;
        cx.notify();
    }

    pub fn set_audio_output(&mut self, device: Option<String>, cx: &mut Context<Self>) {
        self.selected_audio_output = device.clone();
        self.bridge.send(UiCommand::SetAudioOutput(device.clone()));
        self.last_command_hint = match device {
            Some(ref name) => format!("audio {name}"),
            None => "audio default".to_string(),
        };
        cx.notify();
    }

    pub fn open_search_focus(&mut self, cx: &mut Context<Self>) {
        self.stop_visualizer_engine();
        self.overlay = OverlayKind::None;
        self.active_section = NavSection::Search;
        self.input_mode = InputMode::Search;
        self.search_cursor = self.search_query.len();
        cx.notify();
    }

    pub fn open_command_palette(&mut self, cx: &mut Context<Self>) {
        self.stop_visualizer_engine();
        self.input_mode = InputMode::Normal;
        self.overlay = OverlayKind::CommandPalette;
        self.command_input.clear();
        self.command_cursor = 0;
        self.command_history_index = None;
        self.command_history_draft.clear();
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
            self.overlay_cursor = 0;
            self.is_loading_devices = true;
            self.last_command_hint = "devices".to_string();
            self.bridge.send(UiCommand::LoadDevices);
        }
        cx.notify();
    }

    pub fn toggle_theme_menu(&mut self, cx: &mut Context<Self>) {
        if self.overlay == OverlayKind::ThemeMenu {
            self.overlay = OverlayKind::None;
        } else {
            self.stop_visualizer_engine();
            self.input_mode = InputMode::Normal;
            self.overlay = OverlayKind::ThemeMenu;
            self.overlay_cursor = ThemeKind::ALL
                .iter()
                .position(|&k| k == self.theme_kind)
                .unwrap_or(0);
            self.last_command_hint = "theme".to_string();
        }
        cx.notify();
    }

    pub fn cycle_theme(&mut self, cx: &mut Context<Self>) {
        let cur = ThemeKind::ALL
            .iter()
            .position(|&k| k == self.theme_kind)
            .unwrap_or(0);
        let next = ThemeKind::ALL[(cur + 1) % ThemeKind::ALL.len()];
        self.set_theme(next, cx);
    }

    pub fn toggle_brand_menu(&mut self, cx: &mut Context<Self>) {
        if self.overlay == OverlayKind::BrandMenu {
            self.overlay = OverlayKind::None;
        } else {
            self.stop_visualizer_engine();
            self.input_mode = InputMode::Normal;
            self.overlay = OverlayKind::BrandMenu;
            self.overlay_cursor = if self.active_section == NavSection::TopTracks {
                1
            } else {
                0
            };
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

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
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

    pub fn set_muted(&mut self, mute: bool, cx: &mut Context<Self>) {
        if mute {
            if self.playback.volume > 0.005 {
                self.pre_mute_volume = self.playback.volume;
            }
            self.playback.volume = 0.0;
            self.bridge.send(UiCommand::SetVolume(0.0));
        } else if self.playback.volume <= 0.005 {
            let restore = self.pre_mute_volume.clamp(0.1, 1.0);
            self.playback.volume = restore;
            self.bridge.send(UiCommand::SetVolume(restore));
        }
        cx.notify();
    }

    pub fn seek_relative_ms(&mut self, delta_ms: i64, cx: &mut Context<Self>) {
        let dur = self.playback.duration_ms as i64;
        if dur <= 0 {
            return;
        }
        let target = (self.playback.position_ms as i64 + delta_ms).clamp(0, dur) as u32;
        self.playback.position_ms = target;
        self.bridge.send(UiCommand::SeekMs(target));
        cx.notify();
    }

    pub fn seek_to_ms(&mut self, target_ms: u32, cx: &mut Context<Self>) {
        let dur = self.playback.duration_ms;
        let target = if dur > 0 { target_ms.min(dur) } else { target_ms };
        self.playback.position_ms = target;
        self.bridge.send(UiCommand::SeekMs(target));
        cx.notify();
    }

    pub fn target_track_for_action(&self) -> Option<Track> {
        if self.overlay == OverlayKind::Visualizer
            || self.active_section == NavSection::Home
            || self.active_section == NavSection::PlaylistsOverview
            || self.active_section == NavSection::Settings
        {
            self.playback.current_track.clone()
        } else {
            self.selected_row
                .and_then(|ix| self.visible_tracks().get(ix).cloned())
                .or_else(|| self.playback.current_track.clone())
        }
    }

    pub fn dislike_track(&mut self, track: Track, cx: &mut Context<Self>) {
        self.disliked_uris.insert(track.uri.clone());
        self.autoplay_uris.remove(&track.uri);
        let prev_len = self.active_playlist_tracks.len();
        self.active_playlist_tracks.retain(|t| t.uri != track.uri);
        let removed = prev_len.saturating_sub(self.active_playlist_tracks.len());
        if removed > 0 {
            self.active_playlist_total = self.active_playlist_total.saturating_sub(removed);
        }
        let len = self.visible_tracks().len();
        if let Some(ix) = self.selected_row {
            self.selected_row = if len == 0 {
                None
            } else {
                Some(ix.min(len - 1))
            };
        }
        self.bridge.send(UiCommand::DislikeTrack(track));
        cx.notify();
    }

    pub fn dislike_active_track(&mut self, cx: &mut Context<Self>) {
        if let Some(track) = self.target_track_for_action() {
            self.dislike_track(track, cx);
        } else {
            self.status_banner = Some(("No track selected or playing.".to_string(), true));
            cx.notify();
        }
    }

    pub fn like_active_track(&mut self, explicit: Option<bool>, cx: &mut Context<Self>) {
        let target_track = if self.overlay == OverlayKind::Visualizer
            || self.active_section == NavSection::Home
            || self.active_section == NavSection::PlaylistsOverview
            || self.active_section == NavSection::Settings
        {
            self.playback.current_track.clone()
        } else {
            self.selected_row
                .and_then(|ix| self.visible_tracks().get(ix).cloned())
                .or_else(|| self.playback.current_track.clone())
        };

        if let Some(track) = target_track {
            let save = explicit.unwrap_or_else(|| !self.liked_uris.contains(&track.uri));
            if save {
                self.liked_uris.insert(track.uri.clone());
                self.status_banner = Some((format!("Liked '{}'", track.name), false));
            } else {
                self.liked_uris.remove(&track.uri);
                self.status_banner = Some((format!("Removed '{}' from Liked Songs", track.name), false));
            }
            self.bridge.send(UiCommand::ToggleLikeTrack {
                uri: track.uri,
                save,
            });
            cx.notify();
        }
    }

    pub fn trigger_seed_radio_current(&mut self, cx: &mut Context<Self>) {
        let seed = self
            .playback
            .current_track
            .clone()
            .or_else(|| {
                self.selected_row
                    .and_then(|ix| self.visible_tracks().get(ix).cloned())
            });
        if let Some(track) = seed {
            self.last_command_hint = "seed".to_string();
            self.status_banner = Some((
                format!("Generating radio from '{}'...", track.name),
                false,
            ));
            self.bridge.send(UiCommand::SeedRadioFromTrack(track));
            cx.notify();
        } else {
            self.status_banner = Some(("No track playing or selected to seed radio".to_string(), true));
            cx.notify();
        }
    }

    pub fn cycle_home_filter(&mut self, forward: bool, cx: &mut Context<Self>) {
        const ALL: [HomeMixFilter; 7] = [
            HomeMixFilter::All,
            HomeMixFilter::ForYou,
            HomeMixFilter::Moods,
            HomeMixFilter::TopSeeds,
            HomeMixFilter::ArtistSeeds,
            HomeMixFilter::RecentSeeds,
            HomeMixFilter::LikedSeeds,
        ];
        let cur = ALL.iter().position(|&f| f == self.home_filter).unwrap_or(0);
        let next = if forward {
            (cur + 1) % ALL.len()
        } else {
            (cur + ALL.len() - 1) % ALL.len()
        };
        self.home_filter = ALL[next];
        self.selected_mix_index = 0;
        cx.notify();
    }

    pub fn toggle_viz_quality(&mut self, cx: &mut Context<Self>) {
        let next = match self.viz.quality {
            VizQuality::Normal => VizQuality::Extra,
            VizQuality::Extra => VizQuality::Normal,
        };
        self.set_viz_quality(next, cx);
    }

    pub fn set_viz_quality(&mut self, quality: VizQuality, cx: &mut Context<Self>) {
        self.viz.set_quality(quality);
        let (pw, ph) = quality.plasma_dims();
        let (rw, rh) = quality.reaction_dims();
        let (fw, fh, _, _) = quality.fluid_dims();
        let tag = match quality {
            VizQuality::Extra => "EXTRA",
            VizQuality::Normal => "NORMAL",
        };
        self.last_command_hint = format!("visualisation {}", tag.to_lowercase());
        self.status_banner = Some((
            format!("Visualizer quality: {tag} (Plasma {pw}×{ph} · Fluid {fw}×{fh} · Reaction {rw}×{rh})"),
            false,
        ));
        cx.notify();
    }

    pub fn adjust_viz_sync_ms(&mut self, delta_ms: i32, cx: &mut Context<Self>) {
        let cur = self.bridge.viz_tap().sync_delay_ms() as i32;
        let next = (cur + delta_ms).clamp(0, 1200) as u32;
        self.bridge.viz_tap().set_sync_delay_ms(next);
        self.last_command_hint = format!("viz sync {next}");
        self.status_banner = Some((format!("Visualizer sync delay: {next} ms"), false));
        cx.notify();
    }

    pub fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.search_query.clear();
        self.search_results.clear();
        self.search_artists.clear();
        self.last_command_hint = "search clear".to_string();
        cx.notify();
    }

    pub fn refresh_playlists(&mut self, cx: &mut Context<Self>) {
        self.last_command_hint = "sync".to_string();
        self.status_banner = Some(("Refreshing playlists...".to_string(), false));
        self.bridge.send(UiCommand::LoadPlaylists);
        cx.notify();
    }

    pub fn toggle_local_player(&mut self, cx: &mut Context<Self>) {
        match self.player_connection {
            ConnectionState::Connected { .. } | ConnectionState::Connecting => {
                self.last_command_hint = "player stop".to_string();
                self.bridge.send(UiCommand::StopPlayer);
            }
            _ => {
                self.last_command_hint = "player start".to_string();
                self.bridge.send(UiCommand::ConnectPlayer);
            }
        }
        cx.notify();
    }
}

impl Render for SpotiflowApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_prefs_if_changed(window);
        let theme = self.theme();
        let is_fullscreen = window.is_fullscreen();
        let is_maximized = window.is_maximized() || is_fullscreen;

        let mut root = div()
            .id("spotiflow-root")
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_move(cx.listener(Self::handle_global_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_global_mouse_up))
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

        let overlay = self.render_overlay(is_fullscreen, window.bounds().size, cx);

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

pub(crate) fn push_nav_history(history: &mut Vec<NavSection>, section: NavSection) {
    if history.last() == Some(&section) {
        return;
    }
    history.push(section);
    if history.len() > 20 {
        history.remove(0);
    }
}

pub(crate) fn should_accept_artist_profile(active_section: &NavSection, artist_id: &str) -> bool {
    matches!(active_section, NavSection::Artist { id, .. } if id == artist_id)
}

#[cfg(test)]
mod tests {
    use super::commands::{normalize_uk_command, parse_seek_timestamp_ms};
    use super::input::{apply_text_edit_key, format_with_cursor, ratio_from_bounds};
    use super::{push_nav_history, should_accept_artist_profile};
    use crate::models::NavSection;

    #[test]
    fn parses_seek_timestamps_seconds_and_mmss() {
        assert_eq!(parse_seek_timestamp_ms("0"), Some(0));
        assert_eq!(parse_seek_timestamp_ms("90"), Some(90_000));
        assert_eq!(parse_seek_timestamp_ms("1:30"), Some(90_000));
        assert_eq!(parse_seek_timestamp_ms("03:05"), Some(185_000));
        assert_eq!(parse_seek_timestamp_ms("abc"), None);
    }

    #[test]
    fn normalizes_uk_layout_colon_commands() {
        assert_eq!(normalize_uk_command("рщьу"), "home");
        assert_eq!(normalize_uk_command("ьгеу"), "mute");
        assert_eq!(normalize_uk_command("дшлу"), "like");
        assert_eq!(normalize_uk_command("іуул"), "seek");
        assert_eq!(normalize_uk_command("sync"), "sync");
    }

    #[test]
    fn nav_history_push_and_pop_restores_search_and_previous_artist() {
        let mut history = Vec::new();
        push_nav_history(&mut history, NavSection::Search);
        push_nav_history(&mut history, NavSection::Search); // consecutive duplicate ignored
        assert_eq!(history.len(), 1);

        let artist_a = NavSection::Artist {
            id: "A".to_string(),
            name: "M83".to_string(),
        };
        push_nav_history(&mut history, artist_a.clone());
        assert_eq!(history.pop(), Some(artist_a));
        assert_eq!(history.pop(), Some(NavSection::Search));
        assert_eq!(history.pop(), None);
    }

    #[test]
    fn stale_artist_profile_is_ignored() {
        let active_b = NavSection::Artist {
            id: "B".to_string(),
            name: "Kavinsky".to_string(),
        };
        assert!(!should_accept_artist_profile(&active_b, "A"));
        assert!(should_accept_artist_profile(&active_b, "B"));
        assert!(!should_accept_artist_profile(&NavSection::Search, "B"));
    }

    #[test]
    fn ratio_from_bounds_clamps_and_handles_empty() {
        use gpui::{point, px, size, Bounds};

        let empty = Bounds::new(point(px(100.0), px(0.0)), size(px(0.0), px(16.0)));
        assert_eq!(ratio_from_bounds(empty, px(100.0)), None);

        let bar = Bounds::new(point(px(100.0), px(0.0)), size(px(200.0), px(16.0)));
        assert_eq!(ratio_from_bounds(bar, px(50.0)), Some(0.0));
        assert_eq!(ratio_from_bounds(bar, px(100.0)), Some(0.0));
        assert_eq!(ratio_from_bounds(bar, px(200.0)), Some(0.5));
        assert_eq!(ratio_from_bounds(bar, px(300.0)), Some(1.0));
        assert_eq!(ratio_from_bounds(bar, px(450.0)), Some(1.0));
    }

    #[test]
    fn text_edit_supports_utf8_cursor_word_delete_and_paste() {

        let mut buf = String::from("привіт світ");
        let mut cur = buf.len();
        assert_eq!(format_with_cursor(&buf, cur), "привіт світ|");

        // Move left 1 char (UTF-8 safe)
        assert!(apply_text_edit_key(&mut buf, &mut cur, "left", None, false, false, true, None));
        assert_eq!(format_with_cursor(&buf, cur), "привіт сві|т");

        // Home + insert at start
        assert!(apply_text_edit_key(&mut buf, &mut cur, "home", None, false, false, true, None));
        assert!(apply_text_edit_key(&mut buf, &mut cur, "a", Some("о "), false, false, true, None));
        assert_eq!(format_with_cursor(&buf, cur), "о |привіт світ");

        // End + Ctrl+Backspace deletes last word
        assert!(apply_text_edit_key(&mut buf, &mut cur, "end", None, false, false, true, None));
        assert!(apply_text_edit_key(&mut buf, &mut cur, "backspace", None, true, false, true, None));
        assert_eq!(format_with_cursor(&buf, cur), "о привіт |");

        // Paste in middle after moving left by word
        assert!(apply_text_edit_key(&mut buf, &mut cur, "left", None, true, false, true, None));
        assert!(apply_text_edit_key(
            &mut buf,
            &mut cur,
            "v",
            None,
            true,
            false,
            true,
            Some("мій ".to_string()),
        ));
        assert_eq!(format_with_cursor(&buf, cur), "о мій |привіт ");

        // Ctrl+U clears to start of line
        assert!(apply_text_edit_key(&mut buf, &mut cur, "u", None, true, false, true, None));
        assert_eq!(format_with_cursor(&buf, cur), "|привіт ");
    }

    #[test]
    fn volume_command_rejects_nan_and_inf() {
        use super::commands::parse_volume_command;
        assert_eq!(parse_volume_command(0.5, None, "nan"), None);
        assert_eq!(parse_volume_command(0.5, None, "NaN"), None);
        assert_eq!(parse_volume_command(0.5, None, "inf"), None);
        assert_eq!(parse_volume_command(0.5, Some(1.0), "nan"), None);
        assert_eq!(parse_volume_command(0.5, Some(-1.0), "inf"), None);
        assert_eq!(parse_volume_command(0.5, None, "80"), Some(0.8));
        assert_eq!(parse_volume_command(0.9, Some(1.0), "50"), Some(1.0));
        assert_eq!(parse_volume_command(0.1, Some(-1.0), "50"), Some(0.0));
    }

    #[test]
    fn seek_timestamp_rejects_overflow() {
        use super::commands::parse_seek_timestamp_ms;
        assert_eq!(parse_seek_timestamp_ms("90"), Some(90_000));
        assert_eq!(parse_seek_timestamp_ms("1:30"), Some(90_000));
        assert_eq!(parse_seek_timestamp_ms("999999999999999999"), None);
        assert_eq!(parse_seek_timestamp_ms("99999999:00"), None);
        assert_eq!(parse_seek_timestamp_ms("0:99999999"), None);
    }
}
