use crate::models::NavSection;
use crate::ui::app::{OverlayKind, SpotiflowApp};
use crate::ui::components::{kbd_badge, MONO_FONT};
use crate::ui::theme::ThemeKind;
use gpui::{div, prelude::*, px, rgba, svg, AnyElement, Context, FontWeight, SharedString};

const COMMAND_HINTS: [(&str, &str, &str); 8] = [
    (":viz [1-11]", "Open fullscreen real-time audio visualizer overlay", "viz"),
    (":theme <scheme>", "Switch color scheme (gruvbox-dark | gruvbox-light | redbull-suzuka)", "theme "),
    (":pl <query>", "Jump to playlist by name or open Playlists", "pl "),
    (":recently", "Open Recently Played tracks history", "recently"),
    (":top", "Open your Top Tracks ranking", "top"),
    (":similar <count>", "Queue radio tracks matching current song", "similar 5"),
    (":v <0-100 | +10>", "Set or adjust playback volume", "v "),
    (":player start|stop", "Connect or stop built-in librespot audio engine", "player start"),
];

impl SpotiflowApp {
    pub fn render_overlay(
        &self,
        is_fullscreen: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match self.overlay {
            OverlayKind::None => None,
            OverlayKind::BrandMenu => Some(self.render_brand_menu_overlay(cx).into_any_element()),
            OverlayKind::ThemeMenu => Some(self.render_theme_burger_overlay(cx).into_any_element()),
            OverlayKind::CommandPalette => {
                Some(self.render_command_palette_overlay(cx).into_any_element())
            }
            OverlayKind::Visualizer => Some(
                self.render_visualizer_overlay(is_fullscreen, cx)
                    .into_any_element(),
            ),
        }
    }

    /// Figma `Overlay — Spotiflow Title Menu` (`43:1147`, 256px width anchored top-left under `♬ spotiflow ▾`)
    fn render_brand_menu_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let recent_active = self.active_section == NavSection::Recent;
        let top_active = self.active_section == NavSection::TopTracks;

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

            let styled = if active {
                row.bg(theme.surface_selected)
                    .border_1()
                    .border_color(theme.accent_primary)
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
        let display_cmd = format!("{}|", self.command_input);

        let hint_rows = COMMAND_HINTS.iter().enumerate().map(|(ix, (syntax, desc, fill))| {
            let is_first = ix == 0;
            let fill_str = (*fill).to_string();
            div()
                .id(("cmd-hint", ix))
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(4.0))
                .bg(if is_first {
                    theme.surface_selected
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
                    cx.notify();
                }))
                .child(
                    div()
                        .w(px(170.0))
                        .font_family(MONO_FONT)
                        .text_size(px(12.0))
                        .text_color(if is_first {
                            theme.accent_primary
                        } else {
                            theme.accent_secondary
                        })
                        .child(*syntax),
                )
                .child(
                    div()
                        .flex_1()
                        .text_size(px(12.0))
                        .text_color(if is_first {
                            theme.text_bright
                        } else {
                            theme.text_muted
                        })
                        .child(*desc),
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
                    .children(hint_rows),
            )
    }
}
