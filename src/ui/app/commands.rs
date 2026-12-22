use super::{InputMode, OverlayKind, SpotiflowApp};
use crate::audio_viz::VizMode;
use crate::models::{HomeMixFilter, MoodPreset, NavSection, UiCommand};
use crate::ui::theme::ThemeKind;
use crate::viz_sims::VizQuality;
use gpui::{Context, Window};
use std::sync::atomic::Ordering;

impl SpotiflowApp {
    pub(super) fn navigate_command_history(&mut self, older: bool, cx: &mut Context<Self>) {
        let len = self.command_history.len();
        if len == 0 {
            return;
        }
        if older {
            let next_ix = match self.command_history_index {
                None => {
                    self.command_history_draft = self.command_input.clone();
                    len - 1
                }
                Some(ix) => ix.saturating_sub(1),
            };
            self.command_history_index = Some(next_ix);
            self.command_input = self.command_history[next_ix].clone();
        } else if let Some(ix) = self.command_history_index {
            if ix + 1 < len {
                let next_ix = ix + 1;
                self.command_history_index = Some(next_ix);
                self.command_input = self.command_history[next_ix].clone();
            } else {
                self.command_history_index = None;
                self.command_input = std::mem::take(&mut self.command_history_draft);
            }
        } else {
            return;
        }
        self.command_cursor = self.command_input.len();
        self.overlay_cursor = 0;
        cx.notify();
    }

    pub(super) fn execute_colon_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.command_input.trim().trim_start_matches(':').trim().to_string();
        self.overlay = OverlayKind::None;
        if raw.is_empty() {
            cx.notify();
            return;
        }
        if self.command_history.last().map(String::as_str) != Some(raw.as_str()) {
            self.command_history.push(raw.clone());
            if self.command_history.len() > 50 {
                self.command_history.remove(0);
            }
        }
        self.command_history_index = None;
        self.command_history_draft.clear();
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
                } else if arg_norm.starts_with("new ") {
                    let new_name = rest
                        .split_once(' ')
                        .map(|(_, name)| name.trim())
                        .unwrap_or("");
                    if !new_name.is_empty() {
                        self.bridge.send(UiCommand::CreatePlaylist {
                            name: new_name.to_string(),
                            is_public: false,
                            initial_track: None,
                        });
                        self.status_banner =
                            Some((format!("Creating playlist '{new_name}'..."), false));
                    } else {
                        self.open_create_playlist(cx);
                        return;
                    }
                } else if arg_norm == "new" {
                    self.open_create_playlist(cx);
                    return;
                } else if arg_norm == "delete" || arg_norm == "del" {
                    if let NavSection::Playlist { ref id, ref name } = self.active_section {
                        if self.is_owned_playlist(id) {
                            self.bridge.send(UiCommand::DeletePlaylist {
                                playlist_id: id.clone(),
                                playlist_name: name.clone(),
                            });
                            return;
                        }
                    }
                    self.status_banner = Some((
                        "Open an owned playlist first to delete it.".to_string(),
                        true,
                    ));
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
            "lyrics" | "lyric" | "lyr" => self.toggle_lyrics(cx),
            "wave" | "wf" => self.toggle_waveform(cx),
            "waveform" => {
                let arg = normalize_uk_command(&rest.to_lowercase());
                match arg.as_str() {
                    "on" | "1" | "true" | "enable" => self.set_waveform_recording(true, cx),
                    "off" | "0" | "false" | "disable" => self.set_waveform_recording(false, cx),
                    "toggle" => self.toggle_waveform_recording(cx),
                    _ => self.toggle_waveform(cx),
                }
            }
            "pl-add" | "add" => {
                if let Some(track) = self.selected_or_playing_track() {
                    self.open_add_to_playlist(track, cx);
                    return;
                }
                self.status_banner = Some(("No track selected or playing.".to_string(), true));
            }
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
                    .find(|d| {
                        let q = normalize_uk_command(&rest.to_lowercase());
                        d.name.to_lowercase().contains(&q)
                    })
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
                    .find(|d| {
                        let q = normalize_uk_command(&rest.to_lowercase());
                        d.name.to_lowercase().contains(&q)
                    })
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
                self.select_section(NavSection::Search, cx);
                if rest.is_empty() {
                    self.input_mode = InputMode::Search;
                } else {
                    self.search_query = rest;
                    self.search_cursor = self.search_query.len();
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
                    self.select_section(NavSection::Home, cx);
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
                    if let Some(delta_ms) = delta_str
                        .parse::<i64>()
                        .ok()
                        .and_then(|sec| sec.checked_mul(1000))
                    {
                        self.seek_relative_ms(delta_ms, cx);
                        return;
                    }
                } else if let Some(delta_str) = arg.strip_prefix('-') {
                    if let Some(delta_ms) = delta_str
                        .parse::<i64>()
                        .ok()
                        .and_then(|sec| sec.checked_mul(-1000))
                    {
                        self.seek_relative_ms(delta_ms, cx);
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
                    if let Some(next) = parse_volume_command(self.playback.volume, Some(1.0), delta) {
                        self.playback.volume = next;
                        self.bridge.send(UiCommand::SetVolume(next));
                    }
                } else if let Some(delta) = rest.strip_prefix('-') {
                    if let Some(next) = parse_volume_command(self.playback.volume, Some(-1.0), delta) {
                        self.playback.volume = next;
                        self.bridge.send(UiCommand::SetVolume(next));
                    }
                } else if let Some(next) = parse_volume_command(self.playback.volume, None, &rest) {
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
                self.force_quit_flag.store(true, Ordering::Relaxed);
                self.bridge.send(UiCommand::Shutdown);
                window.remove_window();
            }
            _ => {
                self.status_banner = Some((format!("Unknown command :{cmd}"), true));
            }
        }
        cx.notify();
    }
}

/// Parses a volume command argument into a clamped finite `[0.0, 1.0]` ratio.
pub(super) fn parse_volume_command(current: f32, sign: Option<f32>, raw: &str) -> Option<f32> {
    let val = raw.trim().parse::<f32>().ok()?;
    if !val.is_finite() {
        return None;
    }
    let next = match sign {
        Some(s) => current + s * (val / 100.0),
        None => val / 100.0,
    };
    next.is_finite().then(|| next.clamp(0.0, 1.0))
}

/// Parses a seek position in seconds (`"90"`) or `mm:ss` (`"1:30"`) into milliseconds.
pub(super) fn parse_seek_timestamp_ms(raw: &str) -> Option<u32> {
    if let Some((m, s)) = raw.split_once(':') {
        let mins = m.trim().parse::<u32>().ok()?;
        let secs = s.trim().parse::<u32>().ok()?;
        mins.checked_mul(60)?.checked_add(secs)?.checked_mul(1000)
    } else {
        let secs = raw.trim().parse::<u32>().ok()?;
        secs.checked_mul(1000)
    }
}

/// Maps Ukrainian QWERTY keystrokes typed in `:` Command Palette back to ASCII command names
/// (e.g. `:рщьу` -> `home`, `:кусутедн` -> `recently`, `:ещз` -> `top`).
pub(super) fn normalize_uk_command(cmd: &str) -> String {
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
