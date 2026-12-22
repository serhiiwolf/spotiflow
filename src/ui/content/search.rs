use crate::models::{format_followers, ArtistSummary, GenreCluster};
use crate::ui::app::{InputMode, SpotiflowApp};
use crate::ui::components::MONO_FONT;
use gpui::{div, img, prelude::*, px, Context, FontWeight, ObjectFit, SharedString};

impl SpotiflowApp {
    /// Figma `Spotiflow — 02 Search v2 (Gruvbox Material Dark)` (`59:1089`):
    /// Single unified search bar lives in `TopBar` — no duplicate search input box here!
    pub(super) fn render_search_screen(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let has_query = !self.search_query.trim().is_empty();
        let match_count = self.search_results.len();

        let modifier_chip = |id: &'static str,
                             flag: &'static str,
                             label: &'static str,
                             accent: gpui::Rgba,
                             cx: &mut Context<Self>| {
            let active = !flag.is_empty()
                && self.search_query.split_whitespace().any(|tok| tok == flag);
            let is_all = flag.is_empty()
                && !self
                    .search_query
                    .split_whitespace()
                    .any(|tok| matches!(tok, "-s" | "-a" | "-p" | "-b"));
            let selected = active || is_all;
            div()
                .id(id)
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(6.0))
                .bg(if selected {
                    theme.accent_info
                } else {
                    theme.surface_panel
                })
                .border_1()
                .border_color(if selected {
                    theme.accent_info
                } else {
                    theme.border_default
                })
                .flex()
                .items_center()
                .gap(px(5.0))
                .cursor_pointer()
                .hover(|s| s.border_color(accent))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus_handle.focus(window);
                    if flag.is_empty() {
                        this.search_query = this
                            .search_query
                            .split_whitespace()
                            .filter(|tok| !matches!(*tok, "-s" | "-a" | "-p" | "-b"))
                            .collect::<Vec<_>>()
                            .join(" ");
                    } else {
                        if !this.search_query.is_empty() && !this.search_query.ends_with(' ') {
                            this.search_query.push(' ');
                        }
                        this.search_query.push_str(flag);
                        this.search_query.push(' ');
                    }
                    this.search_cursor = this.search_query.len();
                    this.input_mode = InputMode::Search;
                    cx.notify();
                }))
                .when(!flag.is_empty(), |d| {
                    d.child(
                        div()
                            .font_family(MONO_FONT)
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(11.0))
                            .text_color(if selected {
                                theme.text_on_accent
                            } else {
                                accent
                            })
                            .child(flag),
                    )
                })
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(if selected {
                            FontWeight::BOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if selected {
                            theme.text_on_accent
                        } else {
                            theme.text_secondary
                        })
                        .child(label),
                )
        };

        let header_eyebrow = if has_query {
            if !self.search_artists.is_empty() {
                format!(
                    "{} artists · {match_count} tracks",
                    self.search_artists.len()
                )
            } else {
                format!("{match_count} matches")
            }
        } else {
            "Type in top bar (/) · press Enter to search".to_string()
        };
        let header_title = if has_query {
            format!("“{}”", self.search_query.trim())
        } else {
            "Search Spotify".to_string()
        };
        let is_artist_only_filter =
            crate::spotify::api::is_artist_only_query(&self.search_query);
        let artists = self.search_artists.clone();

        let render_artist_card = |idx: usize, artist: ArtistSummary, compact: bool, cx: &mut Context<Self>| {
            let swatch = theme.swatch_for_index(idx);
            let avatar_path = artist
                .image_url
                .as_deref()
                .and_then(|u| self.cover_paths.get(u).cloned());
            let initials = artist.initials();
            let followers_str = artist
                .followers
                .map(|f| format!("{} followers", format_followers(f)))
                .unwrap_or_else(|| "Artist".to_string());
            let cluster = GenreCluster::classify(&artist.genres);
            let genre_badge = if !cluster.label().is_empty() {
                cluster.label().to_string()
            } else {
                artist
                    .genres
                    .first()
                    .map(|g| g.to_uppercase())
                    .unwrap_or_else(|| "PROFILE".to_string())
            };
            let avatar_size = if compact { 60.0 } else { 72.0 };
            let click_artist = artist.clone();

            div()
                .id(SharedString::from(format!("search-artist-{}-{}", idx, artist.id)))
                .when(compact, |d| d.flex_1().min_w(px(140.0)))
                .when(!compact, |d| d.w(px(176.0)))
                .p(px(12.0))
                .rounded(px(10.0))
                .bg(theme.surface_panel)
                .border_1()
                .border_color(theme.border_subtle)
                .hover(|s| {
                    s.bg(theme.surface_elevated)
                        .border_color(theme.accent_command)
                })
                .cursor_pointer()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_artist(click_artist.clone(), cx);
                }))
                .child(
                    div()
                        .w(px(avatar_size))
                        .h(px(avatar_size))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(swatch)
                        .border_2()
                        .border_color(theme.border_default)
                        .flex()
                        .items_center()
                        .justify_center()
                        .when_some(avatar_path, |d, path| {
                            d.child(
                                img(path)
                                    .w(px(avatar_size))
                                    .h(px(avatar_size))
                                    .rounded_full()
                                    .object_fit(ObjectFit::Cover),
                            )
                        })
                        .when(
                            artist
                                .image_url
                                .as_deref()
                                .and_then(|u| self.cover_paths.get(u))
                                .is_none(),
                            |d| {
                                d.child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .font_weight(FontWeight::BOLD)
                                        .text_size(px(18.0))
                                        .text_color(theme.text_on_accent)
                                        .child(initials),
                                )
                            },
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_bright)
                        .child(artist.name),
                )
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(9.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_muted)
                        .child(followers_str),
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
                        .text_size(px(9.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_secondary)
                        .child(genre_badge),
                )
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(14.0))
            .w_full()
            // Compact Search v2 header + right-aligned filter chips (zero duplicate input box!)
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(10.0))
                                    .text_color(theme.accent_info)
                                    .child(header_eyebrow),
                            )
                            .child(
                                div()
                                    .text_size(px(24.0))
                                    .line_height(px(30.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_bright)
                                    .child(header_title),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(modifier_chip("mod-all", "", "All", theme.accent_info, cx))
                            .child(modifier_chip(
                                "mod-s",
                                "-s",
                                "Tracks",
                                theme.accent_info,
                                cx,
                            ))
                            .child(modifier_chip(
                                "mod-a",
                                "-a",
                                "Artists",
                                theme.accent_command,
                                cx,
                            ))
                            .child(modifier_chip(
                                "mod-p",
                                "-p",
                                "Playlists",
                                theme.accent_radio,
                                cx,
                            ))
                            .child(modifier_chip(
                                "mod-b",
                                "-b",
                                "Albums",
                                theme.accent_secondary,
                                cx,
                            )),
                    ),
            )
            // Artists shelf (All mode) or full Artists grid (-a mode)
            .when(!artists.is_empty() && !is_artist_only_filter, |d| {
                d.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .font_weight(FontWeight::BOLD)
                                        .text_size(px(10.5))
                                        .text_color(theme.text_secondary)
                                        .child("ARTISTS · CLICK TO OPEN PROFILE"),
                                )
                                .child(
                                    div()
                                        .id("search-view-all-artists")
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(theme.surface_panel)
                                        .border_1()
                                        .border_color(theme.border_default)
                                        .hover(|s| s.border_color(theme.accent_command))
                                        .cursor_pointer()
                                        .font_family(MONO_FONT)
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.accent_command)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let bare = this
                                                .search_query
                                                .split_whitespace()
                                                .filter(|tok| {
                                                    !matches!(*tok, "-a" | "-s" | "-p" | "-b")
                                                })
                                                .collect::<Vec<_>>()
                                                .join(" ");
                                            this.search_query = format!("-a {bare}");
                                            this.submit_search(cx);
                                        }))
                                        .child("VIEW ALL (-a) →"),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_start()
                                .gap(px(10.0))
                                .children(
                                    artists
                                        .iter()
                                        .take(5)
                                        .cloned()
                                        .enumerate()
                                        .map(|(i, a)| render_artist_card(i, a, true, cx)),
                                ),
                        ),
                )
            })
            .when(is_artist_only_filter && !artists.is_empty(), |d| {
                d.child(
                    div()
                        .id("search-artists-grid-scroll")
                        .flex_1()
                        .min_h(px(0.0))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(10.5))
                                .text_color(theme.accent_command)
                                .child(format!("ARTISTS ({}) · FILTER -a", artists.len())),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .gap(px(12.0))
                                .children(
                                    artists
                                        .iter()
                                        .cloned()
                                        .enumerate()
                                        .map(|(i, a)| render_artist_card(i, a, false, cx)),
                                ),
                        ),
                )
            })
            .when(!is_artist_only_filter || artists.is_empty(), |d| {
                let show_load_more =
                    !self.search_results.is_empty() && (self.search_has_more || self.search_loading_more);
                let loading_more = self.search_loading_more;
                let shown_count = self.search_results.len();
                d.child(self.render_track_table(cx)).when(show_load_more, |d| {
                    d.child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .mt(px(8.0))
                            .px(px(16.0))
                            .py(px(12.0))
                            .rounded(px(8.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .child(if loading_more {
                                        format!("Showing {shown_count} tracks · loading next page...")
                                    } else {
                                        format!("Showing {shown_count} tracks")
                                    }),
                            )
                            .child(
                                div()
                                    .id("search-load-more-btn")
                                    .px(px(16.0))
                                    .py(px(6.0))
                                    .rounded(px(6.0))
                                    .bg(if loading_more {
                                        theme.surface_panel
                                    } else {
                                        theme.surface_elevated
                                    })
                                    .border_1()
                                    .border_color(if loading_more {
                                        theme.border_subtle
                                    } else {
                                        theme.accent_primary
                                    })
                                    .text_size(px(12.0))
                                    .text_color(if loading_more {
                                        theme.text_muted
                                    } else {
                                        theme.text_primary
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.load_more_search_results(cx);
                                    }))
                                    .child(if loading_more {
                                        "Loading..."
                                    } else {
                                        "Load more"
                                    }),
                            ),
                    )
                })
            })
    }
}
