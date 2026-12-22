use super::{InputMode, OverlayKind, SpotiflowApp};
use crate::audio_viz::VizMode;
use crate::models::{ConnectionState, NavSection, UiCommand};
use crate::ui::theme::ThemeKind;
use gpui::{
    px, Bounds, Context, KeyDownEvent, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels,
    ScrollWheelEvent, Window,
};
use std::sync::atomic::Ordering;

impl SpotiflowApp {
    pub(super) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        let shift = event.keystroke.modifiers.shift;

        if ctrl && key.eq_ignore_ascii_case("q") {
            self.force_quit_flag.store(true, Ordering::Relaxed);
            self.bridge.send(UiCommand::Shutdown);
            window.remove_window();
            return;
        }
        if key == "f11" {
            window.toggle_fullscreen();
            return;
        }

        // 1. Command Palette mode
        if self.overlay == OverlayKind::AddToPlaylist {
            let alt = event.keystroke.modifiers.alt;
            if key == "escape" {
                self.close_overlays(cx);
                return;
            }
            let list = self.owned_playlists_filtered(&self.playlist_modal_input);
            let visible_len = list.len().min(8);
            if key == "down" {
                if visible_len > 0 {
                    self.overlay_cursor = (self.overlay_cursor + 1) % visible_len;
                    cx.notify();
                }
                return;
            }
            if key == "up" {
                if visible_len > 0 {
                    self.overlay_cursor = if self.overlay_cursor == 0 {
                        visible_len - 1
                    } else {
                        self.overlay_cursor - 1
                    };
                    cx.notify();
                }
                return;
            }
            if key == "enter" {
                let Some(track) = self.target_track_for_menu.clone() else {
                    self.close_overlays(cx);
                    return;
                };
                if ctrl || list.is_empty() {
                    let raw = self.playlist_modal_input.trim().to_string();
                    let name = if raw.is_empty() {
                        format!("{} Mix", track.name)
                    } else {
                        raw
                    };
                    self.bridge.send(UiCommand::CreatePlaylist {
                        name,
                        is_public: false,
                        initial_track: Some(track),
                    });
                    self.close_overlays(cx);
                    return;
                }
                let ix = self.overlay_cursor.min(list.len() - 1);
                let pl = &list[ix];
                self.bridge.send(UiCommand::AddTrackToPlaylist {
                    playlist_id: pl.id.clone(),
                    playlist_name: pl.name.clone(),
                    track,
                });
                self.close_overlays(cx);
                return;
            }
            let prev_len = self.playlist_modal_input.len();
            let clipboard = if ctrl && key.eq_ignore_ascii_case("v") {
                cx.read_from_clipboard().and_then(|i| i.text())
            } else {
                None
            };
            if apply_text_edit_key(
                &mut self.playlist_modal_input,
                &mut self.playlist_modal_cursor,
                key,
                event.keystroke.key_char.as_deref(),
                ctrl,
                alt,
                true,
                clipboard,
            ) {
                if self.playlist_modal_input.len() != prev_len {
                    self.overlay_cursor = 0;
                }
                cx.notify();
            }
            return;
        }

        if self.overlay == OverlayKind::CreatePlaylist {
            let alt = event.keystroke.modifiers.alt;
            if key == "escape" {
                self.close_overlays(cx);
                return;
            }
            if key == "tab" {
                self.playlist_create_public = !self.playlist_create_public;
                cx.notify();
                return;
            }
            if key == "enter" {
                let name = self.playlist_modal_input.trim().to_string();
                if !name.is_empty() {
                    self.bridge.send(UiCommand::CreatePlaylist {
                        name,
                        is_public: self.playlist_create_public,
                        initial_track: None,
                    });
                    self.close_overlays(cx);
                }
                return;
            }
            let clipboard = if ctrl && key.eq_ignore_ascii_case("v") {
                cx.read_from_clipboard().and_then(|i| i.text())
            } else {
                None
            };
            if apply_text_edit_key(
                &mut self.playlist_modal_input,
                &mut self.playlist_modal_cursor,
                key,
                event.keystroke.key_char.as_deref(),
                ctrl,
                alt,
                true,
                clipboard,
            ) {
                cx.notify();
            }
            return;
        }

