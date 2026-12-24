use crate::lyrics::active_lyric_index;
use crate::models::{format_ms, LyricsKind, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::components::{cover_thumbnail, MONO_FONT};
use gpui::{div, prelude::*, px, uniform_list, AnyElement, Context, FontWeight, SharedString};

/// Virtual empty rows rendered above the first and below the last synced lyric line
/// so even the very first and last lines can scroll cleanly to the vertical center.
pub(crate) const LYRICS_SYNCED_PAD_ROWS: usize = 8;

/// Fixed height in pixels of each synced lyric row (and top/bottom spacer rows).
pub(crate) const LYRICS_ROW_HEIGHT: f32 = 56.0;

impl SpotiflowApp {
    pub fn render_lyrics_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let current_track = self.playback.current_track.clone();
        let active_lyrics = self.active_lyrics.clone();
        let is_loading = self.lyrics_loading;
        let offset_ms = self.lyrics_offset_ms;
        let auto_scroll = self.lyrics_auto_scroll;
        let cursor = self.lyrics_cursor;
        let position_ms = self.playback.position_ms;

        let Some(track) = current_track else {
            return div()
                .flex_1()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .child(render_instrumental_glyph(theme.text_muted, theme.text_secondary))
                .child(
                    div()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child("Nothing playing"),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child("Start a track to view synced lyrics · press L or Esc to return"),
                )
                .into_any_element();
        };

        let track_cover = track
            .cover_url
            .as_deref()
            .and_then(|u| self.cover_paths.get(u).cloned());
        let subtitle = if track.album.is_empty() {
            track.artists.clone()
        } else {
            format!("{} · {}", track.artists, track.album)
        };

        let matching_lyrics = active_lyrics
            .as_ref()
            .filter(|l| l.track_uri == track.uri);

        let (status_dot_color, status_text, is_synced) = if is_loading {
            (theme.text_muted, "Searching · LRCLIB...".to_string(), false)
        } else if let Some(ly) = matching_lyrics {
            let suffix = if ly.from_cache {
                "LRCLIB cached"
            } else {
                "LRCLIB"
            };
            match &ly.kind {
                LyricsKind::Synced(_) => (
                    theme.accent_primary,
                    format!("Synced · {suffix}"),
                    true,
                ),
                LyricsKind::Plain(_) => (
                    theme.text_secondary,
                    format!("Plain text · {suffix}"),
                    false,
                ),
                LyricsKind::Instrumental => (
                    theme.text_muted,
                    format!("Instrumental · {suffix}"),
                    false,
                ),
                LyricsKind::NotFound => (
                    theme.text_muted,
                    format!("Not found · {suffix}"),
                    false,
                ),
            }
        } else {
            (theme.text_muted, "Idle · LRCLIB".to_string(), false)
        };

        let offset_label = if offset_ms == 0 {
            "0.0s".to_string()
        } else {
            format!("{:+.2}s", offset_ms as f32 / 1000.0)
        };

        // LyricsHeader (72px, 4px grid, quiet chrome)
        let header = div()
            .w_full()
            .h(px(72.0))
            .flex_shrink_0()
            .rounded(px(12.0))
            .bg(theme.surface_panel)
            .border_1()
            .border_color(theme.border_subtle)
            .pl(px(16.0))
            .pr(px(20.0))
            .py(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.0))
                    .min_w_0()
                    .flex_1()
                    .child(cover_thumbnail(
                        track_cover,
                        48.0,
                        6.0,
                        theme.surface_elevated,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(SharedString::from(track.name.clone())),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(SharedString::from(subtitle)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .child(
                                div()
                                    .size(px(6.0))
                                    .rounded_full()
                                    .bg(status_dot_color),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_secondary)
                                    .child(SharedString::from(status_text)),
                            ),
                    )
                    .child(div().w(px(1.0)).h(px(16.0)).bg(theme.border_subtle))
                    .when(is_synced, |d| {
                        d.child(
                            div()
                                .rounded(px(6.0))
                                .bg(theme.surface_elevated)
                                .border_1()
                                .border_color(theme.border_subtle)
                                .px(px(8.0))
                                .py(px(4.0))
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id("lyrics-offset-minus")
                                        .px(px(4.0))
                                        .font_family(MONO_FONT)
                                        .text_size(px(11.0))
                                        .text_color(theme.text_muted)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(theme.text_primary))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.focus_handle.focus(window);
                                            this.adjust_lyrics_offset(-250, cx);
                                        }))
                                        .child("−"),
                                )
                                .child(
                                    div()
                                        .id("lyrics-offset-reset")
                                        .font_family(MONO_FONT)
                                        .text_size(px(11.0))
                                        .text_color(theme.text_primary)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.focus_handle.focus(window);
                                            this.lyrics_offset_ms = 0;
                                            if this.lyrics_auto_scroll {
                                                this.sync_lyrics_scroll_to_position(cx);
                                            }
                                            cx.notify();
                                        }))
                                        .child(SharedString::from(offset_label)),
                                )
                                .child(
                                    div()
                                        .id("lyrics-offset-plus")
                                        .px(px(4.0))
                                        .font_family(MONO_FONT)
                                        .text_size(px(11.0))
                                        .text_color(theme.text_muted)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(theme.text_primary))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.focus_handle.focus(window);
                                            this.adjust_lyrics_offset(250, cx);
                                        }))
                                        .child("+"),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("lyrics-refetch-btn")
                            .rounded(px(6.0))
                            .bg(theme.surface_elevated)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .pl(px(12.0))
                            .pr(px(8.0))
                            .py(px(4.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(theme.accent_primary))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.focus_handle.focus(window);
                                this.request_lyrics_for_current(true, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(theme.text_secondary)
                                    .child("Refetch"),
                            )
                            .child(
                                div()
                                    .rounded(px(4.0))
                                    .bg(theme.surface_canvas)
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .px(px(4.0))
                                    .py(px(2.0))
                                    .font_family(MONO_FONT)
                                    .text_size(px(10.0))
                                    .text_color(theme.text_muted)
                                    .child("r"),
                            ),
                    ),
            );

        // Stage body
        let stage: AnyElement = if is_loading {
            div()
                .flex_1()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .child(render_instrumental_glyph(theme.text_muted, theme.accent_primary))
                .child(
                    div()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child("Fetching lyrics"),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_secondary)
                        .child("Querying LRCLIB for synced timestamps"),
                )
                .into_any_element()
        } else if let Some(ly) = matching_lyrics {
            match &ly.kind {
                LyricsKind::Synced(lines) => {
                    let total = lines.len();
                    let padded_total = total + LYRICS_SYNCED_PAD_ROWS * 2;
                    let active_idx = active_lyric_index(lines, position_ms, offset_ms);
                    let list_view = uniform_list(
                        "lyrics-synced-list",
                        padded_total,
                        cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                            let theme = this.theme();
                            let lines_ref = match this
                                .active_lyrics
                                .as_ref()
                                .map(|l| &l.kind)
                            {
                                Some(LyricsKind::Synced(v)) => v,
                                _ => return Vec::new(),
                            };

                            range
                                .map(|slot| {
                                    if slot < LYRICS_SYNCED_PAD_ROWS
                                        || slot >= LYRICS_SYNCED_PAD_ROWS + lines_ref.len()
                                    {
                                        return div()
                                            .id(("lyric-pad", slot))
                                            .w_full()
                                            .h(px(LYRICS_ROW_HEIGHT))
                                            .into_any_element();
                                    }
                                    let ix = slot - LYRICS_SYNCED_PAD_ROWS;
                                    let line = &lines_ref[ix];
                                    let is_active = active_idx == Some(ix);
                                    let is_cursor = cursor == Some(ix);
                                    let is_past = active_idx.map(|a| ix < a).unwrap_or(false);
                                    let ts_label = format_ms(line.time_ms);
                                    let seek_ms = line.time_ms;
                                    let text_str = SharedString::from(line.text.clone());

                                    let row_bg = if is_active {
                                        theme.surface_panel
                                    } else if is_cursor {
                                        theme.surface_elevated
                                    } else {
                                        gpui::rgba(0x00000000)
                                    };
                                    let ts_color = if is_active {
                                        theme.accent_primary
                                    } else if is_cursor {
                                        theme.text_secondary
                                    } else {
                                        theme.text_muted
                                    };
                                    let text_color = if is_active || is_cursor {
                                        theme.text_primary
                                    } else if is_past {
                                        theme.text_muted
                                    } else {
                                        theme.text_secondary
                                    };
                                    let font_sz = if is_active { 24.0 } else { 18.0 };
                                    let weight = if is_active {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    };

                                    div()
                                        .id(("lyric-line", ix))
                                        .w_full()
                                        .h(px(LYRICS_ROW_HEIGHT))
                                        .flex()
                                        .justify_center()
                                        .child(
                                            div()
                                                .id(("lyric-line-hit", ix))
                                                .w(px(800.0))
                                                .max_w_full()
                                                .h(px(52.0))
                                                .px(px(20.0))
                                                .rounded(px(8.0))
                                                .bg(row_bg)
                                                .when(is_active, |d| {
                                                    d.border_1().border_color(theme.border_subtle)
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(16.0))
                                                .cursor_pointer()
                                                .hover(move |s| {
                                                    if is_active {
                                                        s
                                                    } else {
                                                        s.bg(theme.surface_elevated)
                                                    }
                                                })
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.focus_handle.focus(window);
                                                    this.playback.position_ms = seek_ms;
                                                    this.lyrics_auto_scroll = true;
                                                    this.lyrics_cursor = None;
                                                    this.last_lyrics_scrolled_idx = Some(ix);
                                                    this.animate_lyrics_to_slot(
                                                        ix + LYRICS_SYNCED_PAD_ROWS,
                                                        cx,
                                                    );
                                                    this.bridge.send(UiCommand::SeekMs(seek_ms));
                                                    cx.notify();
                                                }))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(20.0))
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(
                                                            div()
                                                                .w(px(56.0))
                                                                .flex_shrink_0()
                                                                .font_family(MONO_FONT)
                                                                .text_size(px(if is_active {
                                                                    12.0
                                                                } else {
                                                                    11.0
                                                                }))
                                                                .text_color(ts_color)
                                                                .child(SharedString::from(
                                                                    ts_label.clone(),
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .min_w_0()
                                                                .flex_1()
                                                                .text_size(px(font_sz))
                                                                .font_weight(weight)
                                                                .text_color(text_color)
                                                                .whitespace_nowrap()
                                                                .overflow_hidden()
                                                                .child(text_str),
                                                        ),
                                                )
                                                .when(is_cursor && !is_active, |d| {
                                                    d.child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(8.0))
                                                            .flex_shrink_0()
                                                            .child(
                                                                div()
                                                                    .font_family(MONO_FONT)
                                                                    .text_size(px(11.0))
                                                                    .text_color(theme.text_muted)
                                                                    .child(format!(
                                                                        "Seek {ts_label}"
                                                                    )),
                                                            )
                                                            .child(
                                                                div()
                                                                    .rounded(px(4.0))
                                                                    .bg(theme.surface_elevated)
                                                                    .border_1()
                                                                    .border_color(
                                                                        theme.border_subtle,
                                                                    )
                                                                    .px(px(4.0))
                                                                    .py(px(2.0))
                                                                    .font_family(MONO_FONT)
                                                                    .text_size(px(10.0))
                                                                    .text_color(
                                                                        theme.text_secondary,
                                                                    )
                                                                    .child("↵"),
                                                            ),
                                                    )
                                                }),
                                        )
                                        .into_any_element()
                                })
                                .collect()
                        }),
                    )
                    .track_scroll(self.lyrics_scroll.clone())
                    .flex_1()
                    .w_full();

                    div()
                        .relative()
                        .flex_1()
                        .w_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(list_view)
                        .when(!auto_scroll, |d| {
                            d.child(
                                div()
                                    .id("lyrics-resume-sync-btn")
                                    .absolute()
                                    .right(px(16.0))
                                    .bottom(px(12.0))
                                    .rounded(px(6.0))
                                    .bg(theme.surface_panel)
                                    .border_1()
                                    .border_color(theme.border_subtle)
                                    .pl(px(12.0))
                                    .pr(px(8.0))
                                    .py(px(6.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.resume_lyrics_sync(cx);
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(theme.text_primary)
                                            .child("Resume sync"),
                                    )
                                    .child(
                                        div()
                                            .rounded(px(4.0))
                                            .bg(theme.surface_canvas)
                                            .border_1()
                                            .border_color(theme.accent_primary)
                                            .px(px(4.0))
                                            .py(px(2.0))
                                            .font_family(MONO_FONT)
                                            .text_size(px(10.0))
                                            .text_color(theme.accent_primary)
                                            .child("g"),
                                    ),
                            )
                        })
                        .into_any_element()
                }
                LyricsKind::Plain(lines) => {
                    let total = lines.len();
                    uniform_list(
                        "lyrics-plain-list",
                        total,
                        cx.processor(move |this, range: std::ops::Range<usize>, _window, _cx| {
                            let theme = this.theme();
                            let lines_ref = match this.active_lyrics.as_ref().map(|l| &l.kind) {
                                Some(LyricsKind::Plain(v)) => v,
                                _ => return Vec::new(),
                            };
                            range
                                .map(|ix| {
                                    let text = &lines_ref[ix];
                                    let is_cursor = cursor == Some(ix);
                                    div()
                                        .id(("plain-lyric-line", ix))
                                        .w_full()
                                        .h(px(36.0))
                                        .flex()
                                        .justify_center()
                                        .child(
                                            div()
                                                .w(px(760.0))
                                                .max_w_full()
                                                .h_full()
                                                .px(px(16.0))
                                                .rounded(px(6.0))
                                                .when(is_cursor, |d| d.bg(theme.surface_elevated))
                                                .flex()
                                                .items_center()
                                                .text_size(px(16.0))
                                                .text_color(if is_cursor {
                                                    theme.text_primary
                                                } else {
                                                    theme.text_secondary
                                                })
                                                .whitespace_nowrap()
                                                .overflow_hidden()
                                                .child(SharedString::from(text.clone())),
                                        )
                                        .into_any_element()
                                })
                                .collect()
                        }),
                    )
                    .track_scroll(self.lyrics_scroll.clone())
                    .flex_1()
                    .w_full()
                    .into_any_element()
                }
                LyricsKind::Instrumental => render_empty_lyrics_state(
                    "Instrumental track",
                    "LRCLIB marked this track as instrumental · press L or Esc to return",
                    &theme,
                    cx,
                ),
                LyricsKind::NotFound => render_empty_lyrics_state(
                    "No lyrics found",
                    "No matching entry on LRCLIB · press L or Esc to return",
                    &theme,
                    cx,
                ),
            }
        } else {
            render_empty_lyrics_state(
                "No lyrics loaded",
                "Press r to query LRCLIB for this track",
                &theme,
                cx,
            )
        };

        div()
            .flex_1()
            .size_full()
            .px(px(28.0))
            .py(px(20.0))
            .flex()
            .flex_col()
            .gap(px(20.0))
            .min_h_0()
            .child(header)
            .child(stage)
            .into_any_element()
    }
}

