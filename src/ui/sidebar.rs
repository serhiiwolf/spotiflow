use crate::models::{ConnectionState, NavSection, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::theme::Theme;
use gpui::{div, prelude::*, px, uniform_list, Context, SharedString};

impl SpotiflowApp {
    pub fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (status_color, status_label) = match &self.player_connection {
            ConnectionState::Connected { username } => {
                (Theme::accent(), format!("Connect: {username}"))
            }
            ConnectionState::Connecting => (Theme::warning(), "Підключення...".to_string()),
            ConnectionState::Error(_) => (Theme::danger(), "Помилка плеєра".to_string()),
            ConnectionState::Disconnected => {
                (Theme::text_muted(), "Плеєр не підключено".to_string())
            }
        };

        let nav_item = |id: &'static str,
                        label: SharedString,
                        active: bool,
                        target: NavSection,
                        cx: &mut Context<Self>| {
            div()
                .id(id)
                .px_3()
                .py_2()
                .rounded_md()
                .cursor_pointer()
                .text_sm()
                .bg(if active {
                    Theme::bg_surface()
                } else {
                    Theme::bg_sidebar()
                })
                .text_color(if active {
                    Theme::text_primary()
                } else {
                    Theme::text_secondary()
                })
                .hover(|s| {
                    s.bg(Theme::bg_surface_hover())
                        .text_color(Theme::text_primary())
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_section(target.clone(), cx);
                }))
                .child(label)
        };

        let liked_label = if self.liked_total > 0 {
            SharedString::from(format!("Улюблені ({})", self.liked_total))
        } else {
            SharedString::from("Улюблені треки")
        };

        let playlists_count = self.playlists.len();

        div()
            .flex()
            .flex_col()
            .w(px(252.0))
            .h_full()
            .bg(Theme::bg_sidebar())
            .border_r_1()
            .border_color(Theme::border())
            .p_3()
            .gap_3()
            // Brand header
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_2()
                    .pb_2()
                    .border_b_1()
                    .border_color(Theme::border())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().size(px(10.0)).rounded_full().bg(Theme::accent()))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child("Spotiflow"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(Theme::text_muted())
                                    .child("GPUI"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(Theme::text_secondary())
                            .child(div().size(px(7.0)).rounded_full().bg(status_color))
                            .child(SharedString::from(status_label)),
                    ),
            )
            // Primary navigation
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(nav_item(
                        "nav-home",
                        SharedString::from("Головна / Підключення"),
                        self.active_section == NavSection::Home,
                        NavSection::Home,
                        cx,
                    ))
                    .child(nav_item(
                        "nav-liked",
                        liked_label,
                        self.active_section == NavSection::LikedSongs,
                        NavSection::LikedSongs,
                        cx,
                    ))
                    .child(nav_item(
                        "nav-recent",
                        SharedString::from("Нещодавні"),
                        self.active_section == NavSection::Recent,
                        NavSection::Recent,
                        cx,
                    ))
                    .child(nav_item(
                        "nav-search",
                        SharedString::from("Пошук  (/ або Ctrl+K)"),
                        self.active_section == NavSection::Search,
                        NavSection::Search,
                        cx,
                    )),
            )
            // Playlists section header
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(Theme::border())
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(Theme::text_muted())
                            .child(format!("ПЛЕЙЛІСТИ ({playlists_count})")),
                    )
                    .child(
                        div()
                            .id("refresh-playlists")
                            .text_xs()
                            .text_color(Theme::text_secondary())
                            .cursor_pointer()
                            .hover(|s| s.text_color(Theme::accent()))
                            .on_click(cx.listener(|this, _, _, _| {
                                this.bridge.send(UiCommand::LoadPlaylists);
                            }))
                            .child("Оновити"),
                    ),
            )
            // Virtualized playlist list
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(if playlists_count == 0 {
                        div()
                            .px_2()
                            .py_2()
                            .text_xs()
                            .text_color(Theme::text_muted())
                            .child("Підключіть Web API, щоб побачити свої плейлісти.")
                            .into_any_element()
                    } else {
                        uniform_list(
                            "sidebar-playlists",
                            playlists_count,
                            cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                                range
                                    .map(|ix| {
                                        let p = &this.playlists[ix];
                                        let is_active = matches!(
                                            &this.active_section,
                                            NavSection::Playlist { id, .. } if id == &p.id
                                        );
                                        let id = p.id.clone();
                                        let name = p.name.clone();
                                        let label = SharedString::from(p.name.clone());
                                        let count = p.track_count;

                                        div()
                                            .id(("playlist-row", ix))
                                            .h(px(32.0))
                                            .px_2()
                                            .rounded_md()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .cursor_pointer()
                                            .bg(if is_active {
                                                Theme::bg_surface()
                                            } else {
                                                Theme::bg_sidebar()
                                            })
                                            .text_color(if is_active {
                                                Theme::accent()
                                            } else {
                                                Theme::text_secondary()
                                            })
                                            .hover(|s| {
                                                s.bg(Theme::bg_surface_hover())
                                                    .text_color(Theme::text_primary())
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.select_section(
                                                    NavSection::Playlist {
                                                        id: id.clone(),
                                                        name: name.clone(),
                                                    },
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .text_sm()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .child(label),
                                            )
                                            .children((count > 0).then(|| {
                                                div()
                                                    .text_xs()
                                                    .text_color(Theme::text_muted())
                                                    .child(format!("{count}"))
                                            }))
                                    })
                                    .collect()
                            }),
                        )
                        .track_scroll(self.playlist_scroll.clone())
                        .h_full()
                        .into_any_element()
                    }),
            )
    }
}
