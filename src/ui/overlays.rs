use crate::models::{ConnectionState, NavSection, UiCommand};
use crate::ui::app::{format_with_cursor, OverlayKind, SpotiflowApp};
use crate::ui::components::{kbd_badge, MONO_FONT};
use crate::ui::theme::ThemeKind;
use gpui::{
    div, prelude::*, px, rgba, svg, AnyElement, Context, FontWeight, Pixels, SharedString, Size,
};

pub const COMMAND_HINTS: [(&str, &str, &str); 29] = [
    (":pl new <name>", "Create a new private Spotify playlist", "pl new "),
    (":pl delete", "Delete the currently open owned playlist", "pl delete"),
    (":pl-add", "Add selected or playing track to a playlist (P)", "pl-add"),
    (":lyrics", "Toggle synced lyrics for the current track (L)", "lyrics"),
    (":waveform [on|off]", "Open Waveform view (W) or toggle auto-recording", "waveform "),
    (":queue-add", "Add selected track to playback queue (Q)", "queue-add"),
    (":queue-clear", "Clear upcoming tracks from playback queue", "queue-clear"),
    (":logout", "Sign out and clear saved Spotify tokens", "logout"),
    (":man", "Open full Keybindings & Command Manual (?)", "man"),
    (":discover", "Open Local Discover Weekly mix", "discover"),
    (":mood <focus|energy|chill|night|match>", "Play BPM & energy matched Mood mix", "mood "),
    (":autoplay [on|off|now]", "Toggle endless Smart Queue (a) or fill now", "autoplay "),
    (":dislike | :mute-artist", "Hide track (x) or artist from recommendations", "dislike"),
    (":taste", "Show local SQLite Taste Profile & avg BPM", "taste"),
    (":devices [name]", "Open Connect picker (d) or transfer to device", "devices"),
    (":viz [1-9|extra|normal]", "Open visualizer, switch mode, or set quality", "viz"),
    (":viz sync <ms|+20>", "Adjust speaker-sync delay (default 480 ms)", "viz sync "),
    (":theme <scheme|next>", "Switch color scheme or cycle (t / T)", "theme "),
    (":pl <query|refresh>", "Jump to playlist, open Playlists, or refresh", "pl "),
    (":home [all|top|artists|refresh]", "Jump to Home, filter mixes, or refresh seeds", "home "),
    (":seek <+10|-10|1:30>", "Seek playback relative or to timestamp", "seek "),
    (":v <0-100|+10|-10>", "Set or adjust playback volume", "v "),
    (":mute | :unmute", "Mute or unmute audio playback (m)", "mute"),
    (":like | :unlike", "Like or unlike active track (f)", "like"),
    (":flow | :seed", "Play Instant Flow (F) or Seed Radio (g)", "flow"),
    (":similar <count>", "Queue radio tracks matching current song (R)", "similar 5"),
    (":s <query|clear>", "Search Spotify or clear query (/ / Ctrl+L)", "s "),
    (":player start|stop|toggle", "Control built-in librespot engine (Ctrl+P)", "player "),
    (":auth | :sync | :fs", "Re-auth Spotify, sync playlists, fullscreen", "auth"),
];

pub fn filtered_command_hints(input: &str) -> Vec<(&'static str, &'static str, &'static str)> {
    let query = input.trim().to_lowercase();
    COMMAND_HINTS
        .iter()
        .copied()
        .filter(|(syntax, desc, _)| {
            query.is_empty()
                || syntax.to_lowercase().contains(&query)
                || desc.to_lowercase().contains(&query)
        })
        .take(12)
        .collect()
}

impl SpotiflowApp {
    pub fn render_overlay(
        &self,
        is_fullscreen: bool,
        window_size: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match self.overlay {
            OverlayKind::None => None,
            OverlayKind::BrandMenu => Some(self.render_brand_menu_overlay(cx).into_any_element()),
            OverlayKind::ThemeMenu => Some(self.render_theme_burger_overlay(cx).into_any_element()),
            OverlayKind::DevicesMenu => Some(self.render_devices_overlay(cx).into_any_element()),
            OverlayKind::Manual => Some(self.render_manual_overlay(cx).into_any_element()),
            OverlayKind::CommandPalette => {
                Some(self.render_command_palette_overlay(cx).into_any_element())
            }
            OverlayKind::AddToPlaylist => {
                Some(self.render_add_to_playlist_overlay(cx).into_any_element())
            }
            OverlayKind::CreatePlaylist => {
                Some(self.render_create_playlist_overlay(cx).into_any_element())
            }
            OverlayKind::TrackContextMenu => Some(
                self.render_track_context_menu_overlay(window_size, cx)
                    .into_any_element(),
            ),
            OverlayKind::Visualizer => Some(
                self.render_visualizer_overlay(is_fullscreen, cx)
                    .into_any_element(),
            ),
        }
    }

    /// Figma `Overlay — Spotiflow Title Menu` (`43:1147`, 256px width anchored top-left under `♬ spotiflow ▾`)
    fn render_brand_menu_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let recent_active = self.overlay_cursor == 0;
        let top_active = self.overlay_cursor == 1;