fn render_instrumental_glyph(
    muted: gpui::Rgba,
    secondary: gpui::Rgba,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .child(div().w(px(2.0)).h(px(12.0)).rounded(px(1.0)).bg(muted))
        .child(div().w(px(2.0)).h(px(20.0)).rounded(px(1.0)).bg(secondary))
        .child(div().w(px(2.0)).h(px(16.0)).rounded(px(1.0)).bg(muted))
        .child(div().w(px(2.0)).h(px(8.0)).rounded(px(1.0)).bg(muted))
}

fn render_empty_lyrics_state(
    title: &'static str,
    subtitle: &'static str,
    theme: &crate::ui::theme::ThemePalette,
    cx: &mut Context<SpotiflowApp>,
) -> AnyElement {
    div()
        .flex_1()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .child(render_instrumental_glyph(theme.text_muted, theme.text_secondary))
        .child(
            div()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text_secondary)
                .child(subtitle),
        )
        .child(
            div()
                .id("lyrics-empty-retry-btn")
                .mt(px(4.0))
                .rounded(px(6.0))
                .bg(theme.surface_elevated)
                .border_1()
                .border_color(theme.border_subtle)
                .pl(px(12.0))
                .pr(px(8.0))
                .py(px(6.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(|s| s.border_color(theme.accent_primary))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus_handle.focus(window);
                    this.request_lyrics_for_current(true, cx);
                }))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_primary)
                        .child("Retry search"),
                )
                .child(
                    div()
                        .rounded(px(4.0))
                        .bg(theme.surface_canvas)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .px(px(4.0))
                        .py(px(2.0))
                        .font_family(MONO_FONT)
                        .text_size(px(10.0))
                        .text_color(theme.text_muted)
                        .child("r"),
                ),
        )
        .into_any_element()
}