        if self.overlay == OverlayKind::TrackContextMenu {
            if key == "escape" {
                self.close_overlays(cx);
            }
            return;
        }

        // 1. Command Palette mode
        if self.overlay == OverlayKind::CommandPalette {
            let alt = event.keystroke.modifiers.alt;
            if key == "escape" {
                self.close_overlays(cx);
                return;
            }
            if (alt && key == "up") || (ctrl && key.eq_ignore_ascii_case("p")) {
                self.navigate_command_history(true, cx);
                return;
            }
            if (alt && key == "down") || (ctrl && key.eq_ignore_ascii_case("n")) {
                self.navigate_command_history(false, cx);
                return;
            }
            if key == "down" {
                if self.command_history_index.is_some() {
                    self.navigate_command_history(false, cx);
                    return;
                }
                let len = crate::ui::overlays::filtered_command_hints(&self.command_input).len();
                if len > 0 {
                    self.overlay_cursor = (self.overlay_cursor + 1) % len;
                    cx.notify();
                }
                return;
            }
            if key == "up" {
                if self.command_history_index.is_some()
                    || (self.command_input.is_empty()
                        && self.overlay_cursor == 0
                        && !self.command_history.is_empty())
                {
                    self.navigate_command_history(true, cx);
                    return;
                }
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
                if let Some((_, _, fill)) =
                    hints.get(self.overlay_cursor.min(hints.len().saturating_sub(1)))
                {
                    self.command_input = (*fill).to_string();
                    self.command_cursor = self.command_input.len();
                    self.command_history_index = None;
                    self.overlay_cursor = 0;
                    cx.notify();
                }
                return;
            }
            if key == "enter" {
                if self.command_input.trim().is_empty() {
                    let hints = crate::ui::overlays::filtered_command_hints("");
                    if let Some((_, _, fill)) =
                        hints.get(self.overlay_cursor.min(hints.len().saturating_sub(1)))
                    {
                        self.command_input = (*fill).trim().to_string();
                        self.command_cursor = self.command_input.len();
                    }
                }
                self.execute_colon_command(window, cx);
                return;
            }
            let prev_len = self.command_input.len();
            let clipboard = if ctrl && key.eq_ignore_ascii_case("v") {
                cx.read_from_clipboard().and_then(|i| i.text())
            } else {
                None
            };
            if apply_text_edit_key(
                &mut self.command_input,
                &mut self.command_cursor,
                key,
                event.keystroke.key_char.as_deref(),
                ctrl,
                alt,
                true,
                clipboard,
            ) {
                if self.command_input.len() != prev_len {
                    self.overlay_cursor = 0;
                    self.command_history_index = None;
                }
                cx.notify();
            }
            return;
        }

        // 1a. Inline SPOTIFY_CLIENT_ID input mode in Settings
        if self.input_mode == InputMode::ClientId {
            let alt = event.keystroke.modifiers.alt;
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
            let clipboard = if ctrl && key.eq_ignore_ascii_case("v") {
                cx.read_from_clipboard().and_then(|i| i.text())
            } else {
                None
            };
            if apply_text_edit_key(
                &mut self.client_id_input,
                &mut self.client_id_cursor,
                key,
                event.keystroke.key_char.as_deref(),
                ctrl,
                alt,
                false,
                clipboard,
            ) {
                cx.notify();
            }
            return;
        }

