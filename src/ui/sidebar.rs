use crate::models::{NavSection, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::components::{cover_thumbnail, kbd_badge, MONO_FONT};
use gpui::{div, prelude::*, px, svg, uniform_list, Context, FontWeight, SharedString};

impl SpotiflowApp {
    /// Figma `Sidebar` (`6:40`, 260px width):
    /// `LIBRARY` items (`1 — Home`, `2 — Liked Songs`, `3 — Playlists`) with distinct SVG icons +
    /// `PLAYLISTS` `46px` rows with 30×30 covers.
    pub fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();

        let nav_row = |id: &'static str,
                       icon_path: &'static str,
                       active_icon_color: gpui::Rgba,
                       label: &'static str,
                       shortcut: &'static str,
                       active: bool,
                       target: NavSection,
                       cx: &mut Context<Self>| {
            let base = div()
                .id(id)
                .h(px(32.0))
                .w_full()
                .px(px(12.0))
                .rounded(px(8.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer();

            let styled = if active {
                base.bg(theme.surface_selected)
                    .border_1()
                    .border_color(theme.border_default)
            } else {
                base.hover(|s| s.bg(theme.surface_elevated))
            };

            styled
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_section(target.clone(), cx);
                }))
                .child(svg().path(icon_path).size(px(16.0)).text_color(if active {
                    active_icon_color
                } else {
                    theme.text_muted
                }))
                .child(
                    div()
                        .flex_1()
                        .text_size(px(if active { 14.0 } else { 13.0 }))
                        .line_height(px(if active { 20.0 } else { 18.0 }))
                        .font_weight(if active {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            theme.text_bright
                        } else {
                            theme.text_secondary
                        })
                        .child(label),
                )
                .child(kbd_badge(shortcut, &theme))
        };

        let is_playlists_active = matches!(
            self.active_section,
            NavSection::PlaylistsOverview | NavSection::Playlist { .. }
        );
        let playlists_count = self.playlists.len();

        div()
            .flex()
            .flex_row()
            .h_full()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w(px(248.0))
                    .h_full()
                    .bg(theme.surface_panel)
                    .px(px(12.0))
                    .py(px(16.0))
                    .gap(px(20.0))
                    // Library section (1..3)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .w_full()
                            .child(
                                div()
                                    .px(px(12.0))
                                    .pb(px(4.0))
                                    .text_size(px(12.0))
                                    .line_height(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_muted)
                                    .child("Library"),
                            )
                            .child(nav_row(
                                "nav-1-home",
                                "icons/nav_home.svg",
                                theme.accent_primary,
                                "Home",
                                "1",
                                self.active_section == NavSection::Home,
                                NavSection::Home,
                                cx,
                            ))
                            .child(nav_row(
                                "nav-2-liked",
                                "icons/nav_liked.svg",
                                theme.accent_liked,
                                "Liked Songs",
                                "2",
                                self.active_section == NavSection::LikedSongs,
                                NavSection::LikedSongs,
                                cx,
                            ))
                            .child(nav_row(
                                "nav-3-playlists",
                                "icons/nav_playlists.svg",
                                theme.accent_primary,
                                "Playlists",
                                "3",
                                is_playlists_active,
                                NavSection::PlaylistsOverview,
                                cx,
                            ))
                            .when_some(
                                match &self.active_section {
                                    NavSection::Artist { name, .. } => Some(name.clone()),
                                    _ => None,
                                },
                                |d, artist_name| {
                                    d.child(
                                        div()
                                            .id("nav-active-artist")
                                            .h(px(32.0))
                                            .w_full()
                                            .px(px(12.0))
                                            .rounded(px(8.0))
                                            .bg(theme.surface_selected)
                                            .border_1()
                                            .border_color(theme.accent_primary)
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .w(px(6.0))
                                                    .h(px(6.0))
                                                    .rounded_full()
                                                    .bg(theme.accent_primary)
                                                    .flex_shrink_0(),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w(px(0.0))
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_bright)
                                                    .child(artist_name),
                                            )
                                            .child(
                                                div()
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(11.0))
                                                    .text_color(theme.accent_primary)
                                                    .child("Artist"),
                                            ),
                                    )
                                },
                            ),
                    )
                    // SidebarDivider
                    .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
                    // PLAYLISTS section
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h(px(0.0))
                            .gap(px(6.0))
                            .w_full()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .w_full()
                                    .px(px(12.0))
                                .child(
                                        div()
                                            .text_size(px(12.0))
                                            .line_height(px(16.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_muted)
                                            .child("Playlists"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .id("sidebar-create-playlist")
                                                    .size(px(18.0))
                                                    .rounded(px(4.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(14.0))
                                                    .text_color(theme.text_muted)
                                                    .hover(|s| {
                                                        s.bg(theme.surface_elevated)
                                                            .text_color(theme.accent_primary)
                                                    })
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.focus_handle.focus(window);
                                                        this.open_create_playlist(cx);
                                                    }))
                                                    .child("+"),
                                            )
                                            .child(
                                                div()
                                                    .id("sidebar-refresh-playlists")
                                                    .size(px(18.0))
                                                    .rounded(px(4.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(theme.surface_elevated))
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.bridge.send(UiCommand::LoadPlaylists);
                                                    }))
                                                    .child(
                                                        svg()
                                                            .path("icons/refresh.svg")
                                                            .size(px(14.0))
                                                            .text_color(theme.text_muted),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .overflow_hidden()
                                    .child(if playlists_count == 0 {
                                        div()
                                            .py(px(8.0))
                                            .text_size(px(12.0))
                                            .text_color(theme.text_muted)
                                            .child("Connect Spotify in ⚙ Settings to load playlists.")
                                            .into_any_element()
                                    } else {
                                        uniform_list(
                                            "sidebar-playlists",
                                            playlists_count,
                                            cx.processor(
                                                move |this,
                                                      range: std::ops::Range<usize>,
                                                      _window,
                                                      cx| {
                                                    let theme = this.theme();
                                                    range
                                                        .map(|ix| {
                                                            let p = &this.playlists[ix];
                                                            let is_active = matches!(
                                                                &this.active_section,
                                                                NavSection::Playlist { id, .. } if id == &p.id
                                                            );
                                                            let id = p.id.clone();
                                                            let name = p.name.clone();
                                                            let label =
                                                                SharedString::from(p.name.clone());
                                                            let count_text = SharedString::from(
                                                                format!("{} tracks", p.track_count),
                                                            );
                                                            let cached_cover = p
                                                                .cover_url
                                                                .as_deref()
                                                                .and_then(|u| {
                                                                    this.cover_paths.get(u).cloned()
                                                                });
                                                            let swatch = theme.swatch_for_index(ix);

                                                            div()
                                                                .id(("playlist-row", ix))
                                                                .w_full()
                                                                .h(px(46.0))
                                                                .px(px(8.0))
                                                                .rounded(px(6.0))
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(10.0))
                                                                .cursor_pointer()
                                                                .bg(if is_active {
                                                                    theme.surface_elevated
                                                                } else {
                                                                    theme.surface_panel
                                                                })
                                                                .hover(|s| {
                                                                    s.bg(theme.surface_elevated)
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.select_section(
                                                                            NavSection::Playlist {
                                                                                id: id.clone(),
                                                                                name: name.clone(),
                                                                            },
                                                                            cx,
                                                                        );
                                                                    },
                                                                ))
                                                                .child(cover_thumbnail(
                                                                    cached_cover,
                                                                    30.0,
                                                                    4.0,
                                                                    swatch,
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .flex_1()
                                                                        .min_w(px(0.0))
                                                                        .flex()
                                                                        .flex_col()
                                                                        .gap(px(2.0))
                                                                        .overflow_hidden()
                                                                        .child(
                                                                            div()
                                                                                .text_size(px(13.0))
                                                                                .line_height(px(
                                                                                    18.0,
                                                                                ))
                                                                                .text_color(
                                                                                    if is_active {
                                                                                        theme.accent_primary
                                                                                    } else {
                                                                                        theme.text_primary
                                                                                    },
                                                                                )
                                                                                .whitespace_nowrap()
                                                                                .overflow_hidden()
                                                                                .child(label),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .font_family(
                                                                                    MONO_FONT,
                                                                                )
                                                                                .text_size(px(12.0))
                                                                                .line_height(px(
                                                                                    16.0,
                                                                                ))
                                                                                .text_color(
                                                                                    theme.text_muted,
                                                                                )
                                                                                .whitespace_nowrap()
                                                                                .overflow_hidden()
                                                                                .child(count_text),
                                                                        ),
                                                                )
                                                        })
                                                        .collect()
                                                },
                                            ),
                                        )
                                        .track_scroll(self.playlist_scroll.clone())
                                        .h_full()
                                        .into_any_element()
                                    }),
                            ),
                    ),
            )
            // SidebarRightBorder (1px)
            .child(div().w(px(1.0)).h_full().bg(theme.border_subtle))
    }
}
