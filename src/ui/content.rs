use crate::models::{format_total_duration, ConnectionState, NavSection, UiCommand};
use crate::ui::app::{InputMode, SpotiflowApp};
use crate::ui::components::{
    cover_thumbnail, hero_cover_art, kbd_badge, play_circle_icon, MONO_FONT,
};
use crate::ui::theme::ThemeKind;
use gpui::{div, prelude::*, px, svg, uniform_list, Context, FontWeight, SharedString};

impl SpotiflowApp {
    pub fn render_content(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();

        let body = match &self.active_section {
            NavSection::Search => self.render_search_screen(cx).into_any_element(),
            NavSection::Settings => self.render_settings_screen(cx).into_any_element(),
            NavSection::PlaylistsOverview => {
                self.render_playlists_overview(cx).into_any_element()
            }
            NavSection::LikedSongs => self
                .render_collection_screen(
                    "COLLECTION · LIKED",
                    "Liked Songs",
                    "Your saved library tracks across all devices.",
                    "LIKED // 320",
                    None,
                    cx,
                )
                .into_any_element(),
            NavSection::Recent => self
                .render_collection_screen(
                    "HISTORY · RECENT",
                    "Recently Played",
                    "Latest tracks streamed across your Spotify sessions.",
                    "RECENT // 320",
                    None,
                    cx,
                )
                .into_any_element(),
            NavSection::TopTracks => self
                .render_collection_screen(
                    "PROFILE · TOP TRACKS",
                    "Top Tracks",
                    "Most replayed tracks in your personal rotation.",
                    "TOP // 320",
                    None,
                    cx,
                )
                .into_any_element(),
            NavSection::Queue => self
                .render_collection_screen(
                    "PLAYBACK · QUEUE",
                    "Playback Queue",
                    "Active track queue and similar radio recommendations.",
                    "QUEUE // 320",
                    None,
                    cx,
                )
                .into_any_element(),
            NavSection::Playlist { id, name } => {
                let pl_meta = self.playlists.iter().find(|p| &p.id == id);
                let owner = pl_meta
                    .map(|p| p.owner.clone())
                    .unwrap_or_else(|| "Spotify".to_string());
                let cover = pl_meta
                    .and_then(|p| p.cover_url.as_deref())
                    .and_then(|u| self.cover_paths.get(u).cloned());
                let title = name.clone();
                let desc = format!("Curated playlist by {owner} · native 320kbps playback.");
                self.render_collection_screen(
                    "PLAYLIST · PUBLIC",
                    &title,
                    &desc,
                    "SYNTH // 84",
                    cover,
                    cx,
                )
                .into_any_element()
            }
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .bg(theme.surface_canvas)
            .px(px(28.0))
            .pt(px(24.0))
            .pb(px(20.0))
            .overflow_hidden()
            .child(body)
    }

    fn render_collection_screen(
        &self,
        tag_label: &'static str,
        title: &str,
        description: &str,
        badge_text: &str,
        hero_cover: Option<std::sync::Arc<std::path::Path>>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let tracks = self.visible_tracks();
        let loaded_count = tracks.len();
        let total_count = self.visible_total();
        let dur_summary = format_total_duration(tracks);
        let owner = self
            .web_api_user
            .as_deref()
            .unwrap_or("Spotify");

        let meta_line = if self.is_loading_collection && loaded_count < total_count && total_count > 0 {
            format!("{owner} · {loaded_count}/{total_count} tracks loading... · {dur_summary}")
        } else {
            format!("{owner} · {total_count} tracks · {dur_summary}")
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(20.0))
            .w_full()
            // Figma `PlaylistHero` (`6:126`)
            .child(
                div()
                    .w_full()
                    .p(px(20.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .items_end()
                    .gap(px(24.0))
                    .child(hero_cover_art(hero_cover, badge_text, &theme))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            // HeroTags
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .font_weight(FontWeight::BOLD)
                                            .text_size(px(11.0))
                                            .line_height(px(14.0))
                                            .text_color(theme.accent_secondary)
                                            .child(tag_label),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .line_height(px(16.0))
                                            .text_color(theme.text_muted)
                                            .child(SharedString::from(meta_line)),
                                    ),
                            )
                            // Hero Heading (28px Bold)
                            .child(
                                div()
                                    .text_size(px(28.0))
                                    .line_height(px(34.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_bright)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(SharedString::from(title.to_string())),
                            )
                            // Hero Description
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .line_height(px(18.0))
                                    .text_color(theme.text_secondary)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(SharedString::from(description.to_string())),
                            )
                            // HeroActions: PlayButton + Shuffle [s] + Radio / Similar [R]
                            .child(
                                div()
                                    .pt(px(4.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .id("hero-play-btn")
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.9))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.activate_visible_row(0, false, cx);
                                            }))
                                            .child(play_circle_icon(self.playback.is_playing, &theme)),
                                    )
                                    .child(
                                        div()
                                            .id("hero-shuffle-btn")
                                            .pl(px(12.0))
                                            .pr(px(10.0))
                                            .py(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(if self.playback.shuffle {
                                                theme.accent_primary
                                            } else {
                                                theme.border_default
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(theme.accent_primary))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.activate_visible_row(0, true, cx);
                                            }))
                                            .child(
                                                svg()
                                                    .path("icons/shuffle_hero.svg")
                                                    .size(px(15.0))
                                                    .text_color(if self.playback.shuffle {
                                                        theme.accent_primary
                                                    } else {
                                                        theme.text_primary
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .line_height(px(18.0))
                                                    .text_color(theme.text_primary)
                                                    .child("Shuffle"),
                                            )
                                            .child(kbd_badge("s", &theme)),
                                    )
                                    .child(
                                        div()
                                            .id("hero-radio-btn")
                                            .pl(px(12.0))
                                            .pr(px(10.0))
                                            .py(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(theme.accent_radio))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.trigger_radio_similar(5, cx);
                                            }))
                                            .child(
                                                svg()
                                                    .path("icons/radio.svg")
                                                    .size(px(15.0))
                                                    .text_color(theme.accent_radio),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .line_height(px(18.0))
                                                    .text_color(theme.text_primary)
                                                    .child("Radio / Similar"),
                                            )
                                            .child(kbd_badge("R", &theme)),
                                    ),
                            ),
                    ),
            )
            // TrackTable (`6:164`)
            .child(self.render_track_table(cx))
    }

    fn render_search_screen(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let focused = self.input_mode == InputMode::Search;
        let query_text = if self.search_query.is_empty() {
            if focused {
                "|".to_string()
            } else {
                "Type query or modifiers: -a \"Artist\" -s track, or -p playlist...".to_string()
            }
        } else if focused {
            format!("{}|", self.search_query)
        } else {
            self.search_query.clone()
        };

        let modifier_chip = |id: &'static str,
                             flag: &'static str,
                             label: &'static str,
                             accent: gpui::Rgba,
                             cx: &mut Context<Self>| {
            let active = self.search_query.contains(flag);
            div()
                .id(id)
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .bg(theme.surface_panel)
                .border_1()
                .border_color(if active { accent } else { theme.border_default })
                .flex()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .hover(|s| s.border_color(accent))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.search_query.is_empty() && !this.search_query.ends_with(' ') {
                        this.search_query.push(' ');
                    }
                    this.search_query.push_str(flag);
                    this.search_query.push(' ');
                    this.input_mode = InputMode::Search;
                    cx.notify();
                }))
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(12.0))
                        .text_color(accent)
                        .child(flag),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child(label),
                )
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(14.0))
            .w_full()
            .child(
                div()
                    .text_size(px(28.0))
                    .line_height(px(34.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.text_bright)
                    .child("Search"),
            )
            // Search input bar (`9:149`)
            .child(
                div()
                    .id("main-search-bar")
                    .h(px(44.0))
                    .px(px(14.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(if focused {
                        theme.accent_primary
                    } else {
                        theme.border_default
                    })
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .cursor_text()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.input_mode = InputMode::Search;
                        cx.notify();
                    }))
                    .child(
                        svg()
                            .path("icons/search.svg")
                            .size(px(14.0))
                            .text_color(theme.accent_primary),
                    )
                    .child(
                        div()
                            .flex_1()
                            .font_family(MONO_FONT)
                            .text_size(px(13.0))
                            .text_color(if self.search_query.is_empty() && !focused {
                                theme.text_subtle
                            } else {
                                theme.text_bright
                            })
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(SharedString::from(query_text)),
                    )
                    .child(kbd_badge("Esc", &theme)),
            )
            // Modifier pills
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_muted)
                            .child("MODIFIERS:"),
                    )
                    .child(modifier_chip(
                        "mod-s",
                        "-s",
                        "Track / Song",
                        theme.accent_info,
                        cx,
                    ))
                    .child(modifier_chip(
                        "mod-a",
                        "-a",
                        "Artist",
                        theme.accent_command,
                        cx,
                    ))
                    .child(modifier_chip(
                        "mod-p",
                        "-p",
                        "Playlist",
                        theme.accent_radio,
                        cx,
                    ))
                    .child(modifier_chip(
                        "mod-b",
                        "-b",
                        "Album",
                        theme.accent_secondary,
                        cx,
                    )),
            )
            .child(self.render_track_table(cx))
    }

    fn render_playlists_overview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let count = self.playlists.len();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(16.0))
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(28.0))
                                    .line_height(px(34.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_bright)
                                    .child("Playlists"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(theme.text_muted)
                                    .child(format!("{count} playlists synced")),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(
                        uniform_list(
                            "playlists-overview-list",
                            count,
                            cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                                let theme = this.theme();
                                range
                                    .map(|ix| {
                                        let p = &this.playlists[ix];
                                        let id = p.id.clone();
                                        let name = p.name.clone();
                                        let owner = SharedString::from(p.owner.clone());
                                        let count_str =
                                            SharedString::from(format!("{} tracks", p.track_count));
                                        let cover = p
                                            .cover_url
                                            .as_deref()
                                            .and_then(|u| this.cover_paths.get(u).cloned());
                                        let swatch = theme.swatch_for_index(ix);

                                        div()
                                            .id(("overview-pl", ix))
                                            .h(px(56.0))
                                            .px(px(14.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(14.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(theme.surface_elevated))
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
                                                    .w(px(24.0))
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_muted)
                                                    .child(format!("{:02}", ix + 1)),
                                            )
                                            .child(cover_thumbnail(cover, 38.0, 4.0, swatch))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(14.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(theme.text_bright)
                                                            .child(SharedString::from(
                                                                p.name.clone(),
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .text_color(theme.text_secondary)
                                                            .child(owner),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_muted)
                                                    .child(count_str),
                                            )
                                    })
                                    .collect()
                            }),
                        )
                        .h_full(),
                    ),
            )
    }

    fn render_settings_screen(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();

        let scheme_cards = ThemeKind::ALL.into_iter().map(|kind| {
            let active = self.theme_kind == kind;
            let p = kind.palette();
            let swatches = [
                p.surface_canvas,
                p.surface_panel,
                p.text_primary,
                p.accent_primary,
                p.accent_secondary,
                p.accent_command,
            ];
            div()
                .id(kind.slug())
                .flex_1()
                .p(px(14.0))
                .rounded(px(8.0))
                .bg(if active {
                    theme.surface_selected
                } else {
                    theme.surface_elevated
                })
                .border_1()
                .border_color(if active {
                    theme.accent_primary
                } else {
                    theme.border_default
                })
                .flex()
                .flex_col()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(|s| s.border_color(theme.accent_primary))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_theme(kind, cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_bright)
                                .child(kind.display_name()),
                        )
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(11.0))
                                .text_color(if active {
                                    theme.accent_primary
                                } else {
                                    theme.text_muted
                                })
                                .child(if active { "ACTIVE" } else { "BASE" }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(6.0))
                        .children(swatches.into_iter().map(|c| {
                            div()
                                .flex_1()
                                .h(px(18.0))
                                .rounded(px(4.0))
                                .bg(c)
                                .border_1()
                                .border_color(theme.border_default)
                        })),
                )
        });

        let user_status = self
            .web_api_user
            .as_ref()
            .map(|u| format!("● OAuth Connected ({u})"))
            .unwrap_or_else(|| "○ Not Authorized".to_string());

        let player_status = match &self.player_connection {
            ConnectionState::Connected { username } => {
                format!("● Running ({username} · 320kbps)")
            }
            ConnectionState::Connecting => "◌ Connecting...".to_string(),
            ConnectionState::Error(e) => format!("✕ {e}"),
            ConnectionState::Disconnected => "○ Stopped".to_string(),
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .gap(px(18.0))
            .w_full()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(28.0))
                                    .line_height(px(34.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_bright)
                                    .child("Settings"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(theme.text_secondary)
                                    .child("Color schemes, Spotify OAuth PKCE & built-in librespot player"),
                            ),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(12.0))
                            .text_color(theme.text_muted)
                            .child("v0.1.0 · .env + SQLite"),
                    ),
            )
            // Appearance card (`10:413`)
            .child(
                div()
                    .p(px(18.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_secondary)
                                    .child("APPEARANCE & COLOR SCHEME"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(theme.text_muted)
                                    .child("Quick switch via ☰ or :theme <name>"),
                            ),
                    )
                    .child(div().flex().gap(px(12.0)).children(scheme_cards)),
            )
            // Auth & Player cards
            .child(
                div()
                    .flex()
                    .gap(px(16.0))
                    // Left: Spotify Account
                    .child(
                        div()
                            .flex_1()
                            .p(px(18.0))
                            .rounded(px(8.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.accent_primary)
                                            .child("SPOTIFY ACCOUNT & AUTHORIZATION"),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.accent_connected)
                                            .child(SharedString::from(user_status)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .child(if self.has_client_id {
                                        "SPOTIFY_CLIENT_ID loaded from .env · OAuth 2.0 PKCE active."
                                    } else {
                                        "Add SPOTIFY_CLIENT_ID to .env to enable Web API library & search."
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .id("settings-reauth-webapi")
                                            .px(px(14.0))
                                            .py(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.accent_primary)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.accent_primary)
                                            .cursor_pointer()
                                            .hover(|s| s.bg(theme.surface_selected))
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::ConnectWebApi);
                                            }))
                                            .child("Re-authorize Spotify"),
                                    ),
                            ),
                    )
                    // Right: Built-in librespot Player
                    .child(
                        div()
                            .flex_1()
                            .p(px(18.0))
                            .rounded(px(8.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.accent_connected)
                                            .child("PLAYER CONNECTION · LIBRESPOT"),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.accent_connected)
                                            .child(SharedString::from(player_status)),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .child("Native Rust WASAPI audio engine · 320kbps Vorbis · Spotify Connect receiver."),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .id("settings-auth-player")
                                            .px(px(14.0))
                                            .py(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.accent_secondary)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.accent_secondary)
                                            .cursor_pointer()
                                            .hover(|s| s.bg(theme.surface_selected))
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::ConnectPlayer);
                                            }))
                                            .child("Auth / Start Player"),
                                    )
                                    .child(
                                        div()
                                            .id("settings-stop-player")
                                            .px(px(14.0))
                                            .py(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(theme.accent_liked))
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::StopPlayer);
                                            }))
                                            .child("Stop"),
                                    ),
                            ),
                    ),
            )
    }

    fn render_track_table(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let count = self.visible_tracks().len();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(4.0))
            .w_full()
            // Figma `TableHeader` (`6:165`)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.0))
                    .px(px(14.0))
                    .pt(px(6.0))
                    .pb(px(8.0))
                    .w_full()
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_muted)
                    .child(div().w(px(28.0)).child("#"))
                    .child(div().w(px(36.0)))
                    .child(div().flex_1().child("TITLE"))
                    .child(div().w(px(210.0)).child("ALBUM"))
                    .child(div().w(px(16.0)))
                    .child(div().w(px(48.0)).flex().justify_end().child("TIME")),
            )
            // TableDivider (`6:172`)
            .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
            // Virtualized `TrackRow` (`5:68`, 52px height)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(if count == 0 {
                        div()
                            .p(px(24.0))
                            .text_size(px(13.0))
                            .text_color(theme.text_muted)
                            .child(if self.is_loading_collection {
                                "Loading tracks..."
                            } else {
                                "No tracks in this view yet."
                            })
                            .into_any_element()
                    } else {
                        uniform_list(
                            "figma-track-rows",
                            count,
                            cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                                let theme = this.theme();
                                let cursor_ix = this.selected_row;

                                // Lazily prefetch covers ONLY for currently visible viewport rows!
                                let candidate_urls: Vec<String> = {
                                    let tracks = this.visible_tracks();
                                    range
                                        .clone()
                                        .filter_map(|ix| tracks[ix].cover_url.clone())
                                        .collect()
                                };
                                let mut newly_visible_urls = Vec::new();
                                for url in candidate_urls {
                                    if !this.cover_paths.contains_key(&url)
                                        && this.requested_covers.insert(url.clone())
                                    {
                                        newly_visible_urls.push(url);
                                    }
                                }
                                if !newly_visible_urls.is_empty() {
                                    this.bridge
                                        .send(UiCommand::PrefetchCovers(newly_visible_urls));
                                }

                                let current_uri = this
                                    .playback
                                    .current_track
                                    .as_ref()
                                    .map(|t| t.uri.clone());
                                let tracks = this.visible_tracks();

                                range
                                    .map(|ix| {
                                        let t = &tracks[ix];
                                        let is_playing =
                                            current_uri.as_deref() == Some(t.uri.as_str());
                                        let is_cursor = cursor_ix == Some(ix);
                                        let is_liked = this.liked_uris.contains(&t.uri);
                                        let uri_for_like = t.uri.clone();
                                        let name = SharedString::from(t.name.clone());
                                        let artists = SharedString::from(t.artists.clone());
                                        let album = SharedString::from(t.album.clone());
                                        let dur = SharedString::from(t.formatted_duration());
                                        let cached_cover = t
                                            .cover_url
                                            .as_deref()
                                            .and_then(|u| this.cover_paths.get(u).cloned());
                                        let swatch = theme.swatch_for_index(ix);

                                        let base = div()
                                            .id(("track-row", ix))
                                            .h(px(52.0))
                                            .px(px(14.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(14.0))
                                            .cursor_pointer();

                                        let row = if is_playing {
                                            base.bg(theme.surface_elevated)
                                                .border_1()
                                                .border_color(theme.border_default)
                                        } else if is_cursor {
                                            base.bg(theme.surface_selected)
                                        } else {
                                            base.hover(|s| s.bg(theme.surface_elevated))
                                        };

                                        row.on_click(cx.listener(move |this, _, _, cx| {
                                            this.selected_row = Some(ix);
                                            this.activate_visible_row(ix, false, cx);
                                        }))
                                        // 1. Index or ▶
                                        .child(
                                            div()
                                                .w(px(28.0))
                                                .font_family(MONO_FONT)
                                                .text_size(px(12.0))
                                                .line_height(px(16.0))
                                                .text_color(if is_playing {
                                                    theme.accent_primary
                                                } else {
                                                    theme.text_muted
                                                })
                                                .child(if is_playing {
                                                    "▶".to_string()
                                                } else {
                                                    format!("{:02}", ix + 1)
                                                }),
                                        )
                                        // 2. 36×36 Cover
                                        .child(cover_thumbnail(cached_cover, 36.0, 4.0, swatch))
                                        // 3. Title + Artist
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
                                                        .text_size(px(14.0))
                                                        .line_height(px(20.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(if is_playing {
                                                            theme.accent_primary
                                                        } else {
                                                            theme.text_bright
                                                        })
                                                        .whitespace_nowrap()
                                                        .overflow_hidden()
                                                        .child(name),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .line_height(px(16.0))
                                                        .text_color(theme.text_secondary)
                                                        .whitespace_nowrap()
                                                        .overflow_hidden()
                                                        .child(artists),
                                                ),
                                        )
                                        // 4. Album (210px)
                                        .child(
                                            div()
                                                .w(px(210.0))
                                                .text_size(px(12.0))
                                                .line_height(px(16.0))
                                                .text_color(theme.text_muted)
                                                .whitespace_nowrap()
                                                .overflow_hidden()
                                                .child(album),
                                        )
                                        // 5. Liked Heart (15×15)
                                        .child(
                                            div()
                                                .id(("like-row", ix))
                                                .size(px(20.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toggle_like_uri(&uri_for_like, cx);
                                                }))
                                                .child(
                                                    svg()
                                                        .path(if is_liked {
                                                            "icons/heart_filled.svg"
                                                        } else {
                                                            "icons/heart_outline.svg"
                                                        })
                                                        .size(px(15.0))
                                                        .text_color(if is_liked {
                                                            theme.accent_liked
                                                        } else {
                                                            theme.text_muted
                                                        }),
                                                ),
                                        )
                                        // 6. Monospace Duration (48px)
                                        .child(
                                            div()
                                                .w(px(48.0))
                                                .flex()
                                                .justify_end()
                                                .font_family(MONO_FONT)
                                                .text_size(px(12.0))
                                                .line_height(px(16.0))
                                                .text_color(if is_playing {
                                                    theme.text_primary
                                                } else {
                                                    theme.text_muted
                                                })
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
