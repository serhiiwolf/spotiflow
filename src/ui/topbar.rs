use crate::models::{ConnectionState, NavSection, UiCommand};
use crate::ui::app::{InputMode, OverlayKind, SpotiflowApp};
use crate::ui::components::{chrome_kbd_badge, MONO_FONT};
use gpui::{div, prelude::*, px, rgb, svg, Context, FontWeight, SharedString, WindowControlArea};

impl SpotiflowApp {
    /// Figma `TopBar` (`6:3`, 48px height):
    /// Custom frameless window controls + `♬ spotiflow` + draggable spacers +
    /// centered `QuickSearchCommand` (`/` & `:`) + `DevicePill` + `ThemeBurgerButton` + `SettingsButton`.
    pub fn render_topbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();

        let (device_text, device_color) = match &self.player_connection {
            ConnectionState::Connected { .. } => {
                (format!("{} · 320k", self.device_name), theme.accent_connected)
            }
            ConnectionState::Connecting => ("connecting...".to_string(), theme.accent_secondary),
            ConnectionState::Error(_) => ("player error".to_string(), theme.accent_liked),
            ConnectionState::Disconnected => ("connect player".to_string(), theme.chrome_secondary),
        };

        let search_active = self.input_mode == InputMode::Search;
        let top_bar_text = if search_active {
            if self.search_query.is_empty() {
                "|".to_string()
            } else {
                format!("{}|", self.search_query)
            }
        } else if !self.search_query.is_empty() && self.active_section == NavSection::Search {
            self.search_query.clone()
        } else {
            "Search tracks, playlists, or type : for commands...".to_string()
        };

        let top_bar_is_placeholder = !search_active
            && (self.search_query.is_empty() || self.active_section != NavSection::Search);

        div()
            .flex()
            .flex_col()
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(48.0))
                    .w_full()
                    .px(px(16.0))
                    .gap(px(12.0))
                    .bg(theme.surface_chrome)
                    // Left: Custom Window Controls (Close / Minimize / Maximize) + Brand Logo
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(7.0))
                                    // Red = Close window
                                    .child(
                                        div()
                                            .id("win-btn-close")
                                            .window_control_area(WindowControlArea::Close)
                                            .size(px(12.0))
                                            .rounded_full()
                                            .bg(rgb(0xEA6962))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.8))
                                            .on_click(|_, window, _| {
                                                window.remove_window();
                                            }),
                                    )
                                    // Yellow = Minimize window
                                    .child(
                                        div()
                                            .id("win-btn-min")
                                            .window_control_area(WindowControlArea::Min)
                                            .size(px(12.0))
                                            .rounded_full()
                                            .bg(rgb(0xD8A657))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.8))
                                            .on_click(|_, window, _| {
                                                window.minimize_window();
                                            }),
                                    )
                                    // Green = Maximize / Restore (supports Win11 Snap Layouts)
                                    .child(
                                        div()
                                            .id("win-btn-max")
                                            .window_control_area(WindowControlArea::Max)
                                            .size(px(12.0))
                                            .rounded_full()
                                            .bg(rgb(0xA9B665))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.8))
                                            .on_click(|_, window, _| {
                                                window.zoom_window();
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("brand-logo")
                                    .window_control_area(WindowControlArea::Drag)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(16.0))
                                            .line_height(px(22.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.accent_primary)
                                            .child("♬"),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_size(px(13.0))
                                            .line_height(px(18.0))
                                            .text_color(theme.chrome_text)
                                            .child("spotiflow"),
                                    ),
                            ),
                    )
                    // Draggable left spacer (native Win32 caption drag & double-click zoom)
                    .child(
                        div()
                            .id("topbar-drag-left")
                            .window_control_area(WindowControlArea::Drag)
                            .flex_1()
                            .h_full(),
                    )
                    // Center: QuickSearchCommand (460×32)
                    .child(
                        div()
                            .id("topbar-quick-search")
                            .w(px(460.0))
                            .h(px(32.0))
                            .pl(px(12.0))
                            .pr(px(10.0))
                            .rounded(px(6.0))
                            .bg(theme.chrome_surface)
                            .border_1()
                            .border_color(if search_active {
                                theme.accent_primary
                            } else {
                                theme.chrome_border
                            })
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .cursor_text()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_search_focus(cx);
                            }))
                            .child(
                                svg()
                                    .path("icons/search.svg")
                                    .size(px(14.0))
                                    .text_color(theme.chrome_subtle),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_size(px(12.0))
                                    .line_height(px(16.0))
                                    .text_color(if top_bar_is_placeholder {
                                        theme.chrome_subtle
                                    } else {
                                        theme.chrome_text
                                    })
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(SharedString::from(top_bar_text)),
                            )
                            .child(chrome_kbd_badge("/", &theme))
                            .child(
                                div()
                                    .id("topbar-cmd-badge")
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_command_palette(cx);
                                    }))
                                    .child(chrome_kbd_badge(":", &theme)),
                            ),
                    )
                    // Draggable right spacer
                    .child(
                        div()
                            .id("topbar-drag-right")
                            .window_control_area(WindowControlArea::Drag)
                            .flex_1()
                            .h_full(),
                    )
                    // Right: DevicePill + ThemeBurgerButton + SettingsButton
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("topbar-device-pill")
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .h(px(28.0))
                                    .rounded(px(6.0))
                                    .bg(theme.chrome_surface)
                                    .border_1()
                                    .border_color(theme.chrome_border)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_connected))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if matches!(
                                            this.player_connection,
                                            ConnectionState::Connected { .. }
                                        ) {
                                            this.select_section(NavSection::Settings, cx);
                                        } else {
                                            this.bridge.send(UiCommand::ConnectPlayer);
                                        }
                                    }))
                                    .child(
                                        svg()
                                            .path("icons/speaker.svg")
                                            .size(px(14.0))
                                            .text_color(device_color),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .line_height(px(16.0))
                                            .text_color(device_color)
                                            .child(SharedString::from(device_text)),
                                    ),
                            )
                            .child(
                                div()
                                    .id("topbar-theme-burger")
                                    .size(px(30.0))
                                    .rounded(px(6.0))
                                    .bg(theme.chrome_elevated)
                                    .border_1()
                                    .border_color(if self.overlay == OverlayKind::ThemeMenu {
                                        theme.accent_primary
                                    } else {
                                        theme.chrome_border
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.overlay = if this.overlay == OverlayKind::ThemeMenu {
                                            OverlayKind::None
                                        } else {
                                            OverlayKind::ThemeMenu
                                        };
                                        cx.notify();
                                    }))
                                    .child(
                                        svg()
                                            .path("icons/burger.svg")
                                            .size(px(15.0))
                                            .text_color(theme.chrome_text),
                                    ),
                            )
                            .child(
                                div()
                                    .id("topbar-settings-btn")
                                    .size(px(30.0))
                                    .rounded(px(6.0))
                                    .bg(theme.chrome_elevated)
                                    .border_1()
                                    .border_color(if self.active_section == NavSection::Settings {
                                        theme.accent_primary
                                    } else {
                                        theme.chrome_border
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.select_section(NavSection::Settings, cx);
                                    }))
                                    .child(
                                        svg()
                                            .path("icons/gear.svg")
                                            .size(px(15.0))
                                            .text_color(theme.chrome_text),
                                    ),
                            ),
                    ),
            )
            // TopDivider (1px subtle or 2px crimson accent on Red Bull Suzuka)
            .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
    }
}
