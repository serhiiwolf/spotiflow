use crate::audio_viz::{VizMode, VizState};
use crate::bridge::CoreBridge;
use crate::media_controls::OsMediaControls;
use crate::viz_sims::VizQuality;
use crate::models::{
    ArtistAlbum, ArtistAlbumFilter, ArtistProfile, ArtistSummary, AudioOutputDevice,
    ConnectionState, CoreEvent, GenreCluster, HomeMix, HomeMixFilter, HomeMixSource, MoodPreset,
    NavSection, PlaybackSnapshot, Playlist, SpotifyDevice, TasteSummary, Track, UiCommand,
};
use crate::ui::components::UI_FONT;
use crate::ui::image_cache::BoundedLruImageCache;
use crate::ui::theme::{
    load_ui_prefs, save_theme_pref, save_ui_prefs, SavedUiPrefs, ThemeKind, ThemePalette,
};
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
    pub active_artist_profile: Option<ArtistProfile>,
    pub artist_loading: bool,
    pub artist_album_filter: ArtistAlbumFilter,
    pub active_album_tracks: Vec<Track>,
    pub album_loading: bool,
    pub pending_artist_lookup: bool,
    pub client_id_input: String,
    pub nav_history: Vec<NavSection>,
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
    pub audio_outputs: Vec<AudioOutputDevice>,
    pub selected_audio_output: Option<String>,
    pub active_audio_output: Option<String>,
    pub active_radio_uri: Option<String>,
    pub autoplay_enabled: bool,
    pub autoplay_uris: HashSet<String>,
    pub disliked_uris: HashSet<String>,
    pub muted_artists: Vec<String>,
    pub can_undo_feedback: bool,
    pub live_audio_vibe: Option<(u16, f32)>,
    pub track_bpms: HashMap<String, u16>,
    pub artist_genres: HashMap<String, GenreCluster>,
    pub taste_summary: Option<TasteSummary>,
    pub overlay_cursor: usize,
    pub viz: VizState,
    pub viz_last_mouse_move: Instant,
    pub viz_hud_visible: bool,
    viz_task: Option<Task<()>>,
    pre_mute_volume: f32,
    last_saved_prefs: SavedUiPrefs,
    media_controls: Option<OsMediaControls>,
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
        bridge.send(UiCommand::SetVolume(playback.volume));
        bridge.send(UiCommand::SetShuffle(playback.shuffle));
        bridge.send(UiCommand::SetRepeat(playback.repeat_mode));
        bridge.send(UiCommand::SetAutoplay(saved_prefs.autoplay_enabled));
        let autoplay_enabled = saved_prefs.autoplay_enabled;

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
            active_artist_profile: None,
            artist_loading: false,
            artist_album_filter: ArtistAlbumFilter::All,
            active_album_tracks: Vec::new(),
            album_loading: false,
            pending_artist_lookup: false,
            client_id_input: String::new(),
            nav_history: Vec::new(),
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
            audio_outputs: Vec::new(),
            selected_audio_output,
            active_audio_output: None,
            active_radio_uri: None,
            autoplay_enabled,
            autoplay_uris: HashSet::new(),
            disliked_uris: HashSet::new(),
            muted_artists: Vec::new(),
            can_undo_feedback: false,
            live_audio_vibe: None,
            track_bpms: HashMap::new(),
            artist_genres: HashMap::new(),
            taste_summary: None,
            overlay_cursor: 0,
            viz,
            viz_last_mouse_move: Instant::now(),
            viz_hud_visible: true,
            viz_task: None,
            pre_mute_volume,
            last_saved_prefs: saved_prefs,
            media_controls,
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
        };

        if next != self.last_saved_prefs {
            save_ui_prefs(&self.ui_prefs_path, &next);
            self.last_saved_prefs = next;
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
        self.active_playlist_tracks.retain(|t| t.uri != track.uri);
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
                    self.follow_selected_row_on_track_change(prev_track.as_ref());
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
                        if self.selected_row.unwrap_or(0) == 0 {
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
                    self.search_results = tracks;
                    self.search_artists = artists;
                    self.is_loading_collection = false;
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
                self.playlists.clear();
                self.playback = PlaybackSnapshot::default();
            }
            CoreEvent::ClientIdSaved => {
                self.has_client_id = true;
                self.client_id_input.clear();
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
                can_undo,
            } => {
                self.disliked_uris = disliked_uris.into_iter().collect();
                self.muted_artists = muted_artists;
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
                artist_genres,
            } => {
                for (uri, bpm) in track_bpms {
                    if bpm >= 50 {
                        self.track_bpms.insert(uri, bpm);
                    }
                }
                for (artist_key, cluster) in artist_genres {
                    if cluster != GenreCluster::Unknown {
                        self.artist_genres.insert(artist_key, cluster);
                    }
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
                            self.liked_total = self.liked_total.max(self.liked_songs.len());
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
                self.home_mixes.retain(|m| m.playlist_id != mix.playlist_id);
                self.home_mixes.insert(0, mix);
                self.active_radio_uri = Some(uri.clone());
                self.status_banner = Some((format!("Started Radio: '{title}'"), false));
                self.bridge.send(UiCommand::PlayUri(uri));
            }
        }
        cx.notify();
    }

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
            NavSection::Home | NavSection::PlaylistsOverview | NavSection::Settings => &[],
        }
    }

    fn sync_selected_row_to_current_track(&mut self) {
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

    fn follow_selected_row_on_track_change(&mut self, prev_track: Option<&Track>) {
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
                let arg = normalize_uk_command(&rest.to_lowercase());
                if arg.is_empty() {
                    self.toggle_theme_menu(cx);
                    return;
                } else if arg == "next" || arg == "cycle" {
                    self.cycle_theme(cx);
                } else if let Some(kind) = ThemeKind::from_name(&arg) {
                    self.set_theme(kind, cx);
                } else {
                    self.status_banner = Some((
                        "Themes: gruvbox-dark, gruvbox-light, redbull-suzuka, next".to_string(),
                        true,
                    ));
                }
            }
            "sync" => {
                self.refresh_playlists(cx);
                return;
            }
            "pl" | "playlist" | "playlists" => {
                let arg_norm = normalize_uk_command(&rest.to_lowercase());
                if rest.is_empty() {
                    self.select_section(NavSection::PlaylistsOverview, cx);
                } else if arg_norm == "refresh" || arg_norm == "sync" {
                    self.refresh_playlists(cx);
                    return;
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
                let arg = normalize_uk_command(&rest.to_lowercase());
                self.select_section(NavSection::Home, cx);
                match arg.as_str() {
                    "refresh" => {
                        self.refresh_home_mixes(cx);
                        return;
                    }
                    "all" => {
                        self.home_filter = HomeMixFilter::All;
                        self.selected_mix_index = 0;
                    }
                    "foryou" | "for-you" | "personal" => {
                        self.home_filter = HomeMixFilter::ForYou;
                        self.selected_mix_index = 0;
                    }
                    "mood" | "moods" | "vibe" => {
                        self.home_filter = HomeMixFilter::Moods;
                        self.selected_mix_index = 0;
                    }
                    "top" | "tracks" => {
                        self.home_filter = HomeMixFilter::TopSeeds;
                        self.selected_mix_index = 0;
                    }
                    "artists" | "artist" => {
                        self.home_filter = HomeMixFilter::ArtistSeeds;
                        self.selected_mix_index = 0;
                    }
                    "recent" | "recently" => {
                        self.home_filter = HomeMixFilter::RecentSeeds;
                        self.selected_mix_index = 0;
                    }
                    "liked" | "fav" => {
                        self.home_filter = HomeMixFilter::LikedSeeds;
                        self.selected_mix_index = 0;
                    }
                    _ => {}
                }
            }
            "liked" | "fav" => self.select_section(NavSection::LikedSongs, cx),
            "recently" | "recent" => self.select_section(NavSection::Recent, cx),
            "top" | "toptracks" => self.select_section(NavSection::TopTracks, cx),
            "q" | "queue" => self.select_section(NavSection::Queue, cx),
            "settings" | "config" => self.select_section(NavSection::Settings, cx),
            "audio" | "output" | "out" => {
                let arg = normalize_uk_command(&rest.to_lowercase());
                if arg.is_empty() {
                    self.select_section(NavSection::Settings, cx);
                } else if arg == "default" || arg == "auto" || arg == "system" {
                    self.set_audio_output(None, cx);
                } else if arg == "refresh" || arg == "scan" {
                    self.bridge.send(UiCommand::LoadAudioOutputs);
                    self.status_banner =
                        Some(("Refreshing audio output devices...".to_string(), false));
                } else if let Some(dev) = self
                    .audio_outputs
                    .iter()
                    .find(|d| d.name.to_lowercase().contains(&rest.to_lowercase()))
                    .cloned()
                {
                    self.set_audio_output(Some(dev.name), cx);
                } else {
                    self.bridge.send(UiCommand::LoadAudioOutputs);
                    self.status_banner = Some((
                        format!("Audio output '{rest}' not found — refreshed device list"),
                        true,
                    ));
                }
            }
            "menu" | "brand" => {
                self.toggle_brand_menu(cx);
                return;
            }
            "man" | "help" | "keys" | "shortcuts" => {
                self.toggle_manual(cx);
                return;
            }
            "devices" | "device" | "dev" | "connect" => {
                let arg = normalize_uk_command(&rest.to_lowercase());
                if arg.is_empty() {
                    self.toggle_devices_menu(cx);
                    return;
                } else if arg == "refresh" {
                    self.is_loading_devices = true;
                    self.bridge.send(UiCommand::LoadDevices);
                    self.status_banner = Some(("Scanning Spotify Connect devices...".to_string(), false));
                } else if self.device_name.to_lowercase().contains(&arg) || arg == "local" || arg == "spotiflow" {
                    self.bridge.send(UiCommand::ConnectPlayer);
                    self.status_banner = Some((format!("Connecting local player '{}'...", self.device_name), false));
                } else if let Some(dev) = self
                    .devices
                    .iter()
                    .find(|d| d.name.to_lowercase().contains(&rest.to_lowercase()))
                    .cloned()
                {
                    self.status_banner = Some((format!("Transferring playback to '{}'...", dev.name), false));
                    self.bridge.send(UiCommand::TransferPlayback {
                        device_id: dev.id,
                        device_name: dev.name,
                    });
                } else {
                    self.is_loading_devices = true;
                    self.bridge.send(UiCommand::LoadDevices);
                    self.status_banner = Some((format!("Device '{rest}' not found — refreshed device list"), true));
                }
            }
            "s" | "search" => {
                let arg_norm = normalize_uk_command(&rest.to_lowercase());
                if arg_norm == "clear" {
                    self.clear_search(cx);
                    return;
                }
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
            "flow" | "instant" => {
                self.play_instant_flow(cx);
                return;
            }
            "autoplay" | "auto" => {
                let arg = normalize_uk_command(&rest.to_lowercase());
                let next = match arg.as_str() {
                    "on" | "true" | "1" => true,
                    "off" | "false" | "0" => false,
                    "now" | "fill" => {
                        self.bridge.send(UiCommand::TriggerAutoplay);
                        self.status_banner = Some(("✦ Queuing Smart Queue tracks...".to_string(), false));
                        cx.notify();
                        return;
                    }
                    _ => !self.autoplay_enabled,
                };
                self.autoplay_enabled = next;
                self.bridge.send(UiCommand::SetAutoplay(next));
                cx.notify();
                return;
            }
            "mood" | "vibe" => {
                let arg = normalize_uk_command(&rest.to_lowercase());
                if let Some(preset) = MoodPreset::from_slug(&arg) {
                    self.bridge.send(UiCommand::PlayMoodMix(preset));
                    self.status_banner = Some((format!("Generating {}...", preset.label()), false));
                } else {
                    self.active_section = NavSection::Home;
                    self.home_filter = HomeMixFilter::Moods;
                    self.selected_mix_index = 0;
                    self.status_banner = Some((
                        "Usage: :mood <focus|energy|chill|night|match>".to_string(),
                        false,
                    ));
                }
                cx.notify();
                return;
            }
            "discover" | "daily" => {
                let target_id = if cmd == "discover" {
                    "rec:discover"
                } else {
                    "rec:daily-1"
                };
                let target_name = if cmd == "discover" {
                    "Discover Weekly"
                } else {
                    "Daily Mix 01"
                };
                self.select_section(
                    NavSection::Playlist {
                        id: target_id.to_string(),
                        name: target_name.to_string(),
                    },
                    cx,
                );
                return;
            }
            "dislike" | "ban" | "not-interested" => {
                self.dislike_active_track(cx);
                return;
            }
            "mute-artist" | "muteartist" | "block-artist" => {
                let artist = if !rest.is_empty() {
                    rest
                } else if let Some(t) = self.target_track_for_action() {
                    t.artists
                        .split(',')
                        .next()
                        .unwrap_or(&t.artists)
                        .trim()
                        .to_string()
                } else {
                    String::new()
                };
                if !artist.is_empty() {
                    self.bridge.send(UiCommand::MuteArtist {
                        artist_name: artist,
                    });
                } else {
                    self.status_banner = Some(("No track selected or playing.".to_string(), true));
                }
                cx.notify();
                return;
            }
            "undo-dislike" | "undodislike" | "undo" => {
                self.bridge.send(UiCommand::UndoLastFeedback);
                cx.notify();
                return;
            }
            "taste" | "profile" => {
                self.bridge.send(UiCommand::LoadTasteSummary);
                cx.notify();
                return;
            }
            "seed" => {
                self.trigger_seed_radio_current(cx);
                return;
            }
            "like" => {
                self.like_active_track(None, cx);
                return;
            }
            "unlike" => {
                self.like_active_track(Some(false), cx);
                return;
            }
            "mute" => {
                if rest.is_empty() {
                    self.toggle_mute(cx);
                } else {
                    let arg = normalize_uk_command(&rest.to_lowercase());
                    self.set_muted(arg != "off" && arg != "false" && arg != "0", cx);
                }
                return;
            }
            "unmute" => {
                self.set_muted(false, cx);
                return;
            }
            "seek" => {
                let arg = rest.trim();
                if let Some(delta_str) = arg.strip_prefix('+') {
                    if let Ok(sec) = delta_str.parse::<i64>() {
                        self.seek_relative_ms(sec * 1000, cx);
                        return;
                    }
                } else if let Some(delta_str) = arg.strip_prefix('-') {
                    if let Ok(sec) = delta_str.parse::<i64>() {
                        self.seek_relative_ms(-sec * 1000, cx);
                        return;
                    }
                } else if let Some(ms) = parse_seek_timestamp_ms(arg) {
                    self.seek_to_ms(ms, cx);
                    return;
                }
                self.status_banner = Some(("Usage: :seek +10 | -10 | 90 | 1:30".to_string(), true));
            }
            "auth" | "login" => {
                self.status_banner = Some(("Starting Spotify OAuth authorization...".to_string(), false));
                self.bridge.send(UiCommand::ConnectWebApi);
            }
            "viz" | "visualizer" | "visualisation" | "visualization" => {
                let arg = normalize_uk_command(&rest.trim().to_lowercase());
                if arg == "off" || arg == "close" {
                    self.close_visualizer(cx);
                    return;
                }
                if arg == "quality" || arg == "toggle" {
                    self.toggle_viz_quality(cx);
                    self.open_visualizer(cx);
                    return;
                }
                if arg == "extra" || arg == "ultra" || arg == "high" {
                    self.set_viz_quality(VizQuality::Extra, cx);
                    self.open_visualizer(cx);
                    return;
                }
                if arg == "normal" || arg == "default" || arg == "standard" {
                    self.set_viz_quality(VizQuality::Normal, cx);
                    self.open_visualizer(cx);
                    return;
                }
                if let Some(ms_str) = arg.strip_prefix("sync") {
                    let s = ms_str.trim();
                    if let Some(d) = s.strip_prefix('+') {
                        if let Ok(v) = d.parse::<i32>() {
                            self.adjust_viz_sync_ms(v, cx);
                        }
                    } else if let Some(d) = s.strip_prefix('-') {
                        if let Ok(v) = d.parse::<i32>() {
                            self.adjust_viz_sync_ms(-v, cx);
                        }
                    } else if let Ok(ms) = s.parse::<u32>() {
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
            "player" | "cmdplayer" => match normalize_uk_command(&rest.to_lowercase()).as_str() {
                "stop" => self.bridge.send(UiCommand::StopPlayer),
                "toggle" => {
                    self.toggle_local_player(cx);
                    return;
                }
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
            "queue-add" | "qa" => {
                self.queue_selected_track(cx);
                return;
            }
            "queue-clear" | "qc" => {
                self.clear_queue(cx);
                return;
            }
            "logout" | "signout" => {
                self.bridge.send(UiCommand::Logout);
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
        let shift = event.keystroke.modifiers.shift;

        if ctrl && key.eq_ignore_ascii_case("q") {
            self.bridge.send(UiCommand::Shutdown);
            window.remove_window();
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("k") {
            self.open_search_focus(cx);
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("l") {
            self.clear_search(cx);
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("r") {
            self.refresh_playlists(cx);
            return;
        }
        if ctrl && key.eq_ignore_ascii_case("p") {
            self.toggle_local_player(cx);
            return;
        }
        if ctrl && shift && key.eq_ignore_ascii_case("a") {
            self.status_banner = Some(("Starting Spotify OAuth authorization...".to_string(), false));
            self.bridge.send(UiCommand::ConnectWebApi);
            cx.notify();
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
            if key == "down" {
                let len = crate::ui::overlays::filtered_command_hints(&self.command_input).len();
                if len > 0 {
                    self.overlay_cursor = (self.overlay_cursor + 1) % len;
                    cx.notify();
                }
                return;
            }
            if key == "up" {
                let len = crate::ui::overlays::filtered_command_hints(&self.command_input).len();
                if len > 0 {
                    self.overlay_cursor = if self.overlay_cursor == 0 {
                        len - 1
                    } else {
                        self.overlay_cursor - 1
                    };
                    cx.notify();
                }
                return;
            }
            if key == "tab" {
                let hints = crate::ui::overlays::filtered_command_hints(&self.command_input);
                if let Some((_, _, fill)) = hints.get(self.overlay_cursor.min(hints.len().saturating_sub(1))) {
                    self.command_input = (*fill).to_string();
                    self.overlay_cursor = 0;
                    cx.notify();
                }
                return;
            }
            if key == "enter" {
                if self.command_input.trim().is_empty() {
                    let hints = crate::ui::overlays::filtered_command_hints("");
                    if let Some((_, _, fill)) = hints.get(self.overlay_cursor.min(hints.len().saturating_sub(1))) {
                        self.command_input = (*fill).trim().to_string();
                    }
                }
                self.execute_colon_command(window, cx);
                return;
            }
            if key == "backspace" {
                self.command_input.pop();
                self.overlay_cursor = 0;
                cx.notify();
                return;
            }
            if ctrl && key.eq_ignore_ascii_case("v") {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.command_input.push_str(&text.replace(['\r', '\n'], ""));
                    self.overlay_cursor = 0;
                    cx.notify();
                }
                return;
            }
            if !ctrl && !event.keystroke.modifiers.alt {
                if let Some(ch) = &event.keystroke.key_char {
                    if !ch.chars().any(|c| c.is_control()) {
                        self.command_input.push_str(ch);
                        self.overlay_cursor = 0;
                        cx.notify();
                    }
                } else if key == "space" {
                    self.command_input.push(' ');
                    self.overlay_cursor = 0;
                    cx.notify();
                }
            }
            return;
        }

        // 1a. Inline SPOTIFY_CLIENT_ID input mode in Settings
        if self.input_mode == InputMode::ClientId {
            if key == "escape" {
                self.input_mode = InputMode::Normal;
                cx.notify();
                return;
            }
            if key == "enter" {
                let id = self.client_id_input.trim().to_string();
                if !id.is_empty() {
                    self.bridge.send(UiCommand::SaveClientId(id));
                }
                self.input_mode = InputMode::Normal;
                cx.notify();
                return;
            }
            if key == "backspace" {
                self.client_id_input.pop();
                cx.notify();
                return;
            }
            if ctrl && key.eq_ignore_ascii_case("v") {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    self.client_id_input
                        .push_str(&text.replace(['\r', '\n', ' '], ""));
                    cx.notify();
                }
                return;
            }
            if !ctrl && !event.keystroke.modifiers.alt {
                if let Some(ch) = &event.keystroke.key_char {
                    if !ch.chars().any(|c| c.is_control() || c.is_whitespace()) {
                        self.client_id_input.push_str(ch);
                        cx.notify();
                    }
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
                    "?" => {
                        self.toggle_manual(cx);
                        return;
                    }
                    "d" | "в" => {
                        self.toggle_devices_menu(cx);
                        return;
                    }
                    "q" | "й" => {
                        self.toggle_viz_quality(cx);
                        return;
                    }
                    "{" => {
                        self.adjust_viz_sync_ms(-20, cx);
                        return;
                    }
                    "}" => {
                        self.adjust_viz_sync_ms(20, cx);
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
                    "f" | "а" => {
                        self.like_active_track(None, cx);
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
                    "Q" | "Й" => {
                    self.queue_selected_track(cx);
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
                    if shift {
                        self.seek_relative_ms(-10_000, cx);
                    } else {
                        self.viz.mode = self.viz.mode.prev();
                        cx.notify();
                    }
                }
                "right" => {
                    if shift {
                        self.seek_relative_ms(10_000, cx);
                    } else {
                        self.viz.mode = self.viz.mode.next();
                        cx.notify();
                    }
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

        // 2b. Keyboard navigation inside modal/dropdown overlays
        if self.overlay == OverlayKind::Manual {
            if key == "escape" || event.keystroke.key_char.as_deref() == Some("?") {
                self.overlay = OverlayKind::None;
                cx.notify();
            }
            return;
        }
        if self.overlay == OverlayKind::DevicesMenu {
            let total_items = 1 + self.devices.len();
            let ch = event.keystroke.key_char.as_deref();
            if key == "escape" || matches!(ch, Some("d" | "в")) {
                self.overlay = OverlayKind::None;
                cx.notify();
                return;
            }
            if key == "down" || matches!(ch, Some("j" | "о")) {
                self.overlay_cursor = (self.overlay_cursor + 1).min(total_items.saturating_sub(1));
                cx.notify();
                return;
            }
            if key == "up" || matches!(ch, Some("k" | "л")) {
                self.overlay_cursor = self.overlay_cursor.saturating_sub(1);
                cx.notify();
                return;
            }
            if matches!(ch, Some("r" | "к")) {
                self.is_loading_devices = true;
                self.bridge.send(UiCommand::LoadDevices);
                cx.notify();
                return;
            }
            if key == "enter" {
                if self.overlay_cursor == 0 {
                    if !matches!(self.player_connection, ConnectionState::Connected { .. }) {
                        self.bridge.send(UiCommand::ConnectPlayer);
                    }
                } else if let Some(dev) = self.devices.get(self.overlay_cursor - 1).cloned() {
                    self.status_banner = Some((
                        format!("Transferring playback to '{}'...", dev.name),
                        false,
                    ));
                    self.bridge.send(UiCommand::TransferPlayback {
                        device_id: dev.id,
                        device_name: dev.name,
                    });
                }
                self.overlay = OverlayKind::None;
                cx.notify();
                return;
            }
            return;
        }
        if self.overlay == OverlayKind::ThemeMenu {
            let total_items = ThemeKind::ALL.len() + 1; // themes + Settings
            let ch = event.keystroke.key_char.as_deref();
            if key == "escape" || matches!(ch, Some("t" | "е")) {
                self.overlay = OverlayKind::None;
                cx.notify();
                return;
            }
            if key == "down" || matches!(ch, Some("j" | "о")) {
                self.overlay_cursor = (self.overlay_cursor + 1).min(total_items - 1);
                cx.notify();
                return;
            }
            if key == "up" || matches!(ch, Some("k" | "л")) {
                self.overlay_cursor = self.overlay_cursor.saturating_sub(1);
                cx.notify();
                return;
            }
            if let Some(digit) = ch.and_then(|s| s.parse::<usize>().ok()) {
                if (1..=ThemeKind::ALL.len()).contains(&digit) {
                    self.set_theme(ThemeKind::ALL[digit - 1], cx);
                    self.overlay = OverlayKind::None;
                    cx.notify();
                    return;
                }
            }
            if key == "enter" {
                if self.overlay_cursor < ThemeKind::ALL.len() {
                    self.set_theme(ThemeKind::ALL[self.overlay_cursor], cx);
                    self.overlay = OverlayKind::None;
                } else {
                    self.select_section(NavSection::Settings, cx);
                }
                cx.notify();
                return;
            }
            return;
        }
        if self.overlay == OverlayKind::BrandMenu {
            let ch = event.keystroke.key_char.as_deref();
            if key == "escape" || matches!(ch, Some("b" | "и")) {
                self.overlay = OverlayKind::None;
                cx.notify();
                return;
            }
            if key == "down" || matches!(ch, Some("j" | "о")) {
                self.overlay_cursor = (self.overlay_cursor + 1).min(1);
                cx.notify();
                return;
            }
            if key == "up" || matches!(ch, Some("k" | "л")) {
                self.overlay_cursor = self.overlay_cursor.saturating_sub(1);
                cx.notify();
                return;
            }
            if key == "enter" {
                let target = if self.overlay_cursor == 0 {
                    NavSection::Recent
                } else {
                    NavSection::TopTracks
                };
                self.select_section(target, cx);
                return;
            }
            return;
        }

        // Close any other overlay on Esc, or exit fullscreen if active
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
                "t" | "е" => {
                    self.toggle_theme_menu(cx);
                    return;
                }
                "T" | "Е" => {
                    self.cycle_theme(cx);
                    return;
                }
                "b" | "и" => {
                    self.toggle_brand_menu(cx);
                    return;
                }
                "," | "б" => {
                    self.select_section(NavSection::Settings, cx);
                    return;
                }
                "m" | "ь" => {
                    self.toggle_mute(cx);
                    return;
                }
                "f" | "а" => {
                    self.like_active_track(None, cx);
                    return;
                }
                "x" | "ч" => {
                    self.dislike_active_track(cx);
                    return;
                }
                "a" | "ф" => {
                    let next = !self.autoplay_enabled;
                    self.autoplay_enabled = next;
                    self.bridge.send(UiCommand::SetAutoplay(next));
                    cx.notify();
                    return;
                }
                "F" | "А" => {
                    self.play_instant_flow(cx);
                    return;
                }
                "g" | "п" => {
                    self.trigger_seed_radio_current(cx);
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
                "4" => {
                    self.select_section(NavSection::Queue, cx);
                    return;
                }
                "5" => {
                    self.select_section(NavSection::Recent, cx);
                    return;
                }
                "h" | "р" => {
                    if self.active_section == NavSection::Home {
                        self.move_home_cursor(-1, cx);
                    } else {
                        self.seek_relative_ms(-10_000, cx);
                    }
                    return;
                }
                "l" | "д" => {
                    if self.active_section == NavSection::Home {
                        self.move_home_cursor(1, cx);
                    } else {
                        self.seek_relative_ms(10_000, cx);
                    }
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
                "Q" | "Й" => {
                    self.queue_selected_track(cx);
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
            "backspace"
                if matches!(
                    self.active_section,
                    NavSection::Artist { .. } | NavSection::Album { .. }
                ) =>
            {
                self.navigate_back(cx);
            }
            "delete" if self.active_section == NavSection::Queue => {
                if let Some(ix) = self.selected_row {
                    self.remove_from_queue(ix, cx);
                }
            }
            "tab" if self.active_section == NavSection::Home => {
                self.cycle_home_filter(!shift, cx);
            }
            "left" => {
                if self.active_section == NavSection::Home {
                    self.move_home_cursor(-1, cx);
                } else {
                    self.seek_relative_ms(-10_000, cx);
                }
            }
            "right" => {
                if self.active_section == NavSection::Home {
                    self.move_home_cursor(1, cx);
                } else {
                    self.seek_relative_ms(10_000, cx);
                }
            }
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
                    self.activate_home_mix(self.selected_mix_index, shift, cx);
                } else if self.active_section == NavSection::PlaylistsOverview {
                    if let Some(p) = self.selected_row.and_then(|ix| self.playlists.get(ix)).cloned() {
                        self.select_section(
                            NavSection::Playlist {
                                id: p.id,
                                name: p.name,
                            },
                            cx,
                        );
                    }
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
}

/// Parses a seek position in seconds (`"90"`) or `mm:ss` (`"1:30"`) into milliseconds.
fn parse_seek_timestamp_ms(raw: &str) -> Option<u32> {
    if let Some((m, s)) = raw.split_once(':') {
        let mins = m.trim().parse::<u32>().ok()?;
        let secs = s.trim().parse::<u32>().ok()?;
        Some((mins * 60 + secs) * 1000)
    } else {
        let secs = raw.trim().parse::<u32>().ok()?;
        Some(secs * 1000)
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
        self.sync_prefs_if_changed(window);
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
    use super::{
        normalize_uk_command, parse_seek_timestamp_ms, push_nav_history,
        should_accept_artist_profile,
    };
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
}
