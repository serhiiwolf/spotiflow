use crate::models::{ConnectionState, NavSection, UiCommand};
use crate::ui::app::{ActiveInput, SpotiflowApp};
use crate::ui::theme::Theme;
use gpui::{div, prelude::*, px, uniform_list, Context, SharedString};

impl SpotiflowApp {
    pub fn render_content(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let banner = self.status_banner.as_ref().map(|(msg, is_err)| {
            let msg = SharedString::from(msg.clone());
            let border = if *is_err {
                Theme::danger()
            } else {
                Theme::accent()
            };
            div()
                .mx_5()
                .mt_4()
                .px_3()
                .py_2()
                .rounded_md()
                .bg(Theme::bg_surface())
                .border_1()
                .border_color(border)
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(div().text_xs().text_color(Theme::text_primary()).child(msg))
                .child(
                    div()
                        .id("dismiss-banner")
                        .text_xs()
                        .text_color(Theme::text_muted())
                        .cursor_pointer()
                        .hover(|s| s.text_color(Theme::text_primary()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.status_banner = None;
                            cx.notify();
                        }))
                        .child("✕"),
                )
        });

        let body = match &self.active_section {
            NavSection::Home => self.render_home(cx).into_any_element(),
            NavSection::LikedSongs => self
                .render_track_collection("Улюблені треки", cx)
                .into_any_element(),
            NavSection::Recent => self
                .render_track_collection("Нещодавно прослухані", cx)
                .into_any_element(),
            NavSection::Playlist { name, .. } => {
                let title = name.clone();
                self.render_track_collection(&title, cx).into_any_element()
            }
            NavSection::Search => self.render_search(cx).into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(Theme::bg_base())
            .children(banner)
            .child(body)
    }

