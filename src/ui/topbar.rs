use crate::models::{ConnectionState, NavSection};
use crate::ui::app::{InputMode, OverlayKind, SpotiflowApp};
use crate::ui::components::{chrome_kbd_badge, MONO_FONT};
use gpui::{div, prelude::*, px, svg, Context, FontWeight, SharedString, WindowControlArea};

impl SpotiflowApp {
    /// Figma `TopBar` (`6:3`, 48px height):
    /// Custom frameless window controls + `♬ spotiflow` + draggable empty spaces +
    /// centered `QuickSearchCommand` (`/` & `:`) + `DevicePill` + `ThemeBurgerButton` + `SettingsButton`.
    pub fn render_topbar(&self, is_maximized: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        // Reserve 6px along top/left/right edges when windowed so Win32 resize handles
        // (`HTTOP`, `HTLEFT`, `HTRIGHT`, `HTTOPLEFT`, `HTTOPRIGHT`) work cleanly.
        let edge_inset = if is_maximized { px(0.0) } else { px(6.0) };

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
            "Search or :command".to_string()
        };

        let top_bar_is_placeholder = !search_active
            && (self.search_query.is_empty() || self.active_section != NavSection::Search);

        div()
            .flex()
            .flex_col()
            .w_full()
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .h(px(48.0))
                    .w_full()
                    .px(px(16.0))
                    .gap(px(12.0))
                    .bg(theme.surface_chrome)
                    // Background caption drag layer across all empty spaces in TopBar
                    // (supports native Win32 drag, Aero Snap, and double-click maximize/restore)
                    .child(
                        div()
                            .id("topbar-drag-region")
                            .window_control_area(WindowControlArea::Drag)
                            .absolute()
                            .top(edge_inset)
                            .left(edge_inset)
                            .right(edge_inset)
                            .bottom(px(0.0)),
                    )
                    // Left: Brand Logo (`Flow Bars` SVG + `spotiflow ▾`)
                    .child(
                        div()
                            .id("topbar-brand-menu")
                            .occlude()
                            .px(px(8.0))
                            .py(px(4.0))
                            .h(px(32.0))
                            .rounded(px(8.0))
                            .bg(theme.chrome_surface)
                            .border_1()
                            .border_color(if self.overlay == OverlayKind::BrandMenu {
                                theme.accent_primary
                            } else {
                                theme.chrome_border
                            })
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(theme.accent_primary))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.focus_handle.focus(window);
                                this.toggle_brand_menu(cx);
                            }))
                            .child(
                                svg()
                                    .path("icons/logo_mark.svg")
                                    .size(px(16.0))
                                    .text_color(theme.accent_primary),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(13.0))
                                    .line_height(px(18.0))
                                    .text_color(theme.chrome_text)
                                    .child("spotiflow"),
                            )
                            .child(
                                svg()
                                    .path("icons/chevron_down.svg")
                                    .size(px(10.0))
                                    .text_color(theme.chrome_subtle),
                            ),
                    )
                    // Left flexible spacer (empty space drags via `topbar-drag-region`)
                    .child(div().flex_1().min_w(px(8.0)))
                    // Center: QuickSearchCommand (460×32, shrinks gracefully on compact windows)
                    .child(
                        div()
                            .id("topbar-quick-search")
                            .occlude()
                            .w(px(460.0))
                            .min_w(px(180.0))
                            .flex_shrink()
                            .h(px(32.0))
                            .pl(px(12.0))
                            .pr(px(8.0))
                            .rounded(px(8.0))
                            .bg(theme.chrome_surface)
                            .border_1()
                            .border_color(if search_active {
                                theme.accent_primary
                            } else {
                                theme.chrome_border
                            })
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_text()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.focus_handle.focus(window);
                                this.open_search_focus(cx);
                            }))
                            .child(
                                svg()
                                    .path("icons/search.svg")
                                    .size(px(14.0))
                                    .text_color(if search_active {
                                        theme.accent_info
                                    } else {
                                        theme.chrome_subtle
                                    }),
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
                            .when(!self.search_query.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("topbar-search-clear")
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .text_size(px(12.0))
                                        .text_color(theme.chrome_subtle)
                                        .hover(|s| s.text_color(theme.chrome_text))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.focus_handle.focus(window);
                                            this.clear_search(cx);
                                        }))
                                        .child("×"),
                                )
                            })
                            .child(chrome_kbd_badge("/", &theme))
                            .child(
                                div()
                                    .id("topbar-cmd-badge")
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.focus_handle.focus(window);
                                        this.open_command_palette(cx);
                                    }))
                                    .child(chrome_kbd_badge(":", &theme)),
                            ),
                    )
                    // Right flexible spacer (empty space drags via `topbar-drag-region`)
                    .child(div().flex_1().min_w(px(8.0)))
                    // Right: DevicePill + ThemeBurgerButton + SettingsButton + Native Windows Caption Controls
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("topbar-device-pill")
                                    .occlude()
                                    .px(px(12.0))
                                    .h(px(32.0))
                                    .rounded(px(8.0))
                                    .bg(theme.chrome_surface)
                                    .border_1()
                                    .border_color(if self.overlay == OverlayKind::DevicesMenu {
                                        theme.accent_connected
                                    } else {
                                        theme.chrome_border
                                    })
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_connected))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_devices_menu(cx);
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
                                    .occlude()
                                    .size(px(32.0))
                                    .rounded(px(8.0))
                                    .bg(theme.chrome_surface)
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
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_theme_menu(cx);
                                    }))
                                    .child(
                                        svg()
                                            .path("icons/burger.svg")
                                            .size(px(15.0))
                                            .text_color(theme.chrome_secondary),
                                    ),
                            )
                            .child(
                                div()
                                    .id("topbar-settings-btn")
                                    .occlude()
                                    .size(px(32.0))
                                    .rounded(px(8.0))
                                    .bg(theme.chrome_surface)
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
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.select_section(NavSection::Settings, cx);
                                    }))
                                    .child(
                                        svg()
                                            .path("icons/gear.svg")
                                            .size(px(15.0))
                                            .text_color(theme.chrome_secondary),
                                    ),
                            )
                            .child(div().w(px(1.0)).h(px(16.0)).bg(theme.chrome_border))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    // Minimize (native Win32 HTMINBUTTON)
                                    .child(
                                        div()
                                            .id("win-btn-min")
                                            .window_control_area(WindowControlArea::Min)
                                            .occlude()
                                            .size(px(32.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.chrome_subtle)
                                            .hover(|s| {
                                                s.bg(theme.chrome_elevated)
                                                    .text_color(theme.chrome_text)
                                            })
                                            .child("─"),
                                    )
                                    // Maximize / Restore (native Win32 HTMAXBUTTON + Snap Layouts)
                                    .child(
                                        div()
                                            .id("win-btn-max")
                                            .window_control_area(WindowControlArea::Max)
                                            .occlude()
                                            .size(px(32.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.chrome_subtle)
                                            .hover(|s| {
                                                s.bg(theme.chrome_elevated)
                                                    .text_color(theme.chrome_text)
                                            })
                                            .child("□"),
                                    )
                                    // Close (native Win32 HTCLOSE)
                                    .child(
                                        div()
                                            .id("win-btn-close")
                                            .window_control_area(WindowControlArea::Close)
                                            .occlude()
                                            .size(px(32.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .font_family(MONO_FONT)
                                            .text_size(px(13.0))
                                            .text_color(theme.chrome_subtle)
                                            .hover(|s| {
                                                s.bg(theme.accent_liked)
                                                    .text_color(theme.text_on_accent)
                                            })
                                            .child("×"),
                                    ),
                            ),
                    ),
            )
            // TopDivider (1px subtle or accent border)
            .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
    }
}
