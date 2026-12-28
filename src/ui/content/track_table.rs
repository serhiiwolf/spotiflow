use super::camelot_key_badge;
use crate::models::{GenreCluster, NavSection, UiCommand};
use crate::recommendations::primary_artist_key;
use crate::ui::app::SpotiflowApp;
use crate::ui::components::{cover_thumbnail, MONO_FONT};
use gpui::{
    div, prelude::*, px, svg, uniform_list, Context, FontWeight, MouseButton, MouseDownEvent,
    MouseUpEvent, SharedString,
};

impl SpotiflowApp {
    pub(super) fn render_track_table(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let count = self.visible_tracks().len();

        let is_queue_header = self.active_section == NavSection::Queue;

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(4.0))
            .w_full()
            // Figma `TableHeader` (`6:165`) — columns match `TrackRow` 1:1
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(14.0))
                    .pt(px(6.0))
                    .pb(px(8.0))
                    .w_full()
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_muted)
                    .child(div().w(px(28.0)).flex_shrink_0().child("#"))
                    .child(div().w(px(36.0)).flex_shrink_0())
                    .child(div().flex_1().min_w(px(0.0)).child("TITLE"))
                    .child(div().w(px(144.0)).flex_shrink_0().child("ALBUM"))
                    .child(
                        div()
                            .w(px(200.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().flex_1().min_w(px(0.0)).child("TAG · BPM"))
                            .child(
                                div()
                                    .w(px(40.0))
                                    .flex_shrink_0()
                                    .text_center()
                                    .child("KEY"),
                            ),
                    )
                    .when(!is_queue_header, |d| d.child(div().w(px(28.0)).flex_shrink_0()))
                    .child(div().w(px(20.0)).flex_shrink_0())
                    .child(div().w(px(20.0)).flex_shrink_0())
                    .child(
                        div()
                            .w(px(48.0))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .child("TIME"),
                    )
                    .child(div().w(px(24.0)).flex_shrink_0())
                    .when(is_queue_header, |d| d.child(div().w(px(20.0)).flex_shrink_0())),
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
                                let playing_key = current_track
                                    .as_ref()
                                    .and_then(|ct| this.track_keys.get(&ct.uri).copied());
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
                                            GenreCluster::Heavy | GenreCluster::Punk => {
                                                theme.accent_liked
                                            }
                                            GenreCluster::Chill
                                            | GenreCluster::Classical
                                            | GenreCluster::Jazz => theme.accent_info,
                                            GenreCluster::Electronic
                                            | GenreCluster::Synthwave
                                            | GenreCluster::Dnb
                                            | GenreCluster::Phonk => theme.accent_radio,
                                            GenreCluster::Indie
                                            | GenreCluster::PostPunk
                                            | GenreCluster::Folk => theme.accent_connected,
                                            GenreCluster::HipHop | GenreCluster::RnbSoul => {
                                                theme.accent_command
                                            }
                                            GenreCluster::Rock | GenreCluster::Latin => {
                                                theme.accent_primary
                                            }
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

                                        let track_key = this.track_keys.get(&t.uri).copied();
                                        let key_slot_id =
                                            SharedString::from(format!("tbl-key-{ix}-{}", t.id));
                                        let is_key_hovered =
                                            this.hovered_key_slot.as_ref() == Some(&key_slot_id);
                                        let track_for_ctx = t.clone();
                                        let track_for_more = t.clone();
                                        let is_queue_view =
                                            this.active_section == NavSection::Queue;
                                        let is_queue_drag_src =
                                            is_queue_view && this.dragging_queue_row == Some(ix);
                                        let is_queue_drop_target = is_queue_view
                                            && this.dragging_queue_row.is_some()
                                            && this.drag_queue_target == Some(ix)
                                            && this.dragging_queue_row != Some(ix);

                                        let base = div()
                                            .id(("track-row", ix))
                                            .w_full()
                                            .h(px(52.0))
                                            .px(px(14.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(12.0))
                                            .cursor_pointer();

                                        let row = if is_queue_drop_target {
                                            base.bg(theme.surface_selected)
                                                .border_2()
                                                .border_color(theme.accent_primary)
                                        } else if is_queue_drag_src {
                                            base.bg(theme.surface_panel)
                                                .border_1()
                                                .border_color(theme.accent_primary)
                                        } else if is_playing {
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
                                            if this.dragging_queue_row.is_some() {
                                                this.finish_queue_drag(cx);
                                                return;
                                            }
                                            this.selected_row = Some(ix);
                                            this.activate_visible_row(ix, false, cx);
                                        }))
                                        .on_mouse_down(
                                            MouseButton::Right,
                                            cx.listener(
                                                move |this, ev: &MouseDownEvent, _window, cx| {
                                                    cx.stop_propagation();
                                                    this.selected_row = Some(ix);
                                                    let mx: f32 = ev.position.x.into();
                                                    let my: f32 = ev.position.y.into();
                                                    this.open_track_context_menu(
                                                        track_for_ctx.clone(),
                                                        Some(ix),
                                                        Some((mx, my)),
                                                        cx,
                                                    );
                                                },
                                            ),
                                        )
                                        .when(is_queue_view && ix >= 1, |d| {
                                            d.on_hover(cx.listener(
                                                move |this, hovered, _window, cx| {
                                                    if *hovered
                                                        && this.dragging_queue_row.is_some()
                                                    {
                                                        this.drag_queue_target = Some(ix);
                                                        cx.notify();
                                                    }
                                                },
                                            ))
                                            .on_mouse_up(
                                                MouseButton::Left,
                                                cx.listener(
                                                    move |this, _ev: &MouseUpEvent, _window, cx| {
                                                        if this.dragging_queue_row.is_some() {
                                                            this.drag_queue_target = Some(ix);
                                                            this.finish_queue_drag(cx);
                                                        }
                                                    },
                                                ),
                                            )
                                        })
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
                                        // 4. Album (144px)
                                        .child(
                                            div()
                                                .w(px(144.0))
                                                .flex_shrink_0()
                                                .text_size(px(12.0))
                                                .line_height(px(16.0))
                                                .text_color(theme.text_muted)
                                                .whitespace_nowrap()
                                                .overflow_hidden()
                                                .child(album),
                                        )
                                        // 4b. Genre Tag Pill + BPM + Fixed 40px Camelot Key (200px)
                                        .child(
                                            div()
                                                .w(px(200.0))
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w(px(0.0))
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .overflow_hidden()
                                                        .when(!genre_label.is_empty(), |d| {
                                                            d.child(
                                                                div()
                                                                    .flex_shrink_0()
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
                                                                    .flex_shrink_0()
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
                                                .child(camelot_key_badge(
                                                    key_slot_id,
                                                    track_key,
                                                    playing_key,
                                                    is_key_hovered,
                                                    theme,
                                                    cx,
                                                )),
                                        )
                                        // 5. Add to Queue (+Q) + Liked Heart (15×15) + Dislike/Remove (✕)
                                        .when(this.active_section != NavSection::Queue, |r| {
                                            let track_for_queue = track_for_dislike.clone();
                                            r.child(
                                                div()
                                                    .id(("queue-add-row", ix))
                                                    .w(px(28.0))
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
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
                                        // 7. Track context menu trigger (⋯)
                                        .child(
                                            div()
                                                .id(("more-row", ix))
                                                .w(px(24.0))
                                                .h(px(22.0))
                                                .rounded(px(4.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .font_family(MONO_FONT)
                                                .text_size(px(12.0))
                                                .text_color(theme.text_muted)
                                                .cursor_pointer()
                                                .hover(|s| {
                                                    s.bg(theme.surface_panel)
                                                        .text_color(theme.accent_primary)
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(
                                                        move |this,
                                                              ev: &MouseDownEvent,
                                                              _window,
                                                              cx| {
                                                            cx.stop_propagation();
                                                            this.selected_row = Some(ix);
                                                            let mx: f32 = ev.position.x.into();
                                                            let my: f32 = ev.position.y.into();
                                                            this.open_track_context_menu(
                                                                track_for_more.clone(),
                                                                Some(ix),
                                                                Some((mx, my)),
                                                                cx,
                                                            );
                                                        },
                                                    ),
                                                )
                                                .child("⋯"),
                                        )
                                        // 8. Queue drag-to-reorder handle (⋮⋮) for upcoming tracks (or 20px spacer on row 0)
                                        .when(is_queue_view && ix == 0, |d| {
                                            d.child(div().w(px(20.0)).flex_shrink_0())
                                        })
                                        .when(is_queue_view && ix >= 1, |d| {
                                            d.child(
                                                div()
                                                    .id(("drag-queue-row", ix))
                                                    .w(px(20.0))
                                                    .h(px(22.0))
                                                    .rounded(px(4.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(12.0))
                                                    .text_color(if is_queue_drag_src {
                                                        theme.accent_primary
                                                    } else {
                                                        theme.text_muted
                                                    })
                                                    .cursor_grab()
                                                    .hover(|s| {
                                                        s.bg(theme.surface_panel)
                                                            .text_color(theme.accent_primary)
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(
                                                            move |this,
                                                                  _ev: &MouseDownEvent,
                                                                  _window,
                                                                  cx| {
                                                                cx.stop_propagation();
                                                                this.selected_row = Some(ix);
                                                                this.dragging_queue_row = Some(ix);
                                                                this.drag_queue_target = Some(ix);
                                                                cx.notify();
                                                            },
                                                        ),
                                                    )
                                                    .on_mouse_up(
                                                        MouseButton::Left,
                                                        cx.listener(
                                                            move |this,
                                                                  _ev: &MouseUpEvent,
                                                                  _window,
                                                                  cx| {
                                                                cx.stop_propagation();
                                                                this.finish_queue_drag(cx);
                                                            },
                                                        ),
                                                    )
                                                    .child("⋮⋮"),
                                            )
                                        })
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
