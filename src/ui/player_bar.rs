use crate::models::{format_ms, NavSection, RepeatMode, UiCommand};
use crate::ui::app::{InputMode, OverlayKind, SpotiflowApp};
use crate::ui::components::{cover_thumbnail, play_circle_icon, MONO_FONT};
use gpui::{
    canvas, div, prelude::*, px, relative, svg, Context, FontWeight, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ScrollWheelEvent, SharedString, WindowControlArea,
};

impl SpotiflowApp {
    /// Figma `BottomPlayerBar` (`6:244`, 84px) + `TUICommandStatusBar` (`6:292`, 28px).
    /// Empty spaces across both bottom bars act as `WindowControlArea::Drag` while
    /// interactive controls occlude the drag layer and outer edges stay free for Win32 resize.
    pub fn render_bottom_chrome(
        &self,
        is_maximized: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let pb = &self.playback;
        let edge_inset = if is_maximized { px(0.0) } else { px(6.0) };

        let (title, subtitle, current_uri, current_artist, mini_cover) = match &pb.current_track {
            Some(t) => {
                let sub = if t.album.is_empty() {
                    t.artists.clone()
                } else {
                    format!("{} · {}", t.artists, t.album)
                };
                let cov = t
                    .cover_url
                    .as_deref()
                    .and_then(|u| self.cover_paths.get(u).cloned());
                (
                    SharedString::from(t.name.clone()),
                    SharedString::from(sub),
                    Some(t.uri.clone()),
                    Some(t.artists.clone()),
                    cov,
                )
            }
            None => (
                SharedString::from("Nothing playing"),
                SharedString::from("Select a track or press Space"),
                None,
                None,
                None,
            ),
        };

        let is_current_liked = current_uri
            .as_deref()
            .map(|u| self.liked_uris.contains(u))
            .unwrap_or(false);

        let progress_ratio = if pb.duration_ms > 0 {
            (pb.position_ms as f32 / pb.duration_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let duration_ms = pb.duration_ms;
        let display_ratio = self.scrubbing_seek.unwrap_or(progress_ratio);
        let display_pos_ms = self
            .scrubbing_seek
            .map(|r| (duration_ms as f32 * r).round() as u32)
            .unwrap_or(pb.position_ms);
        let hover_seek_ratio = self.hover_seek_ratio;
        let is_scrubbing = self.scrubbing_seek.is_some();
        let show_seek_thumb = is_scrubbing || hover_seek_ratio.is_some();
        let vol_clamped = pb.volume.clamp(0.0, 1.0);
        let vol_pct = (vol_clamped * 100.0).round() as u32;
        let show_vol_thumb = self.hover_volume || self.dragging_volume;
        let seek_bounds_cell = self.seek_bar_bounds.clone();
        let vol_bounds_cell = self.volume_bar_bounds.clone();

        let (mode_label, mode_bg) = if self.overlay == OverlayKind::CommandPalette {
            ("COMMAND", theme.accent_command)
        } else if self.input_mode == InputMode::Search {
            ("SEARCH", theme.accent_info)
        } else {
            ("NORMAL", theme.accent_primary)
        };

        let status_left_text = if let Some((ref msg, is_err)) = self.status_banner {
            (
                SharedString::from(msg.clone()),
                if is_err {
                    theme.accent_liked
                } else {
                    theme.chrome_secondary
                },
            )
        } else {
            (
                SharedString::from(self.last_command_hint.clone()),
                theme.chrome_secondary,
            )
        };

        div()
            .relative()
            .flex()
            .flex_col()
            .w_full()
            // Background caption drag layer across all empty spaces in BottomPlayerBar & TUICommandStatusBar
            .child(
                div()
                    .id("bottom-drag-region")
                    .window_control_area(WindowControlArea::Drag)
                    .absolute()
                    .top(px(0.0))
                    .left(edge_inset)
                    .right(edge_inset)
                    .bottom(edge_inset),
            )
            // PlayerDivider (1px)
            .child(div().w_full().h(px(1.0)).bg(theme.border_default))
            // BottomPlayerBar (84px)
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(84.0))
                    .w_full()
                    .px(px(20.0))
                    .gap(px(24.0))
                    .bg(theme.surface_panel)
                    // 1. NowPlayingLeft (260px, shrinks gracefully on compact windows)
                    .child(
                        div()
                            .w(px(260.0))
                            .min_w(px(160.0))
                            .flex_shrink()
                            .h(px(52.0))
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(if pb.current_track.is_some() {
                                cover_thumbnail(mini_cover, 48.0, 4.0, theme.accent_command)
                            } else {
                                div()
                                    .size(px(48.0))
                                    .flex_none()
                                    .rounded(px(4.0))
                                    .bg(theme.surface_elevated)
                                    .border_1()
                                    .border_color(theme.border_default)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(18.0))
                                    .text_color(theme.accent_primary)
                                    .child("♬")
                                    .into_any_element()
                            })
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
                                            .text_color(theme.text_bright)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .id("player-artist-link")
                                            .occlude()
                                            .text_size(px(12.0))
                                            .line_height(px(16.0))
                                            .text_color(theme.text_secondary)
                                            .when_some(current_artist, |d, artist| {
                                                d.cursor_pointer()
                                                    .hover(|s| s.text_color(theme.accent_primary))
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.focus_handle.focus(window);
                                                            this.open_artist_by_name(
                                                                artist.clone(),
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                            })
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .child(subtitle),
                                    ),
                            )
                            .child(
                                div()
                                    .id("player-like-btn")
                                    .occlude()
                                    .size(px(26.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        if let Some(ref uri) = current_uri {
                                            this.toggle_like_uri(uri, cx);
                                        }
                                    }))
                                    .child(
                                        svg()
                                            .path(if is_current_liked {
                                                "icons/heart_filled.svg"
                                            } else {
                                                "icons/heart_outline.svg"
                                            })
                                            .size(px(16.0))
                                            .text_color(if is_current_liked {
                                                theme.accent_liked
                                            } else {
                                                theme.text_muted
                                            }),
                                    ),
                            ),
                    )
                    // 2. PlaybackCenter (flex_1)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.0))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(14.0))
                                    // Shuffle
                                    .child(
                                        div()
                                            .id("bar-shuffle")
                                            .occlude()
                                            .p(px(4.0))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.focus_handle.focus(window);
                                                let next = !this.playback.shuffle;
                                                this.playback.shuffle = next;
                                                this.bridge.send(UiCommand::SetShuffle(next));
                                                cx.notify();
                                            }))
                                            .child(
                                                svg()
                                                    .path("icons/shuffle.svg")
                                                    .size(px(16.0))
                                                    .text_color(if pb.shuffle {
                                                        theme.accent_primary
                                                    } else {
                                                        theme.text_secondary
                                                    }),
                                            ),
                                    )
                                    // Previous
                                    .child(
                                        div()
                                            .id("bar-prev")
                                            .occlude()
                                            .p(px(4.0))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.8))
                                            .on_click(cx.listener(|this, _, window, _| {
                                                this.focus_handle.focus(window);
                                                this.bridge.send(UiCommand::PrevTrack);
                                            }))
                                            .child(
                                                svg()
                                                    .path("icons/prev.svg")
                                                    .size(px(18.0))
                                                    .text_color(theme.text_primary),
                                            ),
                                    )
                                    // PlayButton (40px)
                                    .child(
                                        div()
                                            .id("bar-play-pause")
                                            .occlude()
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.9))
                                            .on_click(cx.listener(|this, _, window, _| {
                                                this.focus_handle.focus(window);
                                                this.bridge.send(UiCommand::TogglePlayPause);
                                            }))
                                            .child(play_circle_icon(pb.is_playing, &theme)),
                                    )
                                    // Next
                                    .child(
                                        div()
                                            .id("bar-next")
                                            .occlude()
                                            .p(px(4.0))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.8))
                                            .on_click(cx.listener(|this, _, window, _| {
                                                this.focus_handle.focus(window);
                                                this.bridge.send(UiCommand::NextTrack);
                                            }))
                                            .child(
                                                svg()
                                                    .path("icons/next.svg")
                                                    .size(px(18.0))
                                                    .text_color(theme.text_primary),
                                            ),
                                    )
                                    // Repeat (Off -> Context -> Track "1")
                                    .child(
                                        div()
                                            .id("bar-repeat")
                                            .occlude()
                                            .relative()
                                            .p(px(4.0))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.focus_handle.focus(window);
                                                let next = this.playback.repeat_mode.next();
                                                this.playback.repeat_mode = next;
                                                this.bridge.send(UiCommand::SetRepeat(next));
                                                cx.notify();
                                            }))
                                            .child(
                                                svg()
                                                    .path("icons/repeat.svg")
                                                    .size(px(16.0))
                                                    .text_color(
                                                        if pb.repeat_mode != RepeatMode::Off {
                                                            theme.accent_primary
                                                        } else {
                                                            theme.text_secondary
                                                        },
                                                    ),
                                            )
                                            .when(pb.repeat_mode == RepeatMode::Track, |d| {
                                                d.child(
                                                    div()
                                                        .absolute()
                                                        .top(px(0.0))
                                                        .right(px(0.0))
                                                        .px(px(2.5))
                                                        .rounded(px(3.0))
                                                        .bg(theme.accent_primary)
                                                        .font_family(MONO_FONT)
                                                        .text_size(px(8.0))
                                                        .line_height(px(10.0))
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(theme.text_on_accent)
                                                        .child("1"),
                                                )
                                            }),
                                    )
                                    // Smart Queue Autoplay toggle (a)
                                    .child(
                                        div()
                                            .id("bar-autoplay")
                                            .occlude()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .border_1()
                                            .border_color(if self.autoplay_enabled {
                                                theme.accent_connected
                                            } else {
                                                theme.border_subtle
                                            })
                                            .bg(if self.autoplay_enabled {
                                                theme.surface_selected
                                            } else {
                                                theme.surface_panel
                                            })
                                            .font_family(MONO_FONT)
                                            .text_size(px(9.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(if self.autoplay_enabled {
                                                theme.accent_connected
                                            } else {
                                                theme.text_muted
                                            })
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(theme.accent_connected))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.focus_handle.focus(window);
                                                let next = !this.autoplay_enabled;
                                                this.autoplay_enabled = next;
                                                this.bridge.send(UiCommand::SetAutoplay(next));
                                                cx.notify();
                                            }))
                                            .child("∞ AUTO"),
                                    ),
                            )
                            // ScrubberRow
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(720.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .line_height(px(16.0))
                                            .text_color(if is_scrubbing {
                                                theme.text_primary
                                            } else {
                                                theme.text_muted
                                            })
                                            .child(format_ms(display_pos_ms)),
                                    )
                                    .child(
                                        div()
                                            .id("bar-scrubber-hit")
                                            .occlude()
                                            .relative()
                                            .flex_1()
                                            .h(px(16.0))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                                    this.focus_handle.focus(window);
                                                    this.begin_seek_scrub(ev.position.x, cx);
                                                }),
                                            )
                                            .on_mouse_up(
                                                MouseButton::Left,
                                                cx.listener(|this, ev: &MouseUpEvent, _window, cx| {
                                                    this.finish_seek_scrub(ev.position.x, cx);
                                                }),
                                            )
                                            .on_mouse_up_out(
                                                MouseButton::Left,
                                                cx.listener(|this, ev: &MouseUpEvent, _window, cx| {
                                                    this.finish_seek_scrub(ev.position.x, cx);
                                                }),
                                            )
                                            .on_mouse_move(cx.listener(
                                                |this, ev: &MouseMoveEvent, _window, cx| {
                                                    this.update_seek_hover(
                                                        ev.position.x,
                                                        ev.pressed_button == Some(MouseButton::Left),
                                                        cx,
                                                    );
                                                },
                                            ))
                                            .on_hover(cx.listener(|this, hovered, _window, cx| {
                                                if !hovered && this.scrubbing_seek.is_none() {
                                                    this.hover_seek_ratio = None;
                                                    cx.notify();
                                                }
                                            }))
                                            .child(
                                                div()
                                                    .w_full()
                                                    .h(px(5.0))
                                                    .rounded_full()
                                                    .bg(theme.surface_track_bg)
                                                    .overflow_hidden()
                                                    .child(
                                                        div()
                                                            .h_full()
                                                            .w(relative(display_ratio))
                                                            .bg(theme.accent_primary),
                                                    ),
                                            )
                                            .when(show_seek_thumb && duration_ms > 0, |d| {
                                                d.child(
                                                    div()
                                                        .absolute()
                                                        .top(px(3.0))
                                                        .left(relative(display_ratio))
                                                        .ml(px(-5.0))
                                                        .size(px(10.0))
                                                        .rounded_full()
                                                        .bg(theme.text_primary)
                                                        .border_1()
                                                        .border_color(theme.accent_primary),
                                                )
                                            })
                                            .when_some(
                                                hover_seek_ratio.filter(|_| duration_ms > 0),
                                                |d, hr| {
                                                    let hover_ms =
                                                        (duration_ms as f32 * hr).round() as u32;
                                                    d.child(
                                                        div()
                                                            .absolute()
                                                            .bottom(px(18.0))
                                                            .left(relative(hr))
                                                            .ml(px(-22.0))
                                                            .px(px(6.0))
                                                            .py(px(2.0))
                                                            .rounded(px(4.0))
                                                            .bg(theme.surface_elevated)
                                                            .border_1()
                                                            .border_color(theme.border_subtle)
                                                            .font_family(MONO_FONT)
                                                            .text_size(px(10.0))
                                                            .line_height(px(12.0))
                                                            .text_color(theme.text_primary)
                                                            .whitespace_nowrap()
                                                            .child(format_ms(hover_ms)),
                                                    )
                                                },
                                            )
                                            .child(
                                                canvas(
                                                    move |bounds, _, _| {
                                                        seek_bounds_cell.set(bounds);
                                                    },
                                                    |_, _, _, _| {},
                                                )
                                                .absolute()
                                                .inset_0(),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(12.0))
                                            .line_height(px(16.0))
                                            .text_color(theme.text_muted)
                                            .child(format_ms(pb.duration_ms)),
                                    ),
                            ),
                    )
                    // 3. VolumeAndQueue (260px, shrinks gracefully on compact windows)
                    .child(
                        div()
                            .w(px(260.0))
                            .min_w(px(170.0))
                            .flex_shrink()
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .id("bar-waveform-btn")
                                    .occlude()
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .rounded(px(4.0))
                                    .bg(if self.active_section == NavSection::Waveform {
                                        theme.surface_panel
                                    } else {
                                        theme.surface_elevated
                                    })
                                    .border_1()
                                    .border_color(if self.active_section == NavSection::Waveform {
                                        theme.accent_primary
                                    } else {
                                        theme.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(if self.active_section == NavSection::Waveform {
                                        theme.accent_primary
                                    } else {
                                        theme.text_secondary
                                    })
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_waveform(cx);
                                    }))
                                    .child("W"),
                            )
                            .child(
                                div()
                                    .id("bar-lyrics-btn")
                                    .occlude()
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .rounded(px(4.0))
                                    .bg(if self.active_section == NavSection::Lyrics {
                                        theme.surface_panel
                                    } else {
                                        theme.surface_elevated
                                    })
                                    .border_1()
                                    .border_color(if self.active_section == NavSection::Lyrics {
                                        theme.accent_primary
                                    } else {
                                        theme.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(if self.active_section == NavSection::Lyrics {
                                        theme.accent_primary
                                    } else {
                                        theme.text_secondary
                                    })
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_lyrics(cx);
                                    }))
                                    .child("L"),
                            )
                            .child(
                                div()
                                    .id("bar-viz-btn")
                                    .occlude()
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .rounded(px(4.0))
                                    .bg(if self.overlay == OverlayKind::Visualizer {
                                        theme.surface_panel
                                    } else {
                                        theme.surface_elevated
                                    })
                                    .border_1()
                                    .border_color(if self.overlay == OverlayKind::Visualizer {
                                        theme.accent_primary
                                    } else {
                                        theme.border_subtle
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(if self.overlay == OverlayKind::Visualizer {
                                        theme.accent_primary
                                    } else {
                                        theme.text_secondary
                                    })
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_visualizer(cx);
                                    }))
                                    .child("v"),
                            )
                            .child(
                                div()
                                    .id("bar-queue-btn")
                                    .occlude()
                                    .p(px(4.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.select_section(NavSection::Queue, cx);
                                    }))
                                    .child(
                                        svg()
                                            .path("icons/queue.svg")
                                            .size(px(16.0))
                                            .text_color(if self.active_section == NavSection::Queue {
                                                theme.accent_primary
                                            } else {
                                                theme.text_secondary
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("bar-mute-btn")
                                    .occlude()
                                    .p(px(4.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(theme.surface_elevated))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_mute(cx);
                                    }))
                                    .on_scroll_wheel(cx.listener(
                                        |this, ev: &ScrollWheelEvent, _window, cx| {
                                            this.handle_volume_scroll(ev, cx);
                                        },
                                    ))
                                    .child(
                                        svg()
                                            .path("icons/volume.svg")
                                            .size(px(16.0))
                                            .text_color(if vol_clamped <= 0.005 {
                                                theme.accent_liked
                                            } else {
                                                theme.text_secondary
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("bar-volume-hit")
                                    .occlude()
                                    .relative()
                                    .w(px(96.0))
                                    .h(px(16.0))
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                            this.focus_handle.focus(window);
                                            this.begin_volume_drag(ev.position.x, cx);
                                        }),
                                    )
                                    .on_mouse_up(
                                        MouseButton::Left,
                                        cx.listener(|this, ev: &MouseUpEvent, _window, cx| {
                                            this.finish_volume_drag(ev.position.x, cx);
                                        }),
                                    )
                                    .on_mouse_up_out(
                                        MouseButton::Left,
                                        cx.listener(|this, ev: &MouseUpEvent, _window, cx| {
                                            this.finish_volume_drag(ev.position.x, cx);
                                        }),
                                    )
                                    .on_mouse_move(cx.listener(
                                        |this, ev: &MouseMoveEvent, _window, cx| {
                                            this.update_volume_drag(
                                                ev.position.x,
                                                ev.pressed_button == Some(MouseButton::Left),
                                                cx,
                                            );
                                        },
                                    ))
                                    .on_scroll_wheel(cx.listener(
                                        |this, ev: &ScrollWheelEvent, _window, cx| {
                                            this.handle_volume_scroll(ev, cx);
                                        },
                                    ))
                                    .on_hover(cx.listener(|this, hovered, _window, cx| {
                                        if this.hover_volume != *hovered {
                                            this.hover_volume = *hovered;
                                            cx.notify();
                                        }
                                    }))
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(4.0))
                                            .rounded_full()
                                            .bg(theme.surface_track_bg)
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(vol_clamped))
                                                    .bg(theme.accent_primary),
                                            ),
                                    )
                                    .when(show_vol_thumb, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .top(px(3.0))
                                                .left(relative(vol_clamped))
                                                .ml(px(-5.0))
                                                .size(px(10.0))
                                                .rounded_full()
                                                .bg(theme.text_primary)
                                                .border_1()
                                                .border_color(theme.accent_primary),
                                        )
                                    })
                                    .child(
                                        canvas(
                                            move |bounds, _, _| {
                                                vol_bounds_cell.set(bounds);
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .inset_0(),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(32.0))
                                    .flex()
                                    .justify_end()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .line_height(px(16.0))
                                    .text_color(if show_vol_thumb {
                                        theme.text_primary
                                    } else {
                                        theme.text_muted
                                    })
                                    .child(format!("{vol_pct}%")),
                            ),
                    ),
            )
            // StatusDivider (1px)
            .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
            // Figma `TUICommandStatusBar` (`6:292`, 28px)
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(28.0))
                    .w_full()
                    .overflow_hidden()
                    .pl(px(14.0))
                    .pr(px(16.0))
                    .gap(px(10.0))
                    .bg(theme.surface_chrome)
                    .child(
                        div()
                            .flex_none()
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(mode_bg)
                            .font_family(MONO_FONT)
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(11.0))
                            .line_height(px(14.0))
                            .text_color(theme.text_on_accent)
                            .child(mode_label),
                    )
                    .child(
                        div()
                            .id("statusbar-cmd-trigger")
                            .occlude()
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .px(px(4.0))
                            .py(px(2.0))
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.focus_handle.focus(window);
                                this.status_banner = None;
                                this.open_command_palette(cx);
                            }))
                            .child(
                                div()
                                    .flex_none()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(13.0))
                                    .text_color(theme.accent_command)
                                    .child(":"),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(status_left_text.1)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(status_left_text.0),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(theme.chrome_subtle)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(if self.active_section == NavSection::Home {
                                        "Space Play · h/j/k/l Mixes · Tab Filter · F Flow · L Lyrics · / Search · v Viz · d Devices"
                                    } else if self.active_section == NavSection::Lyrics {
                                        "Space Play · j/k Scroll · Enter Seek · g Sync · [ / ] Offset · r Refetch · L / Esc Close"
                                    } else if self.active_section == NavSection::Waveform {
                                        "Space Play · h/l Seek ±10s · Scroll ±5s · L Lyrics · v Viz · W / Esc Close"
                                    } else if self.active_section == NavSection::Queue {
                                        "Space Play · j/k Move · Shift+J/K Reorder · Del Remove · L Lyrics · v Viz · d Devices"
                                    } else {
                                        "Space Play · j/k Move · h/l Seek · f Like · L Lyrics · v Viz · d Devices · R Similar"
                                    }),
                            )
                            .child(
                                div()
                                    .id("statusbar-manual-btn")
                                    .occlude()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(theme.chrome_surface)
                                    .border_1()
                                    .border_color(if self.overlay == OverlayKind::Manual {
                                        theme.accent_primary
                                    } else {
                                        theme.chrome_border
                                    })
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(11.0))
                                    .text_color(theme.chrome_text)
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_manual(cx);
                                    }))
                                    .child("? Help"),
                            ),
                    ),
            )
    }
}
