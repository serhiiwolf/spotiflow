use crate::models::{HomeMix, HomeMixFilter, NavSection, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::components::{cover_thumbnail, kbd_badge, MONO_FONT};
use gpui::{
    canvas, div, fill, img, point, prelude::*, px, rgb, rgba, size, svg, AnyElement, Bounds,
    Context, FontWeight, ObjectFit, Rgba, SharedString,
};

impl SpotiflowApp {
    /// Figma `Spotiflow — 00 Home v2 (Gruvbox Material Dark)` (`57:1018`):
    /// Greeting + Filter Chips + Smart Shuffle Refresh [R] + Jump Back In quick strip
    /// + Featured Radio Hero banner + Wider 4-column Radio Shelves (Top Tracks, Top Artists, Recent).
    pub(super) fn render_home_screen(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let filter = self.home_filter;

        let filter_chip = |id: &'static str,
                           label: &'static str,
                           kind: HomeMixFilter,
                           cx: &mut Context<Self>| {
            let active = filter == kind;
            div()
                .id(id)
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(6.0))
                .bg(if active {
                    theme.accent_primary
                } else {
                    theme.surface_panel
                })
                .border_1()
                .border_color(if active {
                    theme.accent_primary
                } else {
                    theme.border_default
                })
                .text_size(px(11.0))
                .line_height(px(15.0))
                .font_weight(if active {
                    FontWeight::BOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active {
                    theme.text_on_accent
                } else {
                    theme.text_secondary
                })
                .cursor_pointer()
                .hover(|s| s.border_color(theme.accent_primary))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.home_filter = kind;
                    this.selected_mix_index = 0;
                    cx.notify();
                }))
                .child(label)
        };

        let updated_hint = match self.home_updated_at {
            Some(ts) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(ts);
                let mins = ((now - ts).max(0)) / 60;
                if mins < 1 {
                    "Updated just now".to_string()
                } else if mins < 60 {
                    format!("Updated {mins}m ago")
                } else {
                    format!("Updated {}h ago", mins / 60)
                }
            }
            None => "SQLite cached".to_string(),
        };

        // Single source of truth for Home shelves & keyboard/click indices
        let sections = self.home_shelf_sections();
        let featured_mix = sections.featured;
        let show_liked = matches!(filter, HomeMixFilter::LikedSeeds);

        let mut body_sections: Vec<AnyElement> = Vec::new();

        // === SECTION 1: JUMP BACK IN (4 compact quick-launch tiles) ===
        let mut quick_tiles: Vec<AnyElement> = Vec::new();

        // Tile 1: Instant Flow (1-click random radio mix!)
        quick_tiles.push(
            div()
                .id("home-quick-instant-flow")
                .flex_1()
                .min_w(px(0.0))
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(theme.surface_panel)
                .border_1()
                .border_color(theme.border_subtle)
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(|s| s.bg(theme.surface_elevated).border_color(theme.border_default))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus_handle.focus(window);
                    this.play_instant_flow(cx);
                }))
                .child(
                    div()
                        .size(px(34.0))
                        .flex_none()
                        .rounded(px(6.0))
                        .bg(theme.surface_elevated)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            svg()
                                .path("icons/star.svg")
                                .size(px(15.0))
                                .text_color(theme.text_secondary),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .overflow_hidden()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_bright)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child("Instant Flow"),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme.text_muted)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child("Random radio mix"),
                        ),
                )
                .child(
                    div()
                        .size(px(24.0))
                        .flex_none()
                        .rounded_full()
                        .bg(theme.accent_primary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            svg()
                                .path("icons/play.svg")
                                .size(px(10.0))
                                .text_color(theme.text_on_accent),
                        ),
                )
                .into_any_element(),
        );

        // Tile 2: Liked Songs
        let liked_sub = format!("{} tracks", self.liked_total.max(self.liked_songs.len()));
        quick_tiles.push(
            div()
                .id("home-quick-liked")
                .flex_1()
                .min_w(px(0.0))
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(8.0))
                .bg(theme.surface_panel)
                .border_1()
                .border_color(theme.border_default)
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(|s| s.border_color(theme.accent_liked))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus_handle.focus(window);
                    this.select_section(NavSection::LikedSongs, cx);
                }))
                .child(
                    div()
                        .size(px(34.0))
                        .flex_none()
                        .rounded(px(6.0))
                        .bg(theme.surface_elevated)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            svg()
                                .path("icons/heart_filled.svg")
                                .size(px(14.0))
                                .text_color(theme.text_secondary),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .overflow_hidden()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_bright)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child("Liked Songs"),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme.text_muted)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child(liked_sub),
                        ),
                )
                .into_any_element(),
        );

        // Tiles 3 & 4: Top 2 user playlists
        for (p_ix, pl) in self.playlists.iter().take(2).enumerate() {
            let pl_id = pl.id.clone();
            let pl_name = pl.name.clone();
            let pl_sub = format!("{} tracks", pl.track_count);
            let pl_cov = pl
                .cover_url
                .as_deref()
                .and_then(|u| self.cover_paths.get(u).cloned());
            let tile_accent = if p_ix == 0 {
                theme.accent_connected
            } else {
                theme.accent_secondary
            };
            quick_tiles.push(
                div()
                    .id(("home-quick-pl", p_ix))
                    .flex_1()
                    .min_w(px(0.0))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_default)
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .cursor_pointer()
                    .hover(|s| s.border_color(theme.accent_primary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.focus_handle.focus(window);
                        this.select_section(
                            NavSection::Playlist {
                                id: pl_id.clone(),
                                name: pl_name.clone(),
                            },
                            cx,
                        );
                    }))
                    .child(cover_thumbnail(pl_cov, 34.0, 6.0, tile_accent))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .overflow_hidden()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_bright)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(pl.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(pl_sub),
                            ),
                    )
                    .into_any_element(),
            );
        }

        body_sections.push(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.0))
                .children(quick_tiles)
                .into_any_element(),
        );

        // === SECTION 2: FEATURED HERO RADIO CARD ===
        if let Some(hero_mix) = featured_mix {
            let hero_uri = hero_mix.playlist_uri.clone();
            let hero_id = hero_mix.playlist_id.clone();
            let hero_title = hero_mix.title.clone();
            let hero_sub = hero_mix.subtitle.clone();
            let hero_cov = hero_mix
                .cover_url
                .as_deref()
                .and_then(|u| self.cover_paths.get(u).cloned());
            let hero_meta = format!("{} tracks · {updated_hint}", hero_mix.track_count);
            let current_track_for_seed = self.playback.current_track.clone();

            body_sections.push(
                div()
                    .id("home-featured-hero")
                    .w_full()
                    .px(px(18.0))
                    .py(px(14.0))
                    .rounded(px(10.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_strong)
                    .flex()
                    .items_center()
                    .gap(px(18.0))
                    .child(
                        div()
                            .id("home-hero-cover")
                            .cursor_pointer()
                            .on_click(cx.listener({
                                let id = hero_id.clone();
                                let title = hero_title.clone();
                                move |this, _, window, cx| {
                                    this.focus_handle.focus(window);
                                    this.select_section(
                                        NavSection::Playlist {
                                            id: id.clone(),
                                            name: title.clone(),
                                        },
                                        cx,
                                    );
                                }
                            }))
                            .child(cover_thumbnail(hero_cov, 100.0, 8.0, theme.accent_primary)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .px(px(7.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_size(px(10.0))
                                            .text_color(theme.text_secondary)
                                            .child("● Top #1"),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(10.0))
                                            .text_color(theme.text_muted)
                                            .child(hero_meta),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(18.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_bright)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(hero_title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(hero_sub),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .pt(px(2.0))
                                    .child(
                                        div()
                                            .id("home-hero-play")
                                            .px(px(14.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(theme.accent_primary)
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_on_accent)
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.9))
                                            .on_click(cx.listener({
                                                let uri = hero_uri.clone();
                                                let title = hero_title.clone();
                                                move |this, _, window, cx| {
                                                    this.focus_handle.focus(window);
                                                    this.active_radio_uri = Some(uri.clone());
                                                    this.bridge.send(UiCommand::PlayUri(uri.clone()));
                                                    this.status_banner = Some((
                                                        format!("Playing {title}"),
                                                        false,
                                                    ));
                                                    cx.notify();
                                                }
                                            }))
                                            .child("▶  Play now"),
                                    )
                                    .child(
                                        div()
                                            .id("home-hero-shuffle")
                                            .px(px(10.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(theme.accent_primary))
                                            .on_click(cx.listener({
                                                let uri = hero_uri.clone();
                                                move |this, _, window, cx| {
                                                    this.focus_handle.focus(window);
                                                    this.playback.shuffle = true;
                                                    this.active_radio_uri = Some(uri.clone());
                                                    this.bridge.send(UiCommand::SetShuffle(true));
                                                    this.bridge.send(UiCommand::PlayUri(uri.clone()));
                                                    cx.notify();
                                                }
                                            }))
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .child("⇄ Shuffle"),
                                            )
                                            .child(kbd_badge("s", &theme)),
                                    )
                                    .child(
                                        div()
                                            .id("home-hero-viz")
                                            .px(px(10.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(theme.accent_primary))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.focus_handle.focus(window);
                                                this.open_visualizer(cx);
                                            }))
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_primary)
                                                    .child("ılı Visualizer"),
                                            )
                                            .child(kbd_badge("v", &theme)),
                                    )
                                    .when_some(current_track_for_seed, |row, _track| {
                                        row.child(
                                            div()
                                                .id("home-hero-seed-current")
                                                .px(px(10.0))
                                                .py(px(6.0))
                                                .rounded(px(6.0))
                                                .bg(theme.surface_elevated)
                                                .border_1()
                                                .border_color(theme.border_default)
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.accent_command)
                                                .cursor_pointer()
                                                .hover(|s| s.border_color(theme.accent_command))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.focus_handle.focus(window);
                                                    this.trigger_seed_radio_current(cx);
                                                }))
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child("+ Seed from current")
                                                .child(kbd_badge("g", &theme)),
                                        )
                                    }),
                            ),
                    )
                    .into_any_element(),
            );
        }

        // === SECTION 3+: WIDER 4-COLUMN RADIO SHELVES ===
        let mut cursor_base = 0usize;
        if self.home_mixes.is_empty() {
            let empty_msg = if self.is_loading_home {
                "Generating personalized radio mixes from your Top Tracks, Top Artists & Recent history..."
            } else if self.web_api_user.is_none() {
                "Authorize Spotify in ⚙ Settings and start the built-in player to generate your personal mixes."
            } else {
                "No mixes cached yet — click ↻ Shuffle Seeds (or press R) to build fresh mixes."
            };
            body_sections.push(
                div()
                    .w_full()
                    .p(px(28.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_size(px(13.0))
                    .text_color(theme.text_secondary)
                    .child(empty_msg)
                    .into_any_element(),
            );
        } else {
            if !sections.for_you.is_empty() {
                body_sections.push(
                    self.render_mix_shelf(
                        "for-you",
                        "Made for you",
                        "Daily Mixes, Discover Weekly & Fresh Picks from your local listening graph",
                        ":discover · :taste · x dislike",
                        theme.text_bright,
                        &sections.for_you,
                        cursor_base,
                        1,
                        cx,
                    )
                    .into_any_element(),
                );
                cursor_base += sections.for_you.len();
            }

            if !sections.moods.is_empty() {
                let mood_hint = match self.live_audio_vibe {
                    Some((bpm, e)) if bpm > 0 => format!(
                        "Live PCM: {bpm} BPM · {:.0}% energy",
                        (e * 100.0).clamp(0.0, 100.0)
                    ),
                    _ => ":mood <focus|energy|chill|night|match>".to_string(),
                };
                body_sections.push(
                    self.render_mix_shelf(
                        "moods",
                        "Moods & tempo",
                        "Matched by live BPM, energy & spectral balance",
                        &mood_hint,
                        theme.text_bright,
                        &sections.moods,
                        cursor_base,
                        3,
                        cx,
                    )
                    .into_any_element(),
                );
                cursor_base += sections.moods.len();
            }

            if !sections.top.is_empty() {
                body_sections.push(
                    self.render_mix_shelf(
                        "top",
                        "From your top tracks",
                        "Smart-rotated seeds",
                        "h/j/k/l Move · Enter Open · Shift+Enter Play",
                        theme.text_bright,
                        &sections.top,
                        cursor_base,
                        0,
                        cx,
                    )
                    .into_any_element(),
                );
                cursor_base += sections.top.len();
            }

            if !sections.artists.is_empty() {
                body_sections.push(
                    self.render_mix_shelf(
                        "artists",
                        "Top artist radio",
                        "Generated from your most-played artists · press R for fresh seeds",
                        &updated_hint,
                        theme.text_bright,
                        &sections.artists,
                        cursor_base,
                        2,
                        cx,
                    )
                    .into_any_element(),
                );
                cursor_base += sections.artists.len();
            }

            if !sections.recent.is_empty() {
                body_sections.push(
                    self.render_mix_shelf(
                        "recent",
                        "Inspired by recently played",
                        "Fresh stations seeded from your latest listening session",
                        &updated_hint,
                        theme.text_bright,
                        &sections.recent,
                        cursor_base,
                        4,
                        cx,
                    )
                    .into_any_element(),
                );
            }

            if show_liked {
                let liked_notice = div()
                    .w_full()
                    .p(px(20.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_default)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_secondary)
                            .child(format!(
                                "You have {} Liked Songs — open your library or press R to shuffle fresh radio mixes.",
                                self.liked_total.max(self.liked_songs.len())
                            )),
                    )
                    .child(
                        div()
                            .id("home-open-liked-cta")
                            .px(px(12.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(theme.accent_primary)
                            .text_size(px(12.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_on_accent)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.focus_handle.focus(window);
                                this.select_section(NavSection::LikedSongs, cx);
                            }))
                            .child("Open Liked Songs"),
                    );
                body_sections.push(liked_notice.into_any_element());
            }
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(14.0))
            .w_full()
            // Header Row: Greeting + 5 Filter Chips + Smart Shuffle Seeds [R]
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(px(26.0))
                            .line_height(px(32.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_bright)
                            .child("Home"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(filter_chip("home-chip-all", "All", HomeMixFilter::All, cx))
                            .child(filter_chip(
                                "home-chip-foryou",
                                "For you",
                                HomeMixFilter::ForYou,
                                cx,
                            ))
                            .child(filter_chip(
                                "home-chip-moods",
                                "Moods",
                                HomeMixFilter::Moods,
                                cx,
                            ))
                            .child(filter_chip(
                                "home-chip-top",
                                "Top tracks",
                                HomeMixFilter::TopSeeds,
                                cx,
                            ))
                            .child(filter_chip(
                                "home-chip-artists",
                                "Artists",
                                HomeMixFilter::ArtistSeeds,
                                cx,
                            ))
                            .child(filter_chip(
                                "home-chip-recent",
                                "Recent",
                                HomeMixFilter::RecentSeeds,
                                cx,
                            ))
                            .child(filter_chip(
                                "home-chip-liked",
                                "Liked",
                                HomeMixFilter::LikedSeeds,
                                cx,
                            ))
                            .child(
                                div()
                                    .id("home-refresh-btn")
                                    .pl(px(10.0))
                                    .pr(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(theme.surface_elevated)
                                    .border_1()
                                    .border_color(theme.border_strong)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_home_mixes(cx);
                                    }))
                                    .child(
                                        svg()
                                            .path("icons/refresh.svg")
                                            .size(px(12.0))
                                            .text_color(theme.text_primary),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_primary)
                                            .child(if self.is_loading_home {
                                                "Shuffling..."
                                            } else {
                                                "Shuffle"
                                            }),
                                    )
                                    .child(kbd_badge("R", &theme)),
                            ),
                    ),
            )
            // Scrollable Home v2 body
            .child(
                div()
                    .id("home-shelves-scroll")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.0))
                    .gap(px(14.0))
                    .overflow_y_scroll()
                    .children(body_sections),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_mix_shelf(
        &self,
        shelf_key: &'static str,
        eyebrow: &'static str,
        subtitle: &'static str,
        right_hint: &str,
        eyebrow_color: gpui::Rgba,
        mixes: &[&HomeMix],
        cursor_base: usize,
        palette_offset: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let right_text = SharedString::from(right_hint.to_string());

        // Rich moody cover backdrop tints matching Figma `Spotiflow — 00 Home`
        const COVER_BACKDROPS: [(u32, u32); 6] = [
            (0x3B2838, 0xD3869B),
            (0x24343B, 0x7DAEA3),
            (0x383222, 0xD8A657),
            (0x273629, 0xA9B665),
            (0x3D2525, 0xEA6962),
            (0x2A2F3D, 0x89B482),
        ];

        let cards = mixes.iter().enumerate().map(|(local_ix, mix)| {
            let global_ix = cursor_base + local_ix;
            let is_selected = self.selected_mix_index == global_ix;
            let is_playing_this = self.active_radio_uri.as_deref()
                == Some(mix.playlist_uri.as_str())
                && self.playback.is_playing;
            let (bg_hex, glow_hex) = COVER_BACKDROPS[(palette_offset + local_ix) % COVER_BACKDROPS.len()];

            let cached_cover = mix
                .cover_url
                .as_deref()
                .and_then(|u| self.cover_paths.get(u).cloned());

            let title = SharedString::from(mix.title.clone());
            let sub = SharedString::from(mix.subtitle.clone());
            let monogram = SharedString::from(mix.monogram.clone());
            let badge_clean = mix
                .seed_badge
                .trim_start_matches(['✦', '⚡', '☾', '★', '●', ' '])
                .to_string();
            let badge = SharedString::from(badge_clean);
            let count_txt = SharedString::from(format!("{} tracks", mix.track_count));

            let card_base = div()
                .id((shelf_key, local_ix))
                .flex_1()
                .min_w(px(148.0))
                .h(px(226.0))
                .p(px(10.0))
                .rounded(px(8.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .cursor_pointer();

            let card_styled = if is_playing_this {
                card_base
                    .bg(theme.surface_selected)
                    .border_1()
                    .border_color(theme.accent_connected)
            } else if is_selected {
                card_base
                    .bg(theme.surface_selected)
                    .border_1()
                    .border_color(theme.accent_primary)
            } else {
                card_base
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .hover(|s| {
                        s.bg(theme.surface_elevated)
                            .border_color(theme.border_default)
                    })
            };

            let cover_visual: AnyElement = if let Some(path) = cached_cover {
                let tint = rgb(bg_hex);
                div()
                    .size_full()
                    .relative()
                    .bg(tint)
                    // 1. Full-bleed cover art (no duplicate thumbnail or hard circles)
                    .child(img(path).size_full().object_fit(ObjectFit::Cover))
                    // 2. Retro CRT scanlines + smooth edge vignette + subtle theme color-grade
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                let x0 = f32::from(bounds.origin.x);
                                let y0 = f32::from(bounds.origin.y);
                                let w = f32::from(bounds.size.width);
                                let h = f32::from(bounds.size.height);
                                if w <= 1.0 || h <= 1.0 {
                                    return;
                                }

                                // Subtle theme color-grade so disparate low-res covers feel cohesive
                                let mut grade = tint;
                                grade.a = 0.14;
                                window.paint_quad(fill(bounds, grade));

                                // Fine horizontal CRT scanlines (1px every 3px) to mask upscaling blur
                                let scan_color = Rgba {
                                    r: 0.04,
                                    g: 0.04,
                                    b: 0.05,
                                    a: 0.22,
                                };
                                let mut y = 0.0f32;
                                while y < h {
                                    window.paint_quad(fill(
                                        Bounds {
                                            origin: point(px(x0), px(y0 + y)),
                                            size: size(px(w), px(1.0)),
                                        },
                                        scan_color,
                                    ));
                                    y += 3.0;
                                }

                                // Smooth top vignette (under tag pill)
                                let top_steps = 6usize;
                                let top_h = (h * 0.28).min(36.0);
                                let top_step_h = top_h / top_steps as f32;
                                for i in 0..top_steps {
                                    let t = 1.0 - (i as f32 / top_steps as f32);
                                    window.paint_quad(fill(
                                        Bounds {
                                            origin: point(px(x0), px(y0 + i as f32 * top_step_h)),
                                            size: size(px(w), px(top_step_h + 0.5)),
                                        },
                                        Rgba {
                                            r: 0.05,
                                            g: 0.05,
                                            b: 0.06,
                                            a: 0.34 * t * t,
                                        },
                                    ));
                                }

                                // Smooth bottom vignette (melts cover into dark card body)
                                let bot_steps = 10usize;
                                let bot_h = (h * 0.48).min(60.0);
                                let bot_step_h = bot_h / bot_steps as f32;
                                let bot_start = y0 + h - bot_h;
                                for i in 0..bot_steps {
                                    let t = (i as f32 + 1.0) / bot_steps as f32;
                                    window.paint_quad(fill(
                                        Bounds {
                                            origin: point(px(x0), px(bot_start + i as f32 * bot_step_h)),
                                            size: size(px(w), px(bot_step_h + 0.5)),
                                        },
                                        Rgba {
                                            r: 0.07,
                                            g: 0.07,
                                            b: 0.08,
                                            a: 0.62 * t * t,
                                        },
                                    ));
                                }
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                    // 3. Crisp inner hairline border
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(rgba(0xFFFFFF14)),
                    )
                    .into_any_element()
            } else {
                div()
                    .size_full()
                    .relative()
                    .bg(rgb(bg_hex))
                    .child(
                        div()
                            .absolute()
                            .left(px(76.0))
                            .top(px(26.0))
                            .size(px(136.0))
                            .rounded_full()
                            .bg(rgb(glow_hex))
                            .opacity(0.26),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(118.0))
                            .top(px(68.0))
                            .size(px(52.0))
                            .rounded_full()
                            .bg(rgba(0x1816168C)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(10.0))
                            .bottom(px(10.0))
                            .font_family(MONO_FONT)
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(19.0))
                            .line_height(px(24.0))
                            .text_color(rgb(0xDDC7A1))
                            .whitespace_nowrap()
                            .child(monogram),
                    )
                    .into_any_element()
            };

            let mix_for_open = (*mix).clone();
            let mix_for_play = (*mix).clone();

            card_styled
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected_mix_index = global_ix;
                    this.open_home_mix(mix_for_open.clone(), false, cx);
                }))
                // 1. CoverArt (`126px` height, rounded `6px`)
                .child(
                    div()
                        .w_full()
                        .h(px(126.0))
                        .rounded(px(6.0))
                        .overflow_hidden()
                        .relative()
                        .bg(rgb(bg_hex))
                        .child(cover_visual)
                        // Top-left live `● Playing` pill (only when active — keeps covers quiet)
                        .when(is_playing_this, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(8.0))
                                    .left(px(8.0))
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .bg(rgba(0x1B1B1BDC))
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(10.0))
                                    .line_height(px(13.0))
                                    .text_color(theme.accent_connected)
                                    .child("● Playing"),
                            )
                        })
                        // Bottom-right always-visible `QuickPlayBadge` (`34×34` circle)
                        .child(
                            div()
                                .id(("mix-quick-play", global_ix))
                                .absolute()
                                .right(px(8.0))
                                .bottom(px(8.0))
                                .size(px(34.0))
                                .rounded_full()
                                .bg(if is_playing_this {
                                    theme.accent_connected
                                } else if is_selected {
                                    theme.accent_primary
                                } else {
                                    rgba(0x1B1B1BD8)
                                })
                                .border_1()
                                .border_color(if is_playing_this {
                                    theme.accent_connected
                                } else if is_selected {
                                    theme.accent_primary
                                } else {
                                    theme.border_strong
                                })
                                .shadow_md()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| {
                                    s.bg(theme.accent_primary)
                                        .border_color(theme.accent_primary)
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.selected_mix_index = global_ix;
                                    if is_playing_this {
                                        this.bridge.send(UiCommand::TogglePlayPause);
                                    } else {
                                        this.open_home_mix(mix_for_play.clone(), true, cx);
                                    }
                                }))
                                .child(
                                    svg()
                                        .path(if is_playing_this {
                                            "icons/pause.svg"
                                        } else {
                                            "icons/play.svg"
                                        })
                                        .size(px(14.0))
                                        .text_color(if is_playing_this || is_selected {
                                            theme.text_on_accent
                                        } else {
                                            gpui::rgb(0xF6F5F1)
                                        }),
                                ),
                        ),
                )
                // 2. MixMeta
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .overflow_hidden()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .line_height(px(19.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if is_selected {
                                    theme.text_bright
                                } else {
                                    theme.text_primary
                                })
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .line_height(px(16.0))
                                .text_color(theme.text_secondary)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child(sub),
                        ),
                )
                // 3. MixFooter
                .child(
                    div()
                        .mt_auto()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(px(11.0))
                                .line_height(px(14.0))
                                .text_color(if is_selected {
                                    theme.accent_primary
                                } else {
                                    eyebrow_color
                                })
                                .whitespace_nowrap()
                                .child(badge),
                        )
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .text_size(px(11.0))
                                .line_height(px(14.0))
                                .text_color(theme.text_muted)
                                .whitespace_nowrap()
                                .child(count_txt),
                        ),
                )
        });

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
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
                            .items_center()
                            .gap(px(10.0))
                            .overflow_hidden()
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(11.0))
                                    .line_height(px(14.0))
                                    .text_color(eyebrow_color)
                                    .whitespace_nowrap()
                                    .child(eyebrow),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .line_height(px(16.0))
                                    .text_color(theme.text_muted)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.0))
                            .line_height(px(14.0))
                            .text_color(theme.text_subtle)
                            .whitespace_nowrap()
                            .child(right_text),
                    ),
            )
            .child(div().w_full().flex().gap(px(16.0)).children(cards))
    }
}