        let menu_row = |id: &'static str,
                        icon_path: &'static str,
                        icon_color: gpui::Rgba,
                        label: &'static str,
                        cmd_hint: &'static str,
                        active: bool,
                        target: NavSection,
                        cx: &mut Context<Self>| {
            let base = div()
                .id(id)
                .w_full()
                .px(px(10.0))
                .py(px(9.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer();

            let styled = if active {
                base.bg(theme.surface_selected)
                    .border_1()
                    .border_color(theme.accent_primary)
            } else {
                base.hover(|s| s.bg(theme.surface_elevated))
            };

            styled
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.focus_handle.focus(window);
                    this.select_section(target.clone(), cx);
                }))
                .child(svg().path(icon_path).size(px(15.0)).text_color(icon_color))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            theme.text_bright
                        } else {
                            theme.text_primary
                        })
                        .child(label),
                )
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(4.0))
                        .bg(theme.surface_elevated)
                        .border_1()
                        .border_color(theme.border_default)
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(11.0))
                        .line_height(px(14.0))
                        .text_color(theme.accent_command)
                        .child(cmd_hint),
                )
        };

        div()
            .id("overlay-backdrop-brand")
            .occlude()
            .absolute()
            .inset_0()
            .on_click(cx.listener(|this, _, _, cx| {
                this.overlay = OverlayKind::None;
                cx.notify();
            }))
            .child(
                div()
                    .id("spotiflow-brand-menu-card")
                    .absolute()
                    .top(px(52.0))
                    .left(px(68.0))
                    .w(px(256.0))
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_strong)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .w_full()
                            .px(px(6.0))
                            .pb(px(4.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_secondary)
                                    .child("SPOTIFLOW MENU"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_subtle)
                                    .child("♬ title ▾"),
                            ),
                    )
                    .child(menu_row(
                        "brand-menu-recent",
                        "icons/clock.svg",
                        theme.accent_connected,
                        "Recently Played",
                        ":recently",
                        recent_active,
                        NavSection::Recent,
                        cx,
                    ))
                    .child(menu_row(
                        "brand-menu-top",
                        "icons/star.svg",
                        theme.accent_secondary,
                        "Top Tracks",
                        ":top",
                        top_active,
                        NavSection::TopTracks,
                        cx,
                    ))
                    .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
                    .child(
                        div()
                            .w_full()
                            .px(px(8.0))
                            .pt(px(4.0))
                            .pb(px(2.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .child("Click ♬ spotiflow ▾ anytime"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_subtle)
                                    .child("Esc"),
                            ),
                    ),
            )
    }

    /// Figma `Overlay — Theme Burger Menu` (`14:1037`, 280px width anchored top-right)
    fn render_theme_burger_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();

        let options = ThemeKind::ALL.into_iter().enumerate().map(|(ix, kind)| {
            let active = self.theme_kind == kind;
            let cursor = self.overlay_cursor == ix;
            let dots = kind.preview_dots();

            let row = div()
                .id(("burger-theme", ix))
                .w_full()
                .px(px(10.0))
                .py(px(9.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer();

            let styled = if cursor || active {
                row.bg(theme.surface_selected)
                    .border_1()
                    .border_color(if cursor {
                        theme.accent_primary
                    } else {
                        theme.border_strong
                    })
            } else {
                row.hover(|s| s.bg(theme.surface_elevated))
            };

            styled
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.set_theme(kind, cx);
                    this.overlay = OverlayKind::None;
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(3.0))
                        .children(
                            dots.into_iter()
                                .map(|c| div().size(px(8.0)).rounded_full().bg(c)),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(if active { 14.0 } else { 13.0 }))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            theme.text_bright
                        } else {
                            theme.text_primary
                        })
                        .child(kind.display_name()),
                )
                .children(active.then(|| {
                    div()
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(11.0))
                        .text_color(theme.accent_primary)
                        .child("✓")
                }))
        });

        div()
            .id("overlay-backdrop-theme")
            .occlude()
            .absolute()
            .inset_0()
            .on_click(cx.listener(|this, _, _, cx| {
                this.overlay = OverlayKind::None;
                cx.notify();
            }))
            .child(
                div()
                    .id("theme-burger-card")
                    .absolute()
                    .top(px(52.0))
                    .right(px(16.0))
                    .w(px(280.0))
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_strong)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .w_full()
                            .px(px(6.0))
                            .pb(px(4.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_secondary)
                                    .child("COLOR SCHEME"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_subtle)
                                    .child(":theme"),
                            ),
                    )
                    .children(options)
                    .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
                    .child(
                        div()
                            .id("burger-open-settings")
                            .w_full()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.surface_elevated))
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.overlay = OverlayKind::None;
                                this.select_section(NavSection::Settings, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .child("Customize in Settings..."),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(theme.text_muted)
                                    .child("→"),
                            ),
                    ),
            )
    }

    /// Figma `Overlay — Command Palette (:)` (`14:1081`, 560px width)
    fn render_command_palette_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let display_cmd = format_with_cursor(&self.command_input, self.command_cursor);

        let filtered_hints = filtered_command_hints(&self.command_input);
        let active_ix = if filtered_hints.is_empty() {
            0
        } else {
            self.overlay_cursor.min(filtered_hints.len() - 1)
        };

        let hint_rows = filtered_hints.into_iter().enumerate().map(|(ix, (syntax, desc, fill))| {
            let is_selected = ix == active_ix;
            let fill_str = fill.to_string();
            div()
                .id(("cmd-hint", ix))
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(6.0))
                .bg(if is_selected {
                    theme.surface_selected
                } else {
                    theme.surface_panel
                })
                .border_1()
                .border_color(if is_selected {
                    theme.accent_primary
                } else {
                    theme.surface_panel
                })
                .hover(|s| s.bg(theme.surface_selected))
                .flex()
                .items_center()
                .gap(px(12.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.command_input = fill_str.clone();
                    this.command_cursor = this.command_input.len();
                    this.command_history_index = None;
                    this.overlay_cursor = 0;
                    cx.notify();
                }))
                .child(
                    div()
                        .w(px(176.0))
                        .font_family(MONO_FONT)
                        .text_size(px(12.0))
                        .text_color(if is_selected {
                            theme.accent_primary
                        } else {
                            theme.text_primary
                        })
                        .child(syntax),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.0))
                        .text_color(if is_selected {
                            theme.text_bright
                        } else {
                            theme.text_muted
                        })
                        .child(desc),
                )
        });

        div()
            .id("overlay-backdrop-cmd")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x00000078))
            .flex()
            .items_start()
            .justify_center()
            .pt(px(110.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_overlays(cx);
            }))
            .child(
                div()
                    .id("cmd-palette-card")
                    .w(px(560.0))
                    .px(px(14.0))
                    .pt(px(14.0))
                    .pb(px(12.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_2()
                    .border_color(theme.accent_command)
                    .shadow_xl()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .w_full()
                            .pl(px(12.0))
                            .pr(px(10.0))
                            .py(px(10.0))
                            .rounded(px(6.0))
                            .bg(theme.surface_canvas)
                            .border_1()
                            .border_color(theme.border_default)
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(13.0))
                                    .text_color(theme.accent_command)
                                    .child(":"),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(13.0))
                                    .text_color(theme.text_bright)
                                    .child(SharedString::from(display_cmd)),
                            )
                            .child(kbd_badge("Enter", &theme)),
                    )
                    .children(hint_rows)
                    .child(
                        div()
                            .w_full()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(4.0))
                            .bg(theme.surface_chrome)
                            .font_family(MONO_FONT)
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child("↑/↓ Select  ·  Tab Autocomplete  ·  Enter Run  ·  Esc Close"),
                    ),
            )
    }

    /// Figma `Overlay — Spotify Connect Devices (d)` (`16:1353`, 310px width anchored top-right)
    fn render_devices_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let (local_status, local_color, local_connected) = match &self.player_connection {
            ConnectionState::Connected { .. } => (
                "Built-in engine · 320 kbps · Active",
                theme.accent_connected,
                true,
            ),
            ConnectionState::Connecting => (
                "Built-in engine · Connecting...",
                theme.accent_secondary,
                false,
            ),
            ConnectionState::Disconnected => (
                "Built-in engine · Click to connect",
                theme.text_muted,
                false,
            ),
            ConnectionState::Error(_) => (
                "Built-in engine · Reconnect",
                theme.accent_liked,
                false,
            ),
        };
        let local_name = SharedString::from(self.device_name.clone());

        let device_rows: Vec<AnyElement> = if self.is_loading_devices && self.devices.is_empty() {
            vec![div()
                .w_full()
                .px(px(10.0))
                .py(px(12.0))
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .child("Scanning Spotify Connect devices...")
                .into_any_element()]
        } else if self.devices.is_empty() {
            vec![div()
                .w_full()
                .px(px(10.0))
                .py(px(10.0))
                .text_size(px(12.0))
                .line_height(px(17.0))
                .text_color(theme.text_muted)
                .child("No external Connect devices found. Open Spotify on another device or use Spotiflow above.")
                .into_any_element()]
        } else {
            self.devices
                .iter()
                .enumerate()
                .map(|(ix, dev)| {
                    let dev_id = dev.id.clone();
                    let dev_name = dev.name.clone();
                    let dev_name_label = SharedString::from(dev.name.clone());
                    let type_badge = match dev.device_type.to_lowercase().as_str() {
                        "computer" => "PC",
                        "smartphone" => "PHONE",
                        "speaker" => "SPK",
                        "tv" => "TV",
                        "tablet" => "TAB",
                        "automobile" => "CAR",
                        _ => "DEV",
                    };
                    let vol_txt = dev
                        .volume_percent
                        .map(|v| format!("{v}%"))
                        .unwrap_or_default();
                    let active = dev.is_active;
                    let cursor = self.overlay_cursor == ix + 1;

                    let base = div()
                        .id(("connect-device-row", ix))
                        .w_full()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(9.0))
                        .cursor_pointer();

                    let styled = if cursor {
                        base.bg(theme.surface_selected)
                            .border_1()
                            .border_color(theme.accent_primary)
                    } else if active {
                        base.bg(theme.surface_selected)
                            .border_1()
                            .border_color(theme.accent_connected)
                    } else {
                        base.hover(|s| s.bg(theme.surface_elevated))
                    };

                    styled
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.overlay = OverlayKind::None;
                            this.status_banner = Some((
                                format!("Transferring playback to '{}'...", dev_name),
                                false,
                            ));
                            this.bridge.send(UiCommand::TransferPlayback {
                                device_id: dev_id.clone(),
                                device_name: dev_name.clone(),
                            });
                            cx.notify();
                        }))
                        .child(
                            div()
                                .size(px(7.0))
                                .rounded_full()
                                .bg(if active {
                                    theme.accent_connected
                                } else {
                                    theme.border_strong
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .line_height(px(17.0))
                                        .font_weight(if active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if active {
                                            theme.text_bright
                                        } else {
                                            theme.text_primary
                                        })
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .child(dev_name_label),
                                )
                                .child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .text_size(px(10.0))
                                        .text_color(if active {
                                            theme.accent_connected
                                        } else {
                                            theme.text_muted
                                        })
                                        .child(if active {
                                            format!("{type_badge} · Active")
                                        } else {
                                            type_badge.to_string()
                                        }),
                                ),
                        )
                        .children((!vol_txt.is_empty()).then(|| {
                            div()
                                .font_family(MONO_FONT)
                                .text_size(px(11.0))
                                .text_color(theme.text_subtle)
                                .child(SharedString::from(vol_txt))
                        }))
                        .into_any_element()
                })
                .collect()
        };

        div()
            .id("overlay-backdrop-devices")
            .occlude()
            .absolute()
            .inset_0()
            .on_click(cx.listener(|this, _, _, cx| {
                this.overlay = OverlayKind::None;
                cx.notify();
            }))
            .child(
                div()
                    .id("devices-picker-card")
                    .absolute()
                    .top(px(52.0))
                    .right(px(64.0))
                    .w(px(316.0))
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_strong)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    // Header row
                    .child(
                        div()
                            .w_full()
                            .px(px(6.0))
                            .pb(px(4.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        svg()
                                            .path("icons/speaker.svg")
                                            .size(px(13.0))
                                            .text_color(theme.accent_connected),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.accent_connected)
                                            .child("SPOTIFY CONNECT"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id("devices-refresh-btn")
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_secondary)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(theme.surface_selected)
                                                    .text_color(theme.text_bright)
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.is_loading_devices = true;
                                                this.bridge.send(UiCommand::LoadDevices);
                                                cx.notify();
                                            }))
                                            .child(if self.is_loading_devices {
                                                "..."
                                            } else {
                                                "↻"
                                            }),
                                    )
                                    .child(kbd_badge("d", &theme)),
                            ),
                    )
                    // Built-in Spotiflow audio engine card
                    .child(
                        div()
                            .id("devices-local-engine")
                            .w_full()
                            .px(px(10.0))
                            .py(px(9.0))
                            .rounded(px(6.0))
                            .bg(if self.overlay_cursor == 0 {
                                theme.surface_selected
                            } else {
                                theme.surface_elevated
                            })
                            .border_1()
                            .border_color(if self.overlay_cursor == 0 {
                                theme.accent_primary
                            } else if local_connected {
                                theme.accent_connected
                            } else {
                                theme.border_default
                            })
                            .flex()
                            .items_center()
                            .gap(px(9.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.surface_selected))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if !local_connected {
                                    this.bridge.send(UiCommand::ConnectPlayer);
                                }
                                this.overlay = OverlayKind::None;
                                cx.notify();
                            }))
                            .child(div().size(px(8.0)).rounded_full().bg(local_color))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_bright)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .child(local_name),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(10.0))
                                            .text_color(local_color)
                                            .child(local_status),
                                    ),
                            ),
                    )
                    .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
                    .child(
                        div()
                            .w_full()
                            .px(px(6.0))
                            .font_family(MONO_FONT)
                            .text_size(px(10.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_muted)
                            .child("AVAILABLE DEVICES"),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .children(device_rows),
                    )
                    .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
                    .child(
                        div()
                            .w_full()
                            .px(px(6.0))
                            .pt(px(2.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .child("Click device to transfer playback"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_subtle)
                                    .child("Esc"),
                            ),
                    ),
            )
    }

    /// Figma `Overlay — Keybindings & Manual (? / :man)` (`59:1337`, 820px centered 2-column modal)
    fn render_manual_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();

        let render_section = |title: &'static str,
                              title_color: gpui::Rgba,
                              rows: &[(&'static str, &'static str)]| {
            let items = rows.iter().map(|(keys, desc)| {
                div()
                    .w_full()
                    .py(px(4.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(theme.surface_canvas)
                            .border_1()
                            .border_color(theme.border_default)
                            .font_family(MONO_FONT)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(11.0))
                            .line_height(px(15.0))
                            .text_color(theme.accent_primary)
                            .whitespace_nowrap()
                            .child(*keys),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.0))
                            .line_height(px(16.0))
                            .text_color(theme.text_primary)
                            .child(*desc),
                    )
            });

            div()
                .w_full()
                .p(px(12.0))
                .rounded(px(6.0))
                .bg(theme.surface_elevated)
                .border_1()
                .border_color(theme.border_subtle)
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .pb(px(4.0))
                        .font_family(MONO_FONT)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(11.0))
                        .text_color(title_color)
                        .child(title),
                )
                .children(items)
        };

        const PLAYBACK_KEYS: [(&str, &str); 12] = [
            ("Space", "Play / Pause current track (:play)"),
            ("n/> · p/<", "Next / Previous track (:next / :prev)"),
            ("h/l · ←/→", "Seek ±10s · Drag scrubber w/ hover time (:seek)"),
            ("+ / - · Wheel", "Volume ±5% · Drag or scroll over volume (:v)"),
            ("m", "Mute / Unmute audio (:mute / :unmute)"),
            ("f · x", "Like (:like) / Dislike track (:dislike)"),
            ("L · W", "Synced Lyrics (:lyrics) · Waveform view (:wave)"),
            ("a", "Toggle endless Smart Queue (:autoplay)"),
            ("s · r", "Shuffle / Repeat (in Lyrics: r refetches LRCLIB)"),
            ("d", "Spotify Connect Devices (j/k+Enter, :devices)"),
            ("F · g", "Instant Flow (:flow) / Seed Radio (Lyrics: g sync)"),
            ("Ctrl+P", "Start / Stop built-in player (:player)"),
        ];

        const NAV_KEYS: [(&str, &str); 12] = [
            ("1 2 3 4 5", "Home · Liked · Playlists · Queue · Recent"),
            (",  (б)", "Open Settings, Tray & Taste Manager (:settings)"),
            ("j / k  ↑↓", "Move cursor (Tracks, Playlists, Lyrics, Menus)"),
            ("P · RMB / ⋯", "Add to playlist (:pl-add) · Track context menu"),
            ("Q · Del", "Queue track (:queue-add) / Remove (Queue/Owned)"),
            ("Shift+J/K", "Reorder Queue (or drag ⋮⋮ handle with mouse)"),
            ("Backspace", "Navigate back (Artist / Album / Lyrics / Wave)"),
            ("h/l · Tab", "Home grid move / Cycle Home filters"),
            ("Enter", "Open / Play track / Seek selected lyric line"),
            ("Shift+Enter", "Play selected Home mix immediately"),
            ("/  Ctrl+K", "Focus Search (←/→, Home/End, Ctrl+Bksp, Ctrl+L)"),
            ("R · t/T · b", "Home refresh / Similar · Themes · Brand menu"),
        ];

        const VIZ_KEYS: [(&str, &str); 9] = [
            ("v", "Toggle fullscreen Audio Visualizer (:viz)"),
            ("1 – 9", "Switch visualizer mode (in Viz)"),
            ("[ / ] h/l ←→", "Prev/Next viz mode · Shift+←/→ seek ±10s"),
            ("q · { / }", "Toggle Normal/Extra · Sync delay ±20ms"),
            ("F11", "Toggle native fullscreen (:fs)"),
            (": · Tab", "Command Palette · Autocomplete command"),
            ("Alt+↑/↓", "Command history (or Ctrl+P/N, ↑ on empty)"),
            ("? · Esc", "Toggle Manual (:man) / Close overlay"),
            ("Ctrl+Q", "Quit Spotiflow (:quit) · Ctrl+Shift+A Auth"),
        ];

        const CMD_KEYS: [(&str, &str); 15] = [
            (":lyrics", "Toggle synced LRCLIB lyrics for active track (L)"),
            (":waveform [on|off]", "Open Waveform view (W) or toggle SQLite recording"),
            (":queue-add", "Add selected track to playback queue (Q)"),
            (":queue-clear", "Clear upcoming tracks from playback queue"),
            (":man", "Open Keybindings & Command Manual (?)"),
            (":discover · :daily", "Open Local Discover Weekly / Daily Mix 01"),
            (":mood <preset>", "focus | energy | chill | night | match"),
            (":autoplay [on|off]", "Toggle Smart Queue (:autoplay now to fill)"),
            (":dislike · :taste", "Hide track (:mute-artist, :undo) / Taste stats"),
            (":devices [name]", "Open Connect picker or transfer directly"),
            (":viz [1-9|extra]", "Launch visualizer, mode, or quality"),
            (":viz sync <ms>", "Adjust speaker-sync delay (default 480)"),
            (":theme <name|next>", "gruvbox-dark | gruvbox-light | redbull-suzuka"),
            (":pl <name|new|delete>", "Jump, :pl new <name>, :pl delete, or :pl-add"),
            (":logout · :auth", "Sign out & clear tokens · Re-auth Spotify"),
        ];

        div()
            .id("overlay-backdrop-manual")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x0000008C))
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .on_click(cx.listener(|this, _, _, cx| {
                this.overlay = OverlayKind::None;
                cx.notify();
            }))
            .child(
                div()
                    .id("manual-modal-card")
                    .w(px(820.0))
                    .max_w_full()
                    .p(px(18.0))
                    .rounded(px(10.0))
                    .bg(theme.surface_panel)
                    .border_2()
                    .border_color(theme.border_strong)
                    .shadow_xl()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    // Header
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .font_family(MONO_FONT)
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_size(px(15.0))
                                                    .text_color(theme.accent_primary)
                                                    .child("SPOTIFLOW MANUAL"),
                                            )
                                            .child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(theme.surface_elevated)
                                                    .border_1()
                                                    .border_color(theme.border_default)
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(10.0))
                                                    .text_color(theme.accent_command)
                                                    .child(":man  ·  ?"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child("Keyboard-first navigation, playback shortcuts & Command Palette reference"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("manual-close-btn")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(theme.surface_elevated)
                                    .border_1()
                                    .border_color(theme.border_default)
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(theme.surface_selected)
                                            .text_color(theme.text_bright)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.overlay = OverlayKind::None;
                                        cx.notify();
                                    }))
                                    .child("Esc ×"),
                            ),
                    )
                    // 2-Column Cheat-Sheet Body
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(12.0))
                                    .child(render_section(
                                        "PLAYBACK & AUDIO",
                                        theme.accent_connected,
                                        &PLAYBACK_KEYS,
                                    ))
                                    .child(render_section(
                                        "NAVIGATION & LIBRARY",
                                        theme.accent_info,
                                        &NAV_KEYS,
                                    )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(12.0))
                                    .child(render_section(
                                        "VISUALIZER & OVERLAYS",
                                        theme.accent_radio,
                                        &VIZ_KEYS,
                                    ))
                                    .child(render_section(
                                        "COMMAND PALETTE (:)",
                                        theme.accent_command,
                                        &CMD_KEYS,
                                    )),
                            ),
                    )
                    // Footer
                    .child(
                        div()
                            .w_full()
                            .pt(px(8.0))
                            .border_t_1()
                            .border_color(theme.border_subtle)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .child("EN & UK keyboard layouts supported (e.g. :рщьу, м, в, і, к, Ctrl+Q quit)"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_subtle)
                                    .child("Press ? or Esc to close"),
                            ),
                    ),
            )
    }

    fn render_add_to_playlist_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let track = self.target_track_for_menu.clone();
        let track_sub = track
            .as_ref()
            .map(|t| format!("{} · {}", t.name, t.artists))
            .unwrap_or_else(|| "Select a playlist".to_string());
        let owned = self.owned_playlists_filtered(&self.playlist_modal_input);
        let active_ix = if owned.is_empty() {
            0
        } else {
            self.overlay_cursor.min(owned.len() - 1)
        };
        let input_display = if self.playlist_modal_input.is_empty() {
            "Filter or create playlist... |".to_string()
        } else {
            format_with_cursor(&self.playlist_modal_input, self.playlist_modal_cursor)
        };
        let input_is_empty = self.playlist_modal_input.is_empty();
        let create_label = if self.playlist_modal_input.trim().is_empty() {
            "+ Create new playlist and add track".to_string()
        } else {
            format!(
                "+ Create \"{}\" and add track",
                self.playlist_modal_input.trim()
            )
        };

        let rows = owned.into_iter().take(8).enumerate().map(|(ix, pl)| {
            let is_selected = ix == active_ix;
            let pl_id = pl.id.clone();
            let pl_name = pl.name.clone();
            let click_track = track.clone();
            div()
                .id(("add-pl-row", ix))
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(8.0))
                .bg(if is_selected {
                    theme.surface_elevated
                } else {
                    theme.surface_canvas
                })
                .border_1()
                .border_color(if is_selected {
                    theme.accent_primary
                } else {
                    theme.surface_canvas
                })
                .hover(|s| s.bg(theme.surface_elevated))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(ref t) = click_track {
                        this.bridge.send(UiCommand::AddTrackToPlaylist {
                            playlist_id: pl_id.clone(),
                            playlist_name: pl_name.clone(),
                            track: t.clone(),
                        });
                    }
                    this.close_overlays(cx);
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(if is_selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(theme.text_primary)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child(SharedString::from(pl.name)),
                        )
                        .when(is_selected, |d| {
                            d.child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_secondary)
                                    .child(format!("Owned · {} tracks", pl.track_count)),
                            )
                        }),
                )
                .child(if is_selected {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .text_size(px(11.0))
                                .text_color(theme.accent_primary)
                                .child("Add"),
                        )
                        .child(kbd_badge("↵", &theme))
                        .into_any_element()
                } else {
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(11.0))
                        .text_color(theme.text_muted)
                        .child(format!("{} tracks", pl.track_count))
                        .into_any_element()
                })
        });

        let create_track = track.clone();
        let create_name_raw = self.playlist_modal_input.trim().to_string();

        div()
            .id("overlay-backdrop-add-playlist")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x0000008C))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_overlays(cx);
            }))
            .child(
                div()
                    .id("add-playlist-modal")
                    .w(px(480.0))
                    .p(px(20.0))
                    .rounded(px(12.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_default)
                    .shadow_xl()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .text_size(px(16.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child("Add to playlist"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .child(SharedString::from(track_sub)),
                                    ),
                            )
                            .child(kbd_badge("Esc", &theme)),
                    )
                    .child(
                        div()
                            .w_full()
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(8.0))
                            .bg(theme.surface_canvas)
                            .border_1()
                            .border_color(theme.border_default)
                            .font_family(MONO_FONT)
                            .text_size(px(12.0))
                            .text_color(if input_is_empty {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .child(SharedString::from(input_display)),
                    )
                    .child(div().flex().flex_col().gap(px(6.0)).children(rows))
                    .child(
                        div()
                            .id("add-pl-create-new")
                            .w_full()
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(8.0))
                            .bg(theme.surface_canvas)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .hover(|s| s.border_color(theme.accent_primary))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                if let Some(ref t) = create_track {
                                    let name = if create_name_raw.is_empty() {
                                        format!("{} Mix", t.name)
                                    } else {
                                        create_name_raw.clone()
                                    };
                                    this.bridge.send(UiCommand::CreatePlaylist {
                                        name,
                                        is_public: false,
                                        initial_track: Some(t.clone()),
                                    });
                                }
                                this.close_overlays(cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_primary)
                                    .child(SharedString::from(create_label)),
                            )
                            .child(kbd_badge("Ctrl+↵", &theme)),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child("↑/↓ move · Enter add · Type to filter · Esc close"),
                    ),
            )
    }

    fn render_create_playlist_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let is_public = self.playlist_create_public;
        let input_empty = self.playlist_modal_input.is_empty();
        let display = if input_empty {
            "Playlist name... |".to_string()
        } else {
            format_with_cursor(&self.playlist_modal_input, self.playlist_modal_cursor)
        };
        let can_submit = !self.playlist_modal_input.trim().is_empty();

        div()
            .id("overlay-backdrop-create-playlist")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x0000008C))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_overlays(cx);
            }))
            .child(
                div()
                    .id("create-playlist-modal")
                    .w(px(460.0))
                    .p(px(20.0))
                    .rounded(px(12.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_default)
                    .shadow_xl()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child("Create playlist"),
                            )
                            .child(kbd_badge("Esc", &theme)),
                    )
                    .child(
                        div()
                            .w_full()
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(8.0))
                            .bg(theme.surface_canvas)
                            .border_1()
                            .border_color(theme.accent_primary)
                            .font_family(MONO_FONT)
                            .text_size(px(13.0))
                            .text_color(if input_empty {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .child(SharedString::from(display)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .p(px(4.0))
                                    .rounded(px(8.0))
                                    .bg(theme.surface_canvas)
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .id("create-pl-private")
                                            .px(px(12.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(if !is_public {
                                                theme.surface_elevated
                                            } else {
                                                rgba(0x00000000)
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(if !is_public {
                                                theme.accent_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.playlist_create_public = false;
                                                cx.notify();
                                            }))
                                            .child("Private"),
                                    )
                                    .child(
                                        div()
                                            .id("create-pl-public")
                                            .px(px(12.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(if is_public {
                                                theme.surface_elevated
                                            } else {
                                                rgba(0x00000000)
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(if is_public {
                                                theme.accent_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.playlist_create_public = true;
                                                cx.notify();
                                            }))
                                            .child("Public"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("create-pl-cancel")
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_canvas)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.close_overlays(cx);
                                            }))
                                            .child("Cancel"),
                                    )
                                    .child(
                                        div()
                                            .id("create-pl-submit")
                                            .px(px(14.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(if can_submit {
                                                theme.accent_primary
                                            } else {
                                                theme.surface_elevated
                                            })
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(if can_submit {
                                                theme.text_on_accent
                                            } else {
                                                theme.text_muted
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.stop_propagation();
                                                let name = this.playlist_modal_input.trim().to_string();
                                                if !name.is_empty() {
                                                    this.bridge.send(UiCommand::CreatePlaylist {
                                                        name,
                                                        is_public: this.playlist_create_public,
                                                        initial_track: None,
                                                    });
                                                    this.close_overlays(cx);
                                                }
                                            }))
                                            .child("Create playlist"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child("Tab toggle visibility · Enter create · Esc cancel"),
                    ),
            )
    }

    fn render_track_context_menu_overlay(
        &self,
        window_size: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let Some(track) = self.target_track_for_menu.clone() else {
            return div().into_any_element();
        };
        let is_liked = self.liked_uris.contains(&track.uri);
        let owned_playlist_id = match &self.active_section {
            NavSection::Playlist { id, .. } if self.is_owned_playlist(id) => Some(id.clone()),
            _ => None,
        };
        let is_queue_removable = self.active_section == NavSection::Queue
            && self.target_track_row_index.map(|i| i >= 1).unwrap_or(false);
        let queue_row_ix = self.target_track_row_index;

        let menu_item = |id: &'static str,
                         label: &'static str,
                         hint: &'static str,
                         danger: bool,
                         on_click: Box<dyn Fn(&mut SpotiflowApp, &mut Context<SpotiflowApp>)>| {
            div()
                .id(id)
                .w_full()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .hover(|s| s.bg(theme.surface_elevated))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    on_click(this, cx);
                }))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(if danger {
                            theme.accent_liked
                        } else {
                            theme.text_primary
                        })
                        .child(label),
                )
                .when(!hint.is_empty(), |d| {
                    d.child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(10.0))
                            .text_color(if danger {
                                theme.accent_liked
                            } else {
                                theme.text_muted
                            })
                            .child(hint),
                    )
                })
        };

        let t_next = track.clone();
        let t_queue = track.clone();
        let t_pl = track.clone();
        let t_radio = track.clone();
        let t_artist = track
            .artists
            .split(',')
            .next()
            .unwrap_or(&track.artists)
            .trim()
            .to_string();
        let t_like_uri = track.uri.clone();
        let t_dislike = track.clone();
        let t_rem_uri = track.uri.clone();
        let t_rem_name = track.name.clone();

        let mut card = div()
            .id("track-context-menu-card")
            .w(px(272.0))
            .p(px(8.0))
            .rounded(px(8.0))
            .bg(theme.surface_panel)
            .border_1()
            .border_color(theme.border_default)
            .shadow_xl()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .on_click(|_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .mb(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(SharedString::from(track.name.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(SharedString::from(track.artists.clone())),
                    ),
            )
            .child(menu_item(
                "ctx-play-next",
                "Play next",
                "Queue top",
                false,
                Box::new(move |this, cx| {
                    this.bridge.send(UiCommand::PlayNext(t_next.clone()));
                    this.close_overlays(cx);
                }),
            ))
            .child(menu_item(
                "ctx-add-queue",
                "Add to queue",
                "Q",
                false,
                Box::new(move |this, cx| {
                    this.bridge
                        .send(UiCommand::AddToQueue(vec![t_queue.clone()]));
                    this.close_overlays(cx);
                }),
            ))
            .child(div().w_full().h(px(1.0)).my(px(4.0)).bg(theme.border_subtle))
            .child(menu_item(
                "ctx-add-playlist",
                "Add to playlist...",
                "P",
                false,
                Box::new(move |this, cx| {
                    this.open_add_to_playlist(t_pl.clone(), cx);
                }),
            ))
            .child(menu_item(
                "ctx-start-radio",
                "Start track radio",
                "g",
                false,
                Box::new(move |this, cx| {
                    this.bridge
                        .send(UiCommand::SeedRadioFromTrack(t_radio.clone()));
                    this.close_overlays(cx);
                }),
            ))
            .child(menu_item(
                "ctx-go-artist",
                "Go to artist",
                "",
                false,
                Box::new(move |this, cx| {
                    this.close_overlays(cx);
                    if !t_artist.is_empty() {
                        this.pending_artist_lookup = true;
                        this.bridge
                            .send(UiCommand::OpenArtistByName(t_artist.clone()));
                        cx.notify();
                    }
                }),
            ))
            .child(div().w_full().h(px(1.0)).my(px(4.0)).bg(theme.border_subtle))
            .child(menu_item(
                "ctx-toggle-like",
                if is_liked {
                    "Remove from Liked"
                } else {
                    "Save to Liked"
                },
                "f",
                false,
                Box::new(move |this, cx| {
                    let save = !is_liked;
                    if save {
                        this.liked_uris.insert(t_like_uri.clone());
                    } else {
                        this.liked_uris.remove(&t_like_uri);
                    }
                    this.bridge.send(UiCommand::ToggleLikeTrack {
                        uri: t_like_uri.clone(),
                        save,
                    });
                    this.close_overlays(cx);
                }),
            ))
            .child(menu_item(
                "ctx-dislike",
                "Hide from recommendations",
                "x",
                false,
                Box::new(move |this, cx| {
                    this.dislike_track(t_dislike.clone(), cx);
                    this.close_overlays(cx);
                }),
            ));

        if is_queue_removable {
            if let Some(ix) = queue_row_ix {
                card = card.child(menu_item(
                    "ctx-remove-queue",
                    "Remove from queue",
                    "Del",
                    true,
                    Box::new(move |this, cx| {
                        this.remove_from_queue(ix, cx);
                        this.close_overlays(cx);
                    }),
                ));
            }
        }

        if let Some(pl_id) = owned_playlist_id {
            card = card.child(menu_item(
                "ctx-remove-playlist",
                "Remove from playlist",
                "Del",
                true,
                Box::new(move |this, cx| {
                    this.bridge.send(UiCommand::RemoveTrackFromPlaylist {
                        playlist_id: pl_id.clone(),
                        track_uri: t_rem_uri.clone(),
                        track_name: t_rem_name.clone(),
                    });
                    this.close_overlays(cx);
                }),
            ));
        }

        let backdrop = div()
            .id("overlay-backdrop-track-ctx")
            .occlude()
            .absolute()
            .inset_0()
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_overlays(cx);
            }));

        if let Some((mx, my)) = self.context_menu_pos {
            let max_left = (f32::from(window_size.width) - 288.0).max(16.0);
            let max_top = (f32::from(window_size.height) - 340.0).max(56.0);
            let left_px = (mx - 240.0).clamp(16.0, max_left);
            let top_px = (my - 20.0).clamp(56.0, max_top);
            backdrop
                .child(div().absolute().left(px(left_px)).top(px(top_px)).child(card))
                .into_any_element()
        } else {
            backdrop
                .bg(rgba(0x00000050))
                .flex()
                .items_center()
                .justify_center()
                .child(card)
                .into_any_element()
        }
    }
}