        // 1b. Fullscreen Visualizer Overlay mode
        if self.overlay == OverlayKind::Visualizer {
            if key == "escape" {
                self.close_visualizer(cx);
                return;
            }
            if !ctrl && !event.keystroke.modifiers.alt {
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
                "P" | "З" => {
                    if let Some(track) = self.selected_or_playing_track() {
                        self.open_add_to_playlist(track, cx);
                    }
                    return;
                }
                "J" | "О" if self.active_section == NavSection::Queue => {
                    self.reorder_queue_item(1, cx);
                    return;
                }
                "K" | "Л" if self.active_section == NavSection::Queue => {
                    self.reorder_queue_item(-1, cx);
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
            let alt = event.keystroke.modifiers.alt;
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
            if !ctrl
                && !alt
                && event.keystroke.key_char.as_deref() == Some(":")
                && self.search_query.is_empty()
            {
                self.open_command_palette(cx);
                return;
            }
            let clipboard = if ctrl && key.eq_ignore_ascii_case("v") {
                cx.read_from_clipboard().and_then(|i| i.text())
            } else {
                None
            };
            if apply_text_edit_key(
                &mut self.search_query,
                &mut self.search_cursor,
                key,
                event.keystroke.key_char.as_deref(),
                ctrl,
                alt,
                true,
                clipboard,
            ) {
                cx.notify();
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
            if matches!(self.active_section, NavSection::Lyrics | NavSection::Waveform) {
                if !self.navigate_back(cx) {
                    self.select_section(NavSection::Home, cx);
                }
                return;
            }
        }

        // 3. NORMAL TUI-hybrid mode (`SpotitUI` + Figma shortcuts, supporting both EN and UK keyboard layouts)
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
        if !ctrl && !event.keystroke.modifiers.alt {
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
                    if self.active_section == NavSection::Lyrics {
                        self.resume_lyrics_sync(cx);
                    } else {
                        self.trigger_seed_radio_current(cx);
                    }
                    return;
                }
                "L" | "Д" => {
                    self.toggle_lyrics(cx);
                    return;
                }
                "w" | "W" | "ц" | "Ц" => {
                    self.toggle_waveform(cx);
                    return;
                }
                "[" | "х" if self.active_section == NavSection::Lyrics => {
                    self.adjust_lyrics_offset(-250, cx);
                    return;
                }
                "]" | "ї" if self.active_section == NavSection::Lyrics => {
                    self.adjust_lyrics_offset(250, cx);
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
                    } else if self.active_section == NavSection::Lyrics {
                        self.move_lyrics_cursor(1, cx);
                    } else {
                        self.move_cursor(1, cx);
                    }
                    return;
                }
                "k" | "л" => {
                    if self.active_section == NavSection::Home {
                        self.move_home_cursor(-4, cx);
                    } else if self.active_section == NavSection::Lyrics {
                        self.move_lyrics_cursor(-1, cx);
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
                    if self.active_section == NavSection::Lyrics {
                        self.request_lyrics_for_current(true, cx);
                        return;
                    }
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
                "P" | "З" => {
                    if let Some(track) = self.selected_or_playing_track() {
                        self.open_add_to_playlist(track, cx);
                    }
                    return;
                }
                "J" | "О" if self.active_section == NavSection::Queue => {
                    self.reorder_queue_item(1, cx);
                    return;
                }
                "K" | "Л" if self.active_section == NavSection::Queue => {
                    self.reorder_queue_item(-1, cx);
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
        }

        match key {
            "space" => self.bridge.send(UiCommand::TogglePlayPause),
            "backspace"
                if matches!(
                    self.active_section,
                    NavSection::Artist { .. }
                        | NavSection::Album { .. }
                        | NavSection::Lyrics
                        | NavSection::Waveform
                ) =>
            {
                if !self.navigate_back(cx) {
                    self.select_section(NavSection::Home, cx);
                }
            }
            "delete" if self.active_section == NavSection::Queue => {
                if let Some(ix) = self.selected_row {
                    self.remove_from_queue(ix, cx);
                }
            }
            "delete" if matches!(self.active_section, NavSection::Playlist { .. }) => {
                self.remove_selected_from_owned_playlist(cx);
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
                } else if self.active_section == NavSection::Lyrics {
                    self.move_lyrics_cursor(1, cx);
                } else if shift && self.active_section == NavSection::Queue {
                    self.reorder_queue_item(1, cx);
                } else {
                    self.move_cursor(1, cx);
                }
            }
            "up" => {
                if self.active_section == NavSection::Home {
                    self.move_home_cursor(-4, cx);
                } else if self.active_section == NavSection::Lyrics {
                    self.move_lyrics_cursor(-1, cx);
                } else if shift && self.active_section == NavSection::Queue {
                    self.reorder_queue_item(-1, cx);
                } else {
                    self.move_cursor(-1, cx);
                }
            }
            "enter" => {
                if self.active_section == NavSection::Home {
                    self.activate_home_mix(self.selected_mix_index, shift, cx);
                } else if self.active_section == NavSection::Lyrics {
                    self.seek_selected_lyric(cx);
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
}

pub(crate) fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub(crate) fn prev_char_boundary(s: &str, idx: usize) -> usize {
    let i = clamp_char_boundary(s, idx);
    if i == 0 {
        return 0;
    }
    s[..i]
        .char_indices()
        .next_back()
        .map(|(pos, _)| pos)
        .unwrap_or(0)
}

pub(crate) fn next_char_boundary(s: &str, idx: usize) -> usize {
    let i = clamp_char_boundary(s, idx);
    if i >= s.len() {
        return s.len();
    }
    s[i..]
        .chars()
        .next()
        .map(|c| i + c.len_utf8())
        .unwrap_or(s.len())
}

pub(crate) fn prev_word_boundary(s: &str, idx: usize) -> usize {
    let mut i = clamp_char_boundary(s, idx);
    while i > 0 {
        let prev = prev_char_boundary(s, i);
        let ch = s[prev..i].chars().next().unwrap_or(' ');
        if !ch.is_whitespace() {
            break;
        }
        i = prev;
    }
    while i > 0 {
        let prev = prev_char_boundary(s, i);
        let ch = s[prev..i].chars().next().unwrap_or(' ');
        if ch.is_whitespace() {
            break;
        }
        i = prev;
    }
    i
}

pub(crate) fn next_word_boundary(s: &str, idx: usize) -> usize {
    let mut i = clamp_char_boundary(s, idx);
    while i < s.len() {
        let ch = s[i..].chars().next().unwrap_or(' ');
        if !ch.is_whitespace() {
            break;
        }
        i += ch.len_utf8();
    }
    while i < s.len() {
        let ch = s[i..].chars().next().unwrap_or(' ');
        if ch.is_whitespace() {
            break;
        }
        i += ch.len_utf8();
    }
    i
}

pub fn format_with_cursor(text: &str, cursor: usize) -> String {
    let pos = clamp_char_boundary(text, cursor);
    format!("{}|{}", &text[..pos], &text[pos..])
}

/// Applies cursor movement, deletion, paste, or character insertion to a single-line input buffer.
/// Returns `true` if the buffer or cursor changed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_text_edit_key(
    text: &mut String,
    cursor: &mut usize,
    key: &str,
    ch: Option<&str>,
    ctrl: bool,
    alt: bool,
    allow_whitespace: bool,
    clipboard: Option<String>,
) -> bool {
    *cursor = clamp_char_boundary(text, *cursor);

    if key == "left" {
        *cursor = if ctrl {
            prev_word_boundary(text, *cursor)
        } else {
            prev_char_boundary(text, *cursor)
        };
        return true;
    }
    if key == "right" {
        *cursor = if ctrl {
            next_word_boundary(text, *cursor)
        } else {
            next_char_boundary(text, *cursor)
        };
        return true;
    }
    if key == "home" || (ctrl && key.eq_ignore_ascii_case("a")) {
        *cursor = 0;
        return true;
    }
    if key == "end" || (ctrl && key.eq_ignore_ascii_case("e")) {
        *cursor = text.len();
        return true;
    }
    if key == "backspace" || (ctrl && key.eq_ignore_ascii_case("w")) {
        if *cursor > 0 {
            let start = if ctrl {
                prev_word_boundary(text, *cursor)
            } else {
                prev_char_boundary(text, *cursor)
            };
            text.drain(start..*cursor);
            *cursor = start;
        }
        return true;
    }
    if key == "delete" {
        if *cursor < text.len() {
            let end = if ctrl {
                next_word_boundary(text, *cursor)
            } else {
                next_char_boundary(text, *cursor)
            };
            text.drain(*cursor..end);
        }
        return true;
    }
    if ctrl && key.eq_ignore_ascii_case("u") {
        if *cursor > 0 {
            text.drain(0..*cursor);
            *cursor = 0;
        }
        return true;
    }
    if ctrl && key.eq_ignore_ascii_case("k") {
        if *cursor < text.len() {
            text.truncate(*cursor);
        }
        return true;
    }
    if ctrl && key.eq_ignore_ascii_case("v") {
        if let Some(raw) = clipboard {
            let sanitized: String = if allow_whitespace {
                raw.replace(['\r', '\n'], "")
            } else {
                raw.chars().filter(|c| !c.is_whitespace()).collect()
            };
            if !sanitized.is_empty() {
                text.insert_str(*cursor, &sanitized);
                *cursor += sanitized.len();
            }
        }
        return true;
    }
    if !ctrl && !alt {
        if let Some(s) = ch {
            let ok = if allow_whitespace {
                !s.chars().any(|c| c.is_control())
            } else {
                !s.chars().any(|c| c.is_control() || c.is_whitespace())
            };
            if ok {
                text.insert_str(*cursor, s);
                *cursor += s.len();
                return true;
            }
        } else if key == "space" && allow_whitespace {
            text.insert(*cursor, ' ');
            *cursor += 1;
            return true;
        }
    }
    false
}

pub(crate) fn ratio_from_bounds(bounds: Bounds<Pixels>, x: Pixels) -> Option<f32> {
    let width: f32 = bounds.size.width.into();
    if width <= 1.0 {
        return None;
    }
    let left: f32 = bounds.origin.x.into();
    let px_x: f32 = x.into();
    Some(((px_x - left) / width).clamp(0.0, 1.0))
}

impl SpotiflowApp {
    pub fn begin_seek_scrub(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if self.playback.duration_ms == 0 {
            return;
        }
        if let Some(ratio) = ratio_from_bounds(self.seek_bar_bounds.get(), x) {
            self.scrubbing_seek = Some(ratio);
            self.hover_seek_ratio = Some(ratio);
            cx.notify();
        }
    }

    pub fn update_seek_hover(
        &mut self,
        x: Pixels,
        left_pressed: bool,
        cx: &mut Context<Self>,
    ) {
        if self.playback.duration_ms == 0 {
            return;
        }
        if self.scrubbing_seek.is_some() && !left_pressed {
            self.finish_seek_scrub(x, cx);
            return;
        }
        if let Some(ratio) = ratio_from_bounds(self.seek_bar_bounds.get(), x) {
            self.hover_seek_ratio = Some(ratio);
            if self.scrubbing_seek.is_some() {
                self.scrubbing_seek = Some(ratio);
            }
            cx.notify();
        }
    }

    pub fn finish_seek_scrub(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if let Some(prev_ratio) = self.scrubbing_seek.take() {
            self.hover_seek_ratio = None;
            let final_ratio =
                ratio_from_bounds(self.seek_bar_bounds.get(), x).unwrap_or(prev_ratio);
            if self.playback.duration_ms > 0 {
                let target = (self.playback.duration_ms as f32 * final_ratio).round() as u32;
                self.playback.position_ms = target;
                self.bridge.send(UiCommand::SeekMs(target));
            }
            cx.notify();
        }
    }

    pub fn finish_waveform_scrub(&mut self, x: Pixels, clear_hover: bool, cx: &mut Context<Self>) {
        if let Some(prev_ratio) = self.waveform_scrubbing.take() {
            if clear_hover {
                self.waveform_hover_ratio = None;
            }
            let final_ratio =
                ratio_from_bounds(self.waveform_bounds.get(), x).unwrap_or(prev_ratio);
            if self.playback.duration_ms > 0 {
                let target = (self.playback.duration_ms as f32 * final_ratio).round() as u32;
                self.playback.position_ms = target;
                self.bridge.send(UiCommand::SeekMs(target));
            }
            cx.notify();
        }
    }

    pub fn begin_volume_drag(&mut self, x: Pixels, cx: &mut Context<Self>) {
        self.dragging_volume = true;
        if let Some(level) = ratio_from_bounds(self.volume_bar_bounds.get(), x) {
            self.playback.volume = level;
            self.bridge.send(UiCommand::SetVolume(level));
            cx.notify();
        }
    }

    pub fn update_volume_drag(
        &mut self,
        x: Pixels,
        left_pressed: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.dragging_volume {
            return;
        }
        if !left_pressed {
            self.finish_volume_drag(x, cx);
            return;
        }
        if let Some(level) = ratio_from_bounds(self.volume_bar_bounds.get(), x) {
            if (self.playback.volume - level).abs() >= 0.005 {
                self.playback.volume = level;
                self.bridge.send(UiCommand::SetVolume(level));
                cx.notify();
            }
        }
    }

    pub fn finish_volume_drag(&mut self, x: Pixels, cx: &mut Context<Self>) {
        if self.dragging_volume {
            self.dragging_volume = false;
            if let Some(level) = ratio_from_bounds(self.volume_bar_bounds.get(), x) {
                self.playback.volume = level;
                self.bridge.send(UiCommand::SetVolume(level));
            }
            cx.notify();
        }
    }

    pub fn handle_volume_scroll(&mut self, ev: &ScrollWheelEvent, cx: &mut Context<Self>) {
        let dy: f32 = ev.delta.pixel_delta(px(20.0)).y.into();
        if dy.abs() < 0.01 {
            return;
        }
        let step = if dy > 0.0 { 0.05 } else { -0.05 };
        let next = (self.playback.volume + step).clamp(0.0, 1.0);
        if (self.playback.volume - next).abs() >= 0.001 {
            self.playback.volume = next;
            self.bridge.send(UiCommand::SetVolume(next));
            cx.notify();
        }
    }

    pub(super) fn handle_global_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let left_pressed = event.pressed_button == Some(MouseButton::Left);
        if self.scrubbing_seek.is_some() {
            if !left_pressed {
                self.finish_seek_scrub(event.position.x, cx);
            } else if let Some(ratio) =
                ratio_from_bounds(self.seek_bar_bounds.get(), event.position.x)
            {
                self.scrubbing_seek = Some(ratio);
                self.hover_seek_ratio = Some(ratio);
                cx.notify();
            }
        }
        if self.waveform_scrubbing.is_some() {
            if !left_pressed {
                self.finish_waveform_scrub(event.position.x, true, cx);
            } else if let Some(ratio) =
                ratio_from_bounds(self.waveform_bounds.get(), event.position.x)
            {
                self.waveform_scrubbing = Some(ratio);
                self.waveform_hover_ratio = Some(ratio);
                cx.notify();
            }
        }
        if self.dragging_queue_row.is_some() && !left_pressed {
            self.finish_queue_drag(cx);
        }
        if self.dragging_volume {
            if !left_pressed {
                self.finish_volume_drag(event.position.x, cx);
            } else if let Some(level) =
                ratio_from_bounds(self.volume_bar_bounds.get(), event.position.x)
            {
                if (self.playback.volume - level).abs() >= 0.005 {
                    self.playback.volume = level;
                    self.bridge.send(UiCommand::SetVolume(level));
                    cx.notify();
                }
            }
        }
    }

    pub(super) fn handle_global_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_seek_scrub(event.position.x, cx);
        self.finish_waveform_scrub(event.position.x, true, cx);
        self.finish_volume_drag(event.position.x, cx);
        self.finish_queue_drag(cx);
    }
}