    fn render_home(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let player_status = match &self.player_connection {
            ConnectionState::Connected { username } => {
                format!(
                    "Підключено як {username}. Пристрій «{}» доступний у Spotify Connect.",
                    self.device_name
                )
            }
            ConnectionState::Connecting => {
                "Виконується підключення до серверів Spotify...".to_string()
            }
            ConnectionState::Error(e) => format!("Помилка: {e}"),
            ConnectionState::Disconnected => {
                "Авторизуйтесь один раз через браузер (OAuth PKCE) — облікові дані закешуються локально."
                    .to_string()
            }
        };

        let web_api_status = if let Some(user) = &self.web_api_user {
            format!("Підключено до Web API як {user}. Бібліотека, плейлісти та пошук активні.")
        } else if self.has_client_id {
            "SPOTIFY_CLIENT_ID знайдено в .env. Натисніть кнопку нижче для авторизації бібліотеки."
                .to_string()
        } else {
            "Створіть .env із SPOTIFY_CLIENT_ID (див. .env.example), щоб завантажувати плейлісти та шукати треки."
                .to_string()
        };

        let uri_focused = self.active_input == ActiveInput::QuickUri;
        let uri_display = if self.quick_uri_input.is_empty() {
            if uri_focused {
                "|".to_string()
            } else {
                "Вставте посилання open.spotify.com/track/... або spotify:playlist:... (Ctrl+V)"
                    .to_string()
            }
        } else if uri_focused {
            format!("{}|", self.quick_uri_input)
        } else {
            self.quick_uri_input.clone()
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .p_6()
            .gap_5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Spotiflow — нативний Spotify на Rust + GPUI"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(Theme::text_secondary())
                            .child("DirectX 11 рендеринг без Chromium • нативний звук WASAPI (librespot) • SQLite кеш"),
                    ),
            )
            // Connection cards
            .child(
                div()
                    .flex()
                    .gap_4()
                    // Card 1: Native Audio Engine
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .bg(Theme::bg_surface())
                            .border_1()
                            .border_color(Theme::border())
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("1. Аудіо-ядро (librespot + Spotify Connect)"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(Theme::text_secondary())
                                    .child(SharedString::from(player_status)),
                            )
                            .child(
                                div()
                                    .id("btn-connect-player")
                                    .px_4()
                                    .py_2()
                                    .rounded_full()
                                    .bg(Theme::accent())
                                    .text_color(Theme::bg_base())
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(Theme::accent_hover()))
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.bridge.send(UiCommand::ConnectPlayer);
                                    }))
                                    .child(match self.player_connection {
                                        ConnectionState::Connected { .. } => "Перепідключити плеєр",
                                        ConnectionState::Connecting => "Підключення...",
                                        _ => "Підключити плеєр",
                                    }),
                            ),
                    )
                    // Card 2: Spotify Web API
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p_4()
                            .rounded_lg()
                            .bg(Theme::bg_surface())
                            .border_1()
                            .border_color(Theme::border())
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("2. Бібліотека і Пошук (Spotify Web API)"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(Theme::text_secondary())
                                    .child(SharedString::from(web_api_status)),
                            )
                            .child(
                                div()
                                    .id("btn-connect-webapi")
                                    .px_4()
                                    .py_2()
                                    .rounded_full()
                                    .bg(Theme::bg_surface_hover())
                                    .border_1()
                                    .border_color(Theme::border())
                                    .text_color(Theme::text_primary())
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(Theme::accent()))
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.bridge.send(UiCommand::ConnectWebApi);
                                    }))
                                    .child(if self.web_api_user.is_some() {
                                        "Оновити авторизацію Web API"
                                    } else {
                                        "Підключити Web API"
                                    }),
                            ),
                    ),
            )
            // Quick URI playback box
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_4()
                    .rounded_lg()
                    .bg(Theme::bg_surface())
                    .border_1()
                    .border_color(Theme::border())
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Швидкий запуск за посиланням або Spotify URI"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .id("quick-uri-input")
                                    .flex_1()
                                    .px_3()
                                    .py_2()
                                    .rounded_md()
                                    .bg(Theme::bg_base())
                                    .border_1()
                                    .border_color(if uri_focused {
                                        Theme::accent()
                                    } else {
                                        Theme::border()
                                    })
                                    .text_sm()
                                    .text_color(if self.quick_uri_input.is_empty() && !uri_focused {
                                        Theme::text_muted()
                                    } else {
                                        Theme::text_primary()
                                    })
                                    .cursor_text()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_input = ActiveInput::QuickUri;
                                        cx.notify();
                                    }))
                                    .child(SharedString::from(uri_display)),
                            )
                            .child(
                                div()
                                    .id("btn-play-uri")
                                    .px_4()
                                    .py_2()
                                    .rounded_md()
                                    .bg(Theme::accent())
                                    .text_color(Theme::bg_base())
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(Theme::accent_hover()))
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.submit_quick_uri();
                                    }))
                                    .child("Грати"),
                            ),
                    ),
            )
    }

    fn render_search(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.active_input == ActiveInput::Search;
        let query_display = if self.search_query.is_empty() {
            if focused {
                "|".to_string()
            } else {
                "Пошук треків або модифікатори: -p плейліст, -a автор, -s пісня, -b альбом..."
                    .to_string()
            }
        } else if focused {
            format!("{}|", self.search_query)
        } else {
            self.search_query.clone()
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .p_5()
            .gap_3()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .id("search-input-box")
                            .flex_1()
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(Theme::bg_surface())
                            .border_1()
                            .border_color(if focused {
                                Theme::accent()
                            } else {
                                Theme::border()
                            })
                            .text_sm()
                            .text_color(if self.search_query.is_empty() && !focused {
                                Theme::text_muted()
                            } else {
                                Theme::text_primary()
                            })
                            .cursor_text()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.active_input = ActiveInput::Search;
                                cx.notify();
                            }))
                            .child(SharedString::from(query_display)),
                    )
                    .child(
                        div()
                            .id("btn-run-search")
                            .px_4()
                            .py_2()
                            .rounded_md()
                            .bg(Theme::accent())
                            .text_color(Theme::bg_base())
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .hover(|s| s.bg(Theme::accent_hover()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.submit_search(cx);
                            }))
                            .child(if self.is_loading_collection {
                                "Пошук..."
                            } else {
                                "Знайти"
                            }),
                    ),
            )
            .child(self.render_track_list(cx))
    }

    fn render_track_collection(&self, title: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.visible_tracks().len();
        let total = self.visible_total();
        let title_owned = SharedString::from(title.to_string());

        let subtitle = if self.is_loading_collection && count == 0 {
            "Завантаження треків...".to_string()
        } else if count < total {
            format!("{count} із {total} треків (довантаження у фоні...)")
        } else {
            format!("{count} треків")
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .p_5()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child(title_owned),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(if self.is_loading_collection {
                                        Theme::accent()
                                    } else {
                                        Theme::text_secondary()
                                    })
                                    .child(SharedString::from(subtitle)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("btn-reload-collection")
                                    .px_3()
                                    .py_2()
                                    .rounded_full()
                                    .bg(Theme::bg_surface())
                                    .border_1()
                                    .border_color(Theme::border())
                                    .text_color(Theme::text_secondary())
                                    .text_xs()
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.border_color(Theme::accent())
                                            .text_color(Theme::text_primary())
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reload_current_collection(cx);
                                    }))
                                    .child("↻ Оновити"),
                            )
                            .child(
                                div()
                                    .id("btn-play-all")
                                    .px_5()
                                    .py_2()
                                    .rounded_full()
                                    .bg(Theme::accent())
                                    .text_color(Theme::bg_base())
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(Theme::accent_hover()))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.activate_visible_row(0, cx);
                                    }))
                                    .child("▶  Грати"),
                            ),
                    ),
            )
            .child(self.render_track_list(cx))
    }

    fn render_track_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.visible_tracks().len();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            // Table header
            .child(
                div()
                    .flex()
                    .items_center()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(Theme::border())
                    .text_xs()
                    .text_color(Theme::text_muted())
                    .child(div().w(px(44.0)).child("#"))
                    .child(div().flex_1().child("НАЗВА / ВИКОНАВЕЦЬ"))
                    .child(div().w(px(220.0)).child("АЛЬБОМ"))
                    .child(div().w(px(56.0)).flex().justify_end().child("ЧАС")),
            )
            // Virtualized rows (only visible viewport rows are built and rendered)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(if count == 0 {
                        div()
                            .p_6()
                            .text_sm()
                            .text_color(Theme::text_muted())
                            .child(if self.is_loading_collection {
                                "Завантаження..."
                            } else {
                                "Список порожній."
                            })
                            .into_any_element()
                    } else {
                        uniform_list(
                            "track-rows",
                            count,
                            cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                                let current_uri = this
                                    .playback
                                    .current_track
                                    .as_ref()
                                    .map(|t| t.uri.as_str());
                                let tracks = this.visible_tracks();

                                range
                                    .map(|ix| {
                                        let t = &tracks[ix];
                                        let is_playing_row = current_uri == Some(t.uri.as_str());
                                        let name = SharedString::from(t.name.clone());
                                        let artists = SharedString::from(t.artists.clone());
                                        let album = SharedString::from(t.album.clone());
                                        let dur = SharedString::from(t.formatted_duration());

                                        div()
                                            .id(("track-row", ix))
                                            .h(px(48.0))
                                            .px_3()
                                            .rounded_md()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .cursor_pointer()
                                            .bg(if is_playing_row {
                                                Theme::bg_active_row()
                                            } else {
                                                Theme::bg_base()
                                            })
                                            .hover(|s| s.bg(Theme::bg_surface_hover()))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.activate_visible_row(ix, cx);
                                            }))
                                            .child(
                                                div()
                                                    .w(px(44.0))
                                                    .text_xs()
                                                    .text_color(if is_playing_row {
                                                        Theme::accent()
                                                    } else {
                                                        Theme::text_muted()
                                                    })
                                                    .child(if is_playing_row {
                                                        "▶".to_string()
                                                    } else {
                                                        format!("{}", ix + 1)
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w(px(0.0))
                                                    .flex()
                                                    .flex_col()
                                                    .overflow_hidden()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(if is_playing_row {
                                                                Theme::accent()
                                                            } else {
                                                                Theme::text_primary()
                                                            })
                                                            .whitespace_nowrap()
                                                            .overflow_hidden()
                                                            .child(name),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(Theme::text_secondary())
                                                            .whitespace_nowrap()
                                                            .overflow_hidden()
                                                            .child(artists),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .w(px(220.0))
                                                    .text_xs()
                                                    .text_color(Theme::text_muted())
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .child(album),
                                            )
                                            .child(
                                                div()
                                                    .w(px(56.0))
                                                    .flex()
                                                    .justify_end()
                                                    .text_xs()
                                                    .text_color(Theme::text_secondary())
                                                    .child(dur),
                                            )
                                    })
                                    .collect()
                            }),
                        )
                        .track_scroll(self.track_list_scroll.clone())
                        .h_full()
                        .into_any_element()
                    }),
            )
    }
}
