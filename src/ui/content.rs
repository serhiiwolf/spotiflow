use crate::models::{
    format_followers, format_total_duration, ArtistAlbumFilter, ArtistSummary, ConnectionState,
    GenreCluster, HomeMix, HomeMixFilter, NavSection, UiCommand,
};
use crate::recommendations::primary_artist_key;
use crate::ui::app::{InputMode, SpotiflowApp};
use crate::ui::components::{
    cover_thumbnail, hero_cover_art, kbd_badge, play_circle_icon, MONO_FONT,
};
use crate::ui::theme::ThemeKind;
use crate::viz_sims::VizQuality;
use gpui::{
    canvas, div, fill, img, point, prelude::*, px, rgb, rgba, size, svg, uniform_list, AnyElement,
    Bounds, Context, FontWeight, ObjectFit, Rgba, SharedString,
};

impl SpotiflowApp {
    pub fn render_content(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();

        let body = match &self.active_section {
            NavSection::Home => self.render_home_screen(cx).into_any_element(),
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
                let mix_meta = self.home_mixes.iter().find(|m| &m.playlist_id == id);
                let owner = pl_meta
                    .map(|p| p.owner.clone())
                    .unwrap_or_else(|| "Spotify".to_string());
                let cover = pl_meta
                    .and_then(|p| p.cover_url.as_deref())
                    .or_else(|| mix_meta.and_then(|m| m.cover_url.as_deref()))
                    .and_then(|u| self.cover_paths.get(u).cloned());
                let title = name.clone();
                let desc = mix_meta
                    .map(|m| m.subtitle.clone())
                    .unwrap_or_else(|| {
                        format!("Curated playlist by {owner} · native 320kbps playback.")
                    });
                let tag = if id.starts_with("rec:") {
                    "SMART MIX · LOCAL ENGINE"
                } else if mix_meta.is_some() {
                    "RADIO MIX · SPCLIENT"
                } else {
                    "PLAYLIST · PUBLIC"
                };
                self.render_collection_screen(tag, &title, &desc, "SYNTH // 84", cover, cx)
                    .into_any_element()
            }
            NavSection::Artist { .. } => self.render_artist_screen(cx).into_any_element(),
            NavSection::Album {
                name,
                artist_name,
                release_year,
                cover_url,
                ..
            } => {
                let title = name.clone();
                let artist = artist_name.clone();
                let year = release_year.clone();
                let cover = cover_url
                    .as_deref()
                    .and_then(|u| self.cover_paths.get(u).cloned());
                let badge = format!("ALBUM // {year}");
                let desc = format!("← Backspace  ·  {artist} ↗");
                self.render_collection_screen("ALBUM", &title, &desc, &badge, cover, cx)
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
            .px(px(24.0))
            .pt(px(16.0))
            .pb(px(12.0))
            .overflow_hidden()
            .child(body)
    }

    /// Figma `Spotiflow — 00 Home v2 (Gruvbox Material Dark)` (`57:1018`):
    /// Greeting + Filter Chips + Smart Shuffle Refresh [R] + Jump Back In quick strip
    /// + Featured Radio Hero banner + Wider 4-column Radio Shelves (Top Tracks, Top Artists, Recent).
    fn render_home_screen(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
                .bg(theme.surface_selected)
                .border_1()
                .border_color(theme.accent_primary)
                .flex()
                .items_center()
                .gap(px(10.0))
                .cursor_pointer()
                .hover(|s| s.bg(theme.surface_elevated))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus_handle.focus(window);
                    this.play_instant_flow(cx);
                }))
                .child(
                    div()
                        .size(px(34.0))
                        .flex_none()
                        .rounded(px(6.0))
                        .bg(theme.accent_primary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_on_accent)
                        .child("✦"),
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
                        .text_size(px(9.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_on_accent)
                        .child("▶"),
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
                        .bg(theme.accent_liked)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(14.0))
                        .text_color(theme.text_on_accent)
                        .child("♥"),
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
                                            .border_color(theme.accent_primary)
                                            .font_family(MONO_FONT)
                                            .font_weight(FontWeight::BOLD)
                                            .text_size(px(10.0))
                                            .text_color(theme.accent_primary)
                                            .child("● FEATURED RADIO · TOP #1"),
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
                                            .child("▶  Play Now"),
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
                                            .child(kbd_badge("V", &theme)),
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
                                                .child("+ Seed From Current")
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
                        "Generated from your most-played artists · press r for fresh seeds",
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
                                "For You",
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
                                "Top Tracks",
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
                                                "Shuffle Seeds"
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
            let tag = if is_playing_this {
                SharedString::from("● PLAYING")
            } else {
                SharedString::from(mix.tag_label.clone())
            };
            let monogram = SharedString::from(mix.monogram.clone());
            let badge = SharedString::from(mix.seed_badge.clone());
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
                        // Top-left `MixTypePill` / live `● PLAYING` pill
                        .child(
                            div()
                                .absolute()
                                .top(px(8.0))
                                .left(px(8.0))
                                .px(px(7.0))
                                .py(px(3.0))
                                .rounded(px(4.0))
                                .bg(rgba(0x1B1B1BDC))
                                .font_family(MONO_FONT)
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(10.0))
                                .line_height(px(13.0))
                                .text_color(if is_playing_this {
                                    theme.accent_connected
                                } else {
                                    theme.accent_radio
                                })
                                .child(tag),
                        )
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
                                            theme.text_bright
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
                            // Hero Description (clickable artist link on Album Detail)
                            .child({
                                let album_artist = match &self.active_section {
                                    NavSection::Album { artist_name, .. } => {
                                        Some(artist_name.clone())
                                    }
                                    _ => None,
                                };
                                if let Some(artist_name) = album_artist {
                                    let artist_for_click = artist_name.clone();
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id("album-back-btn")
                                                .cursor_pointer()
                                                .text_size(px(12.0))
                                                .font_family(MONO_FONT)
                                                .text_color(theme.text_muted)
                                                .hover(|s| s.text_color(theme.text_bright))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.navigate_back(cx);
                                                }))
                                                .child("← Backspace"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(theme.text_muted)
                                                .child("·"),
                                        )
                                        .child(
                                            div()
                                                .id("album-artist-link")
                                                .cursor_pointer()
                                                .text_size(px(13.0))
                                                .line_height(px(18.0))
                                                .text_color(theme.text_secondary)
                                                .hover(|s| s.text_color(theme.accent_primary))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.open_artist_by_name(
                                                        artist_for_click.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .child(SharedString::from(format!(
                                                    "{artist_name} ↗"
                                                ))),
                                        )
                                        .into_any_element()
                                } else {
                                    div()
                                        .text_size(px(13.0))
                                        .line_height(px(18.0))
                                        .text_color(theme.text_secondary)
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .child(SharedString::from(description.to_string()))
                                        .into_any_element()
                                }
                            })
                            // HeroActions: PlayButton + Shuffle [s] + Radio / Similar [R]
                            .child(
                                div()
                                    .pt(px(4.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child({
                                        let current_in_view = self
                                            .playback
                                            .current_track
                                            .as_ref()
                                            .map(|ct| {
                                                self.visible_tracks()
                                                    .iter()
                                                    .any(|t| t.matches_playback(ct))
                                            })
                                            .unwrap_or(false);
                                        div()
                                            .id("hero-play-btn")
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.9))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let current_in_view = this
                                                    .playback
                                                    .current_track
                                                    .as_ref()
                                                    .map(|ct| {
                                                        this.visible_tracks()
                                                            .iter()
                                                            .any(|t| t.matches_playback(ct))
                                                    })
                                                    .unwrap_or(false);
                                                if current_in_view {
                                                    this.bridge.send(UiCommand::TogglePlayPause);
                                                } else {
                                                    this.activate_visible_row(0, false, cx);
                                                }
                                            }))
                                            .child(play_circle_icon(
                                                current_in_view && self.playback.is_playing,
                                                &theme,
                                            ))
                                    })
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
                                    )
                                    .when(self.active_section == NavSection::Queue, |d| {
                                        d.child(
                                            div()
                                                .id("hero-clear-queue-btn")
                                                .px(px(12.0))
                                                .py(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(theme.surface_elevated)
                                                .border_1()
                                                .border_color(theme.border_default)
                                                .font_family(MONO_FONT)
                                                .text_size(px(12.0))
                                                .text_color(theme.text_secondary)
                                                .cursor_pointer()
                                                .hover(|s| {
                                                    s.border_color(theme.accent_liked)
                                                        .text_color(theme.accent_liked)
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.clear_queue(cx);
                                                }))
                                                .child("Clear queue"),
                                        )
                                    })
                                    .when(self.active_section != NavSection::Queue, |d| {
                                        d.child(
                                            div()
                                                .id("hero-queue-all-btn")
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
                                                .hover(|s| s.border_color(theme.accent_primary))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.queue_all_visible(cx);
                                                }))
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .line_height(px(18.0))
                                                        .text_color(theme.text_primary)
                                                        .child("Queue all"),
                                                )
                                                .child(kbd_badge("Q", &theme)),
                                        )
                                    }),
                            ),
                    ),
            )
            // TrackTable (`6:164`)
            .child(self.render_track_table(cx))
    }

    /// Figma `Spotiflow — 02 Search v2 (Gruvbox Material Dark)` (`59:1089`):
    /// Single unified search bar lives in `TopBar` — no duplicate search input box here!
    fn render_search_screen(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let has_query = !self.search_query.trim().is_empty();
        let match_count = self.search_results.len();

        let modifier_chip = |id: &'static str,
                             flag: &'static str,
                             label: &'static str,
                             accent: gpui::Rgba,
                             cx: &mut Context<Self>| {
            let active = !flag.is_empty() && self.search_query.contains(flag);
            let is_all = flag.is_empty()
                && !self.search_query.contains("-s")
                && !self.search_query.contains("-a")
                && !self.search_query.contains("-p")
                && !self.search_query.contains("-b");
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
                        for f in ["-s ", "-a ", "-p ", "-b "] {
                            this.search_query = this.search_query.replace(f, "");
                        }
                    } else {
                        if !this.search_query.is_empty() && !this.search_query.ends_with(' ') {
                            this.search_query.push(' ');
                        }
                        this.search_query.push_str(flag);
                        this.search_query.push(' ');
                    }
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
                                                .replace("-a ", "")
                                                .replace("-s ", "")
                                                .replace("-p ", "")
                                                .replace("-b ", "")
                                                .trim()
                                                .to_string();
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
                d.child(self.render_track_table(cx))
            })
    }

    /// Studio Artist View (`NavSection::Artist`):
    /// Breadcrumb Back bar + Hero Header (`Play Top`, `Shuffle`, `Artist Radio`, `Mute`) +
    /// Popular Top Tracks + Discography (`All`/`Albums`/`Singles`) + Fans Also Like.
    fn render_artist_screen(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let profile = self.active_artist_profile.clone();

        let back_label = match self.nav_history.last() {
            Some(NavSection::Artist { name, .. }) => format!("← Back to {name}"),
            Some(NavSection::Home) => "← Back to Home".to_string(),
            _ => "← Back to Search".to_string(),
        };

        let Some(profile) = profile else {
            return div()
                .id("artist-screen-scroll")
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_color(theme.text_muted)
                .child("Loading artist profile...");
        };

        let artist = profile.artist.clone();
        let artist_avatar_path = artist
            .image_url
            .as_deref()
            .and_then(|u| self.cover_paths.get(u).cloned());
        let has_avatar = artist_avatar_path.is_some();
        let initials = artist.initials();
        let cluster = GenreCluster::classify(&artist.genres);
        let followers_chunk = artist
            .followers
            .map(|f| format!(" · {} followers", format_followers(f)))
            .unwrap_or_default();
        let hero_eyebrow = if !cluster.label().is_empty() {
            format!("Artist · {}{followers_chunk}", cluster.display_name())
        } else {
            format!("Artist{followers_chunk}")
        };
        let is_muted = self
            .muted_artists
            .iter()
            .any(|m| m.eq_ignore_ascii_case(&artist.name));

        let top_tracks = profile.top_tracks.clone();
        let play_tracks_btn = top_tracks.clone();
        let shuffle_tracks_btn = top_tracks.clone();
        let radio_artist = artist.to_top_artist();
        let mute_artist_name = artist.name.clone();

        let filtered_albums: Vec<_> = profile
            .albums
            .iter()
            .filter(|al| match self.artist_album_filter {
                ArtistAlbumFilter::All => true,
                ArtistAlbumFilter::Albums => al.album_type == "ALBUM",
                ArtistAlbumFilter::Singles => al.album_type == "SINGLE",
            })
            .cloned()
            .collect();

        let album_chip = |id: &'static str,
                          label: &'static str,
                          kind: ArtistAlbumFilter,
                          cx: &mut Context<Self>| {
            let selected = self.artist_album_filter == kind;
            div()
                .id(id)
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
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
                .cursor_pointer()
                .font_family(MONO_FONT)
                .text_size(px(10.0))
                .font_weight(FontWeight::BOLD)
                .text_color(if selected {
                    theme.text_on_accent
                } else {
                    theme.text_secondary
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.artist_album_filter = kind;
                    cx.notify();
                }))
                .child(label)
        };

        div()
            .id(SharedString::from(format!(
                "artist-screen-scroll-{}",
                artist.id
            )))
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .overflow_y_scroll()
            .gap(px(18.0))
            .pb(px(24.0))
            // 1. Breadcrumb row
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .id("artist-back-btn")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_default)
                            .hover(|s| {
                                s.bg(theme.surface_elevated)
                                    .border_color(theme.accent_info)
                            })
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.navigate_back(cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_bright)
                                    .child(back_label),
                            )
                            .child(kbd_badge("Backspace", &theme)),
                    ),
            )
            // 2. Hero Card
            .child(
                div()
                    .w_full()
                    .p(px(18.0))
                    .rounded(px(12.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .items_center()
                    .gap(px(20.0))
                    .child(
                        div()
                            .w(px(108.0))
                            .h(px(108.0))
                            .rounded_full()
                            .overflow_hidden()
                            .flex_shrink_0()
                            .bg(theme.accent_info)
                            .border_2()
                            .border_color(theme.border_strong)
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(artist_avatar_path, |d, path| {
                                d.child(
                                    img(path)
                                        .w(px(108.0))
                                        .h(px(108.0))
                                        .rounded_full()
                                        .object_fit(ObjectFit::Cover),
                                )
                            })
                            .when(!has_avatar, |d| {
                                d.child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .font_weight(FontWeight::BOLD)
                                        .text_size(px(34.0))
                                        .text_color(theme.text_on_accent)
                                        .child(initials),
                                )
                            }),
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
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(10.0))
                                    .text_color(theme.accent_info)
                                    .child(hero_eyebrow),
                            )
                            .child(
                                div()
                                    .text_size(px(28.0))
                                    .line_height(px(34.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_bright)
                                    .child(artist.name.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .children(artist.genres.iter().take(4).map(|g| {
                                        div()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_secondary)
                                            .child(g.to_uppercase())
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child(format!(
                                                "{} popular tracks · {} releases",
                                                top_tracks.len(),
                                                profile.albums.len()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .pt(px(4.0))
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("artist-play-top")
                                            .px(px(14.0))
                                            .py(px(7.0))
                                            .rounded(px(7.0))
                                            .bg(theme.accent_primary)
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_on_accent)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if !play_tracks_btn.is_empty() {
                                                    this.bridge.send(UiCommand::PlayTracks {
                                                        tracks: play_tracks_btn.clone(),
                                                        start_index: 0,
                                                        context_uri: None,
                                                        shuffle: false,
                                                    });
                                                } else {
                                                    this.bridge
                                                        .send(UiCommand::PlayUri(artist.uri.clone()));
                                                }
                                                cx.notify();
                                            }))
                                            .child("▶ Play Top"),
                                    )
                                    .child(
                                        div()
                                            .id("artist-shuffle-top")
                                            .px(px(14.0))
                                            .py(px(7.0))
                                            .rounded(px(7.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .hover(|s| s.border_color(theme.border_strong))
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_primary)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if !shuffle_tracks_btn.is_empty() {
                                                    this.bridge.send(UiCommand::PlayTracks {
                                                        tracks: shuffle_tracks_btn.clone(),
                                                        start_index: 0,
                                                        context_uri: None,
                                                        shuffle: true,
                                                    });
                                                }
                                                cx.notify();
                                            }))
                                            .child("⇄ Shuffle"),
                                    )
                                    .child(
                                        div()
                                            .id("artist-radio-btn")
                                            .px(px(14.0))
                                            .py(px(7.0))
                                            .rounded(px(7.0))
                                            .border_1()
                                            .border_color(theme.accent_radio)
                                            .hover(|s| s.bg(theme.surface_selected))
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.accent_radio)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.status_banner = Some((
                                                    format!(
                                                        "Generating {} Radio via spclient...",
                                                        radio_artist.name
                                                    ),
                                                    false,
                                                ));
                                                this.bridge.send(UiCommand::PlayArtistRadio {
                                                    artist: radio_artist.clone(),
                                                });
                                                cx.notify();
                                            }))
                                            .child("◎ Artist Radio"),
                                    )
                                    .child(
                                        div()
                                            .id("artist-mute-btn")
                                            .px(px(14.0))
                                            .py(px(7.0))
                                            .rounded(px(7.0))
                                            .bg(if is_muted {
                                                theme.surface_selected
                                            } else {
                                                theme.surface_elevated
                                            })
                                            .border_1()
                                            .border_color(if is_muted {
                                                theme.accent_liked
                                            } else {
                                                theme.border_default
                                            })
                                            .cursor_pointer()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(if is_muted {
                                                theme.accent_liked
                                            } else {
                                                theme.text_primary
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if is_muted {
                                                    if this.can_undo_feedback {
                                                        this.bridge
                                                            .send(UiCommand::UndoLastFeedback);
                                                    } else {
                                                        this.status_banner = Some((
                                                            format!(
                                                                "'{}' is muted (manage in Settings).",
                                                                mute_artist_name
                                                            ),
                                                            false,
                                                        ));
                                                    }
                                                } else {
                                                    this.bridge.send(UiCommand::MuteArtist {
                                                        artist_name: mute_artist_name.clone(),
                                                    });
                                                }
                                                cx.notify();
                                            }))
                                            .child(if is_muted {
                                                "⊘ Muted"
                                            } else {
                                                "⊘ Mute Artist"
                                            }),
                                    ),
                            ),
                    ),
            )
            // 3. Popular Top Tracks
            .child(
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
                                    .child("Popular tracks"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .child("j / k navigate · Enter play"),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .rounded(px(10.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .when(self.artist_loading && top_tracks.is_empty(), |d| {
                                d.child(
                                    div()
                                        .p(px(16.0))
                                        .text_size(px(12.5))
                                        .text_color(theme.text_muted)
                                        .child("Loading top tracks..."),
                                )
                            })
                            .when(!self.artist_loading && top_tracks.is_empty(), |d| {
                                d.child(
                                    div()
                                        .p(px(16.0))
                                        .text_size(px(12.5))
                                        .text_color(theme.text_muted)
                                        .child("No top tracks available for this artist."),
                                )
                            })
                            .children(top_tracks.iter().enumerate().map(|(ix, track)| {
                                let is_selected = self.selected_row == Some(ix);
                                let is_playing_row = self
                                    .playback
                                    .current_track
                                    .as_ref()
                                    .is_some_and(|c| c.matches_playback(track));
                                let is_liked = self.liked_uris.contains(&track.uri);
                                let cover = track
                                    .cover_url
                                    .as_deref()
                                    .and_then(|u| self.cover_paths.get(u).cloned());
                                let bpm_tag = self
                                    .track_bpms
                                    .get(&track.uri)
                                    .map(|b| format!("{b} BPM"));
                                let like_uri = track.uri.clone();
                                let row_tracks = top_tracks.clone();

                                div()
                                    .id(SharedString::from(format!("artist-track-{ix}")))
                                    .h(px(42.0))
                                    .w_full()
                                    .px(px(12.0))
                                    .border_b_1()
                                    .border_color(theme.border_subtle)
                                    .bg(if is_selected {
                                        theme.surface_selected
                                    } else {
                                        theme.surface_panel
                                    })
                                    .hover(|s| s.bg(theme.surface_elevated))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.selected_row = Some(ix);
                                        this.bridge.send(UiCommand::PlayTracks {
                                            tracks: row_tracks.clone(),
                                            start_index: ix,
                                            context_uri: None,
                                            shuffle: false,
                                        });
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .w(px(24.0))
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(if is_playing_row {
                                                theme.accent_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .child(if is_playing_row {
                                                "▶".to_string()
                                            } else {
                                                format!("{:>2}", ix + 1)
                                            }),
                                    )
                                    .child(cover_thumbnail(
                                        cover,
                                        28.0,
                                        4.0,
                                        theme.swatch_for_index(ix),
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(13.0))
                                            .font_weight(if is_playing_row {
                                                FontWeight::BOLD
                                            } else {
                                                FontWeight::SEMIBOLD
                                            })
                                            .text_color(if is_playing_row {
                                                theme.accent_primary
                                            } else {
                                                theme.text_bright
                                            })
                                            .child(track.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .w(px(210.0))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child(track.album.clone()),
                                    )
                                    .when_some(bpm_tag, |d, tag| {
                                        d.child(
                                            div()
                                                .px(px(6.0))
                                                .py(px(2.0))
                                                .rounded(px(4.0))
                                                .bg(theme.surface_elevated)
                                                .font_family(MONO_FONT)
                                                .text_size(px(9.5))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(theme.text_secondary)
                                                .child(tag),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("artist-like-{ix}")))
                                            .w(px(28.0))
                                            .cursor_pointer()
                                            .text_center()
                                            .text_size(px(14.0))
                                            .text_color(if is_liked {
                                                theme.accent_liked
                                            } else {
                                                theme.text_subtle
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.toggle_like_uri(&like_uri, cx);
                                            }))
                                            .child(if is_liked { "♥" } else { "♡" }),
                                    )
                                    .child(
                                        div()
                                            .w(px(46.0))
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_muted)
                                            .text_right()
                                            .child(track.formatted_duration()),
                                    )
                            })),
                    ),
            )
            // 4. Discography
            .when(!profile.albums.is_empty(), |d| {
                d.child(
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
                                .child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .font_weight(FontWeight::BOLD)
                                        .text_size(px(10.5))
                                        .text_color(theme.text_secondary)
                                        .child(format!("Discography ({})", filtered_albums.len())),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(album_chip(
                                            "alb-all",
                                            "All",
                                            ArtistAlbumFilter::All,
                                            cx,
                                        ))
                                        .child(album_chip(
                                            "alb-albums",
                                            "Albums",
                                            ArtistAlbumFilter::Albums,
                                            cx,
                                        ))
                                        .child(album_chip(
                                            "alb-singles",
                                            "Singles",
                                            ArtistAlbumFilter::Singles,
                                            cx,
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .gap(px(12.0))
                                .children(filtered_albums.into_iter().enumerate().map(
                                    |(idx, al)| {
                                        let cover = al
                                            .cover_url
                                            .as_deref()
                                            .and_then(|u| self.cover_paths.get(u).cloned());
                                        let has_cover = cover.is_some();
                                        let swatch = theme.swatch_for_index(idx + 2);
                                        let album_for_open = al.clone();
                                        let artist_for_album = profile.artist.name.clone();

                                        div()
                                            .id(SharedString::from(format!(
                                                "artist-album-{}-{}",
                                                idx, al.id
                                            )))
                                            .w(px(156.0))
                                            .p(px(10.0))
                                            .rounded(px(10.0))
                                            .bg(theme.surface_panel)
                                            .border_1()
                                            .border_color(theme.border_subtle)
                                            .hover(|s| {
                                                s.bg(theme.surface_elevated)
                                                    .border_color(theme.accent_secondary)
                                            })
                                            .cursor_pointer()
                                            .flex()
                                            .flex_col()
                                            .gap(px(8.0))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_album(
                                                    album_for_open.clone(),
                                                    artist_for_album.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                div()
                                                    .w(px(136.0))
                                                    .h(px(136.0))
                                                    .rounded(px(6.0))
                                                    .overflow_hidden()
                                                    .bg(swatch)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .when_some(cover, |d, path| {
                                                        d.child(
                                                            img(path)
                                                                .w(px(136.0))
                                                                .h(px(136.0))
                                                                .object_fit(ObjectFit::Cover),
                                                        )
                                                    })
                                                    .when(!has_cover, |d| {
                                                        d.child(
                                                            div()
                                                                .font_family(MONO_FONT)
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_size(px(18.0))
                                                                .text_color(theme.text_on_accent)
                                                                .child(al.release_year.clone()),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme.text_bright)
                                                    .child(al.name),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .font_family(MONO_FONT)
                                                            .text_size(px(10.0))
                                                            .text_color(theme.text_muted)
                                                            .child(al.release_year),
                                                    )
                                                    .child(
                                                        div()
                                                            .px(px(5.0))
                                                            .py(px(1.5))
                                                            .rounded(px(4.0))
                                                            .bg(theme.surface_elevated)
                                                            .font_family(MONO_FONT)
                                                            .text_size(px(9.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(theme.text_secondary)
                                                            .child(al.album_type),
                                                    ),
                                            )
                                    },
                                )),
                        ),
                )
            })
            // 5. Fans Also Like (Related Artists)
            .when(!profile.related_artists.is_empty(), |d| {
                d.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .font_family(MONO_FONT)
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(10.5))
                                .text_color(theme.text_secondary)
                                .child("FANS ALSO LIKE · RELATED ARTISTS"),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .gap(px(10.0))
                                .children(profile.related_artists.into_iter().enumerate().map(
                                    |(idx, rel)| {
                                        let cover = rel
                                            .image_url
                                            .as_deref()
                                            .and_then(|u| self.cover_paths.get(u).cloned());
                                        let has_cover = cover.is_some();
                                        let initials = rel.initials();
                                        let swatch = theme.swatch_for_index(idx + 4);
                                        let click_rel = rel.clone();

                                        div()
                                            .id(SharedString::from(format!(
                                                "related-artist-{}-{}",
                                                idx, rel.id
                                            )))
                                            .w(px(150.0))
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
                                            .gap(px(8.0))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_artist(click_rel.clone(), cx);
                                            }))
                                            .child(
                                                div()
                                                    .w(px(64.0))
                                                    .h(px(64.0))
                                                    .rounded_full()
                                                    .overflow_hidden()
                                                    .bg(swatch)
                                                    .border_2()
                                                    .border_color(theme.border_default)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .when_some(cover, |d, path| {
                                                        d.child(
                                                            img(path)
                                                                .w(px(64.0))
                                                                .h(px(64.0))
                                                                .object_fit(ObjectFit::Cover),
                                                        )
                                                    })
                                                    .when(!has_cover, |d| {
                                                        d.child(
                                                            div()
                                                                .font_family(MONO_FONT)
                                                                .font_weight(FontWeight::BOLD)
                                                                .text_size(px(18.0))
                                                                .text_color(theme.text_on_accent)
                                                                .child(initials),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .text_center()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_size(px(12.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme.text_bright)
                                                    .child(rel.name),
                                            )
                                    },
                                )),
                        ),
                )
            })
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

                                        let is_cursor = this.selected_row == Some(ix);

                                        let base = div()
                                            .id(("overview-pl", ix))
                                            .w_full()
                                            .h(px(56.0))
                                            .px(px(14.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(14.0))
                                            .cursor_pointer();

                                        let styled = if is_cursor {
                                            base.bg(theme.surface_selected)
                                                .border_1()
                                                .border_color(theme.accent_primary)
                                        } else {
                                            base.hover(|s| s.bg(theme.surface_elevated))
                                        };

                                        styled
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.selected_row = Some(ix);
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
                        .track_scroll(self.track_list_scroll.clone())
                        .h_full(),
                    ),
            )
            // Visualizer Quality, Audio Sync & Window card
            .child({
                let is_extra = self.viz.quality == VizQuality::Extra;
                let sync_ms = self.bridge.viz_tap().sync_delay_ms();
                div()
                    .p(px(18.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_radio)
                                    .child("VISUALIZER QUALITY & AUDIO SYNC"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("settings-viz-normal")
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(if !is_extra {
                                                theme.surface_selected
                                            } else {
                                                theme.surface_elevated
                                            })
                                            .border_1()
                                            .border_color(if !is_extra {
                                                theme.accent_primary
                                            } else {
                                                theme.border_default
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(if !is_extra {
                                                theme.text_bright
                                            } else {
                                                theme.text_secondary
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_viz_quality(VizQuality::Normal, cx);
                                            }))
                                            .child("Normal"),
                                    )
                                    .child(
                                        div()
                                            .id("settings-viz-extra")
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(if is_extra {
                                                theme.surface_selected
                                            } else {
                                                theme.surface_elevated
                                            })
                                            .border_1()
                                            .border_color(if is_extra {
                                                theme.accent_radio
                                            } else {
                                                theme.border_default
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(if is_extra {
                                                theme.text_bright
                                            } else {
                                                theme.text_secondary
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_viz_quality(VizQuality::Extra, cx);
                                            }))
                                            .child("Extra (HD)"),
                                    )
                                    .child(
                                        div()
                                            .ml(px(8.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .id("settings-sync-dec")
                                                    .px(px(8.0))
                                                    .py(px(5.0))
                                                    .rounded(px(5.0))
                                                    .bg(theme.surface_elevated)
                                                    .border_1()
                                                    .border_color(theme.border_default)
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_primary)
                                                    .cursor_pointer()
                                                    .hover(|s| s.border_color(theme.accent_primary))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.adjust_viz_sync_ms(-20, cx);
                                                    }))
                                                    .child("-20ms"),
                                            )
                                            .child(
                                                div()
                                                    .px(px(8.0))
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_bright)
                                                    .child(format!("Sync: {sync_ms} ms")),
                                            )
                                            .child(
                                                div()
                                                    .id("settings-sync-inc")
                                                    .px(px(8.0))
                                                    .py(px(5.0))
                                                    .rounded(px(5.0))
                                                    .bg(theme.surface_elevated)
                                                    .border_1()
                                                    .border_color(theme.border_default)
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_primary)
                                                    .cursor_pointer()
                                                    .hover(|s| s.border_color(theme.accent_primary))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.adjust_viz_sync_ms(20, cx);
                                                    }))
                                                    .child("+20ms"),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("settings-fullscreen-btn")
                            .px(px(12.0))
                            .py(px(7.0))
                            .rounded(px(6.0))
                            .bg(theme.surface_elevated)
                            .border_1()
                            .border_color(theme.border_default)
                            .font_family(MONO_FONT)
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .hover(|s| s.border_color(theme.accent_primary))
                            .on_click(cx.listener(|_, _, window, _| {
                                window.toggle_fullscreen();
                            }))
                            .child("⛶ Fullscreen (F11)"),
                    )
            })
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
            .id("settings-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .pb(px(12.0))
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
                            .child(concat!("v", env!("CARGO_PKG_VERSION"), " · .env + SQLite")),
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
                                    .child("Appearance & color scheme"),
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
                                    .gap(px(12.0))
                                    .w_full()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_bright)
                                            .child("Spotify account"),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_right()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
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
                            // Inline SPOTIFY_CLIENT_ID onboarding row
                            .child({
                                let editing_cid = self.input_mode == InputMode::ClientId;
                                let cid_display = if editing_cid {
                                    format!("{}|", self.client_id_input)
                                } else if !self.client_id_input.is_empty() {
                                    self.client_id_input.clone()
                                } else if self.has_client_id {
                                    "SPOTIFY_CLIENT_ID  ••••••••".to_string()
                                } else {
                                    "Paste SPOTIFY_CLIENT_ID...".to_string()
                                };
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .w_full()
                                    .child(
                                        div()
                                            .id("settings-client-id-input")
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .px(px(10.0))
                                            .py(px(7.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_chrome)
                                            .border_1()
                                            .border_color(if editing_cid {
                                                theme.accent_primary
                                            } else {
                                                theme.border_default
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(if editing_cid {
                                                theme.text_bright
                                            } else {
                                                theme.text_muted
                                            })
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .cursor_text()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.focus_handle.focus(window);
                                                this.input_mode = InputMode::ClientId;
                                                cx.notify();
                                            }))
                                            .child(SharedString::from(cid_display)),
                                    )
                                    .child(
                                        div()
                                            .id("settings-save-client-id")
                                            .px(px(12.0))
                                            .py(px(7.0))
                                            .rounded(px(6.0))
                                            .bg(theme.text_bright)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_on_accent)
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.9))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let id = this.client_id_input.trim().to_string();
                                                if !id.is_empty() {
                                                    this.bridge.send(UiCommand::SaveClientId(id));
                                                } else {
                                                    this.status_banner = Some((
                                                        "Click the Client ID field and paste your Spotify Client ID first."
                                                            .to_string(),
                                                        false,
                                                    ));
                                                }
                                                this.input_mode = InputMode::Normal;
                                                cx.notify();
                                            }))
                                            .child("Save"),
                                    )
                                    .child(
                                        div()
                                            .id("settings-open-config-folder")
                                            .px(px(12.0))
                                            .py(px(7.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_primary)
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(theme.accent_primary))
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::OpenConfigFolder);
                                            }))
                                            .child("Config folder"),
                                    )
                            })
                            .child(
                                div()
                                    .flex()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("settings-reauth-webapi")
                                            .px(px(14.0))
                                            .py(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_primary)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(theme.surface_selected)
                                                    .border_color(theme.accent_primary)
                                            })
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::ConnectWebApi);
                                            }))
                                            .child("Re-authorize Spotify"),
                                    )
                                    .child(
                                        div()
                                            .id("settings-logout-btn")
                                            .px(px(14.0))
                                            .py(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_panel)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.border_color(theme.accent_liked)
                                                    .text_color(theme.accent_liked)
                                            })
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::Logout);
                                            }))
                                            .child("Log out"),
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
                                    .gap(px(12.0))
                                    .w_full()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_bright)
                                            .child("Player engine · librespot"),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_right()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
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
            // Audio Output Device selector card (WASAPI)
            .child({
                let is_auto = self.selected_audio_output.is_none();
                let default_device_name = self
                    .audio_outputs
                    .iter()
                    .find(|d| d.is_default)
                    .map(|d| d.name.clone());
                let active_label = self
                    .active_audio_output
                    .clone()
                    .or_else(|| default_device_name.clone())
                    .unwrap_or_else(|| "No output device detected".to_string());

                let auto_subtitle = match &default_device_name {
                    Some(name) => format!("Follows Windows primary · {name}"),
                    None => "Follows Windows primary output automatically".to_string(),
                };

                let device_rows = self.audio_outputs.iter().enumerate().map(|(idx, dev)| {
                    let is_selected = self.selected_audio_output.as_deref() == Some(dev.name.as_str());
                    let is_active_now = self.active_audio_output.as_deref() == Some(dev.name.as_str());
                    let dev_name = dev.name.clone();
                    let is_default = dev.is_default;

                    div()
                        .id(("settings-audio-dev", idx))
                        .px(px(12.0))
                        .py(px(8.0))
                        .rounded(px(6.0))
                        .bg(if is_selected {
                            theme.surface_selected
                        } else {
                            theme.surface_elevated
                        })
                        .border_1()
                        .border_color(if is_selected {
                            theme.accent_primary
                        } else if is_active_now {
                            theme.accent_connected
                        } else {
                            theme.border_default
                        })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .cursor_pointer()
                        .hover(|s| s.border_color(theme.accent_primary))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_audio_output(Some(dev_name.clone()), cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .min_w(px(0.0))
                                .child(
                                    div()
                                        .font_family(MONO_FONT)
                                        .text_size(px(12.0))
                                        .text_color(if is_selected || is_active_now {
                                            theme.accent_connected
                                        } else {
                                            theme.text_muted
                                        })
                                        .child(if is_selected { "●" } else { "○" }),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(if is_selected {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if is_selected {
                                            theme.text_bright
                                        } else {
                                            theme.text_primary
                                        })
                                        .truncate()
                                        .child(SharedString::from(dev.name.clone())),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .flex_shrink_0()
                                .when(is_default, |el| {
                                    el.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(theme.surface_panel)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(10.0))
                                            .text_color(theme.text_secondary)
                                            .child("WIN DEFAULT"),
                                    )
                                })
                                .when(is_active_now, |el| {
                                    el.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(theme.surface_panel)
                                            .border_1()
                                            .border_color(theme.accent_connected)
                                            .font_family(MONO_FONT)
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.accent_connected)
                                            .child("PLAYING"),
                                    )
                                }),
                        )
                });

                div()
                    .p(px(18.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.accent_info)
                                            .child("Audio output · WASAPI"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_secondary)
                                            .child("System Default automatically switches output when headphones disconnect or Windows changes primary audio."),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.accent_connected)
                                            .child(SharedString::from(format!("● {active_label}"))),
                                    )
                                    .child(
                                        div()
                                            .id("settings-audio-refresh")
                                            .px(px(10.0))
                                            .py(px(5.0))
                                            .rounded(px(5.0))
                                            .bg(theme.surface_elevated)
                                            .border_1()
                                            .border_color(theme.border_default)
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_primary)
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(theme.accent_primary))
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::LoadAudioOutputs);
                                            }))
                                            .child("↻ Refresh"),
                                    ),
                            ),
                    )
                    // System Default (Auto-Follow) option
                    .child(
                        div()
                            .id("settings-audio-default")
                            .px(px(12.0))
                            .py(px(9.0))
                            .rounded(px(6.0))
                            .bg(if is_auto {
                                theme.surface_selected
                            } else {
                                theme.surface_elevated
                            })
                            .border_1()
                            .border_color(if is_auto {
                                theme.accent_primary
                            } else {
                                theme.border_default
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(theme.accent_primary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_audio_output(None, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(if is_auto {
                                                theme.accent_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .child(if is_auto { "●" } else { "○" }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_bright)
                                                    .child("System Default (Auto-Follow)"),
                                            )
                                            .child(
                                                div()
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child(SharedString::from(auto_subtitle)),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(11.0))
                                    .text_color(if is_auto {
                                        theme.accent_primary
                                    } else {
                                        theme.text_muted
                                    })
                                    .child(if is_auto { "ACTIVE · AUTO" } else { "AUTO" }),
                            ),
                    )
                    // Enumerated Windows output devices
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .children(device_rows),
                    )
            })
            // Visualizer Quality, Audio Sync & Window card
            .child({
                let is_extra = self.viz.quality == VizQuality::Extra;
                let sync_ms = self.bridge.viz_tap().sync_delay_ms();
                div()
                    .p(px(18.0))
                    .rounded(px(8.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.accent_radio)
                                    .child("VISUALIZER QUALITY & AUDIO SYNC"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("settings-viz-normal")
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(if !is_extra {
                                                theme.surface_selected
                                            } else {
                                                theme.surface_elevated
                                            })
                                            .border_1()
                                            .border_color(if !is_extra {
                                                theme.accent_primary
                                            } else {
                                                theme.border_default
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(if !is_extra {
                                                theme.text_bright
                                            } else {
                                                theme.text_secondary
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_viz_quality(VizQuality::Normal, cx);
                                            }))
                                            .child("Normal"),
                                    )
                                    .child(
                                        div()
                                            .id("settings-viz-extra")
                                            .px(px(12.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(if is_extra {
                                                theme.surface_selected
                                            } else {
                                                theme.surface_elevated
                                            })
                                            .border_1()
                                            .border_color(if is_extra {
                                                theme.accent_radio
                                            } else {
                                                theme.border_default
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .text_color(if is_extra {
                                                theme.text_bright
                                            } else {
                                                theme.text_secondary
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_viz_quality(VizQuality::Extra, cx);
                                            }))
                                            .child("Extra (HD)"),
                                    )
                                    .child(
                                        div()
                                            .ml(px(8.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .id("settings-sync-dec")
                                                    .px(px(8.0))
                                                    .py(px(5.0))
                                                    .rounded(px(5.0))
                                                    .bg(theme.surface_elevated)
                                                    .border_1()
                                                    .border_color(theme.border_default)
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_primary)
                                                    .cursor_pointer()
                                                    .hover(|s| s.border_color(theme.accent_primary))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.adjust_viz_sync_ms(-20, cx);
                                                    }))
                                                    .child("-20ms"),
                                            )
                                            .child(
                                                div()
                                                    .px(px(8.0))
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_bright)
                                                    .child(format!("Sync: {sync_ms} ms")),
                                            )
                                            .child(
                                                div()
                                                    .id("settings-sync-inc")
                                                    .px(px(8.0))
                                                    .py(px(5.0))
                                                    .rounded(px(5.0))
                                                    .bg(theme.surface_elevated)
                                                    .border_1()
                                                    .border_color(theme.border_default)
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_primary)
                                                    .cursor_pointer()
                                                    .hover(|s| s.border_color(theme.accent_primary))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.adjust_viz_sync_ms(20, cx);
                                                    }))
                                                    .child("+20ms"),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("settings-fullscreen-btn")
                            .px(px(12.0))
                            .py(px(7.0))
                            .rounded(px(6.0))
                            .bg(theme.surface_elevated)
                            .border_1()
                            .border_color(theme.border_default)
                            .font_family(MONO_FONT)
                            .text_size(px(12.0))
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .hover(|s| s.border_color(theme.accent_primary))
                            .on_click(cx.listener(|_, _, window, _| {
                                window.toggle_fullscreen();
                            }))
                            .child("⛶ Fullscreen (F11)"),
                    )
            })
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
                    .child(div().w(px(176.0)).child("ALBUM"))
                    .child(div().w(px(124.0)).child("TAG · BPM"))
                    .child(div().w(px(20.0)))
                    .child(div().w(px(20.0)))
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

                                let current_track = this.playback.current_track.clone();
                                let tracks = this.visible_tracks();

                                range
                                    .map(|ix| {
                                        let t = &tracks[ix];
                                        let is_playing = current_track
                                            .as_ref()
                                            .is_some_and(|ct| ct.matches_playback(t));
                                        let is_cursor = cursor_ix == Some(ix);
                                        let is_liked = this.liked_uris.contains(&t.uri);
                                        let is_autoplay_row = this.active_section == NavSection::Queue
                                            && this.autoplay_uris.contains(&t.uri);
                                        let uri_for_like = t.uri.clone();
                                        let track_for_dislike = t.clone();
                                        let name = SharedString::from(t.name.clone());
                                        let artists = SharedString::from(t.artists.clone());
                                        let album = SharedString::from(t.album.clone());
                                        let dur = SharedString::from(t.formatted_duration());
                                        let cached_cover = t
                                            .cover_url
                                            .as_deref()
                                            .and_then(|u| this.cover_paths.get(u).cloned());
                                        let swatch = theme.swatch_for_index(ix);
                                        let artist_key = primary_artist_key(&t.artists);
                                        let genre_cluster = this
                                            .artist_genres
                                            .get(&artist_key)
                                            .copied()
                                            .unwrap_or(GenreCluster::Unknown);
                                        let genre_label = genre_cluster.label();
                                        let genre_color = match genre_cluster {
                                            GenreCluster::Heavy => theme.accent_liked,
                                            GenreCluster::Chill => theme.accent_info,
                                            GenreCluster::Electronic => theme.accent_radio,
                                            GenreCluster::Indie => theme.accent_connected,
                                            GenreCluster::HipHop => theme.accent_command,
                                            GenreCluster::Rock => theme.accent_primary,
                                            GenreCluster::Pop => theme.accent_secondary,
                                            GenreCluster::Unknown => theme.text_muted,
                                        };
                                        let track_bpm = this.track_bpms.get(&t.uri).copied().or_else(
                                            || {
                                                if is_playing {
                                                    this.live_audio_vibe
                                                        .map(|(b, _)| b)
                                                        .filter(|&b| b >= 50)
                                                } else {
                                                    None
                                                }
                                            },
                                        );

                                        let base = div()
                                            .id(("track-row", ix))
                                            .w_full()
                                            .h(px(52.0))
                                            .px(px(14.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(14.0))
                                            .cursor_pointer();

                                        let row = if is_playing {
                                            base.bg(theme.surface_selected)
                                                .border_1()
                                                .border_color(theme.accent_primary)
                                        } else if is_cursor {
                                            base.bg(theme.surface_elevated)
                                                .border_1()
                                                .border_color(theme.border_default)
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
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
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
                                                        .when(is_autoplay_row, |r| {
                                                            r.child(
                                                                div()
                                                                    .px(px(5.0))
                                                                    .py(px(1.0))
                                                                    .rounded(px(3.0))
                                                                    .bg(theme.surface_selected)
                                                                    .border_1()
                                                                    .border_color(theme.accent_connected)
                                                                    .font_family(MONO_FONT)
                                                                    .text_size(px(9.0))
                                                                    .font_weight(FontWeight::BOLD)
                                                                    .text_color(theme.accent_connected)
                                                                    .child("AUTO"),
                                                            )
                                                        }),
                                                )
                                                .child({
                                                    let artist_for_open = t.artists.clone();
                                                    div()
                                                        .id(("row-artist-link", ix))
                                                        .text_size(px(12.0))
                                                        .line_height(px(16.0))
                                                        .text_color(theme.text_secondary)
                                                        .hover(|s| s.text_color(theme.accent_primary))
                                                        .whitespace_nowrap()
                                                        .overflow_hidden()
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.open_artist_by_name(
                                                                    artist_for_open.clone(),
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(artists)
                                                }),
                                        )
                                        // 4. Album (176px)
                                        .child(
                                            div()
                                                .w(px(176.0))
                                                .text_size(px(12.0))
                                                .line_height(px(16.0))
                                                .text_color(theme.text_muted)
                                                .whitespace_nowrap()
                                                .overflow_hidden()
                                                .child(album),
                                        )
                                        // 4b. Genre Tag Pill + Measured PCM BPM (124px)
                                        .child(
                                            div()
                                                .w(px(124.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .overflow_hidden()
                                                .when(!genre_label.is_empty(), |d| {
                                                    d.child(
                                                        div()
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(3.0))
                                                            .bg(theme.surface_panel)
                                                            .border_1()
                                                            .border_color(genre_color)
                                                            .font_family(MONO_FONT)
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_size(px(9.0))
                                                            .line_height(px(12.0))
                                                            .text_color(genre_color)
                                                            .whitespace_nowrap()
                                                            .child(genre_label),
                                                    )
                                                })
                                                .when_some(track_bpm, |d, bpm| {
                                                    d.child(
                                                        div()
                                                            .font_family(MONO_FONT)
                                                            .text_size(px(11.0))
                                                            .line_height(px(14.0))
                                                            .text_color(if is_playing {
                                                                theme.accent_primary
                                                            } else {
                                                                theme.text_secondary
                                                            })
                                                            .whitespace_nowrap()
                                                            .child(format!("{bpm} BPM")),
                                                    )
                                                }),
                                        )
                                        // 5. Add to Queue (+Q) + Liked Heart (15×15) + Dislike/Remove (✕)
                                        .when(this.active_section != NavSection::Queue, |r| {
                                            let track_for_queue = track_for_dislike.clone();
                                            r.child(
                                                div()
                                                    .id(("queue-add-row", ix))
                                                    .px(px(5.0))
                                                    .py(px(1.5))
                                                    .rounded(px(4.0))
                                                    .bg(theme.surface_panel)
                                                    .border_1()
                                                    .border_color(theme.border_default)
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(10.0))
                                                    .text_color(theme.text_secondary)
                                                    .hover(|s| {
                                                        s.border_color(theme.accent_info)
                                                            .text_color(theme.accent_info)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            this.queue_track(
                                                                track_for_queue.clone(),
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child("+Q"),
                                            )
                                        })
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
                                        .child({
                                            let is_queue_view =
                                                this.active_section == NavSection::Queue;
                                            let hide_remove = is_queue_view && ix == 0;
                                            div()
                                                .id(("dislike-row", ix))
                                                .size(px(20.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(4.0))
                                                .text_size(px(11.0))
                                                .text_color(if hide_remove {
                                                    theme.surface_canvas
                                                } else {
                                                    theme.text_muted
                                                })
                                                .when(!hide_remove, |d| {
                                                    d.hover(|s| {
                                                        s.text_color(theme.accent_liked)
                                                            .bg(theme.surface_panel)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            if is_queue_view {
                                                                this.remove_from_queue(ix, cx);
                                                            } else {
                                                                this.dislike_track(
                                                                    track_for_dislike.clone(),
                                                                    cx,
                                                                );
                                                            }
                                                        },
                                                    ))
                                                })
                                                .child(if hide_remove { "" } else { "✕" })
                                        })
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
