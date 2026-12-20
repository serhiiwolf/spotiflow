use crate::models::{format_total_duration, NavSection, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::components::{
    cover_thumbnail, hero_cover_art, kbd_badge, play_circle_icon, MONO_FONT,
};
use gpui::{div, prelude::*, px, svg, uniform_list, Context, FontWeight, SharedString};

impl SpotiflowApp {
    pub(super) fn render_collection_screen(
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
                                    })
                                    .when_some(
                                        match &self.active_section {
                                            NavSection::Playlist { id, name }
                                                if self.is_owned_playlist(id) =>
                                            {
                                                Some((id.clone(), name.clone()))
                                            }
                                            _ => None,
                                        },
                                        |d, (pl_id, pl_name)| {
                                            let is_confirming = self
                                                .confirm_delete_playlist_id
                                                .as_deref()
                                                == Some(pl_id.as_str());
                                            d.child(
                                                div()
                                                    .id("hero-delete-playlist-btn")
                                                    .px(px(12.0))
                                                    .py(px(8.0))
                                                    .rounded(px(6.0))
                                                    .bg(if is_confirming {
                                                        theme.accent_liked
                                                    } else {
                                                        theme.surface_elevated
                                                    })
                                                    .border_1()
                                                    .border_color(if is_confirming {
                                                        theme.accent_liked
                                                    } else {
                                                        theme.border_default
                                                    })
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(if is_confirming {
                                                        theme.text_on_accent
                                                    } else {
                                                        theme.text_secondary
                                                    })
                                                    .cursor_pointer()
                                                    .hover(|s| {
                                                        if is_confirming {
                                                            s
                                                        } else {
                                                            s.border_color(theme.accent_liked)
                                                                .text_color(theme.accent_liked)
                                                        }
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.focus_handle.focus(window);
                                                            if this
                                                                .confirm_delete_playlist_id
                                                                .as_deref()
                                                                == Some(pl_id.as_str())
                                                            {
                                                                this.confirm_delete_playlist_id =
                                                                    None;
                                                                this.bridge.send(
                                                                    UiCommand::DeletePlaylist {
                                                                        playlist_id: pl_id.clone(),
                                                                        playlist_name: pl_name
                                                                            .clone(),
                                                                    },
                                                                );
                                                            } else {
                                                                this.confirm_delete_playlist_id =
                                                                    Some(pl_id.clone());
                                                            }
                                                            cx.notify();
                                                        },
                                                    ))
                                                    .child(if is_confirming {
                                                        "Confirm delete?"
                                                    } else {
                                                        "Delete"
                                                    }),
                                            )
                                        },
                                    ),
                            ),
                    ),
            )
            // TrackTable (`6:164`)
            .child(self.render_track_table(cx))
    }
    pub(super) fn render_playlists_overview(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
    }
}
