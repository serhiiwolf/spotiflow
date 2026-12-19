use crate::models::{format_ms, NavSection, RepeatMode, UiCommand};
use crate::ui::app::{InputMode, OverlayKind, SpotiflowApp};
use crate::ui::components::{cover_thumbnail, play_circle_icon, MONO_FONT};
use gpui::{div, prelude::*, px, relative, svg, Context, FontWeight, SharedString, WindowControlArea};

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
        let vol_clamped = pb.volume.clamp(0.0, 1.0);
        let vol_pct = (vol_clamped * 100.0).round() as u32;

        // 40 invisible 16px-tall click targets overlaid on smooth continuous 5px pill scrubber
        let seek_steps = (0_usize..40).map(|step| {
            let frac = (step as f32 + 0.5) / 40.0;
            div()
                .id(("scrubber-seg", step))
                .flex_1()
                .h_full()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus_handle.focus(window);
                    if duration_ms > 0 {
                        let target = (duration_ms as f32 * frac) as u32;
                        this.playback.position_ms = target;
                        this.bridge.send(UiCommand::SeekMs(target));
                        cx.notify();
                    }
                }))
        });

        // 20 invisible 16px-tall click targets overlaid on smooth continuous 4px volume pill
        let vol_steps = (0_usize..20).map(|step| {
            let level = (step + 1) as f32 / 20.0;
            div()
                .id(("vol-seg", step))
                .flex_1()
                .h_full()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus_handle.focus(window);
                    this.playback.volume = level;
                    this.bridge.send(UiCommand::SetVolume(level));
                    cx.notify();
                }))
        });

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
                                            .text_color(theme.text_muted)
                                            .child(format_ms(pb.position_ms)),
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
                                                            .w(relative(progress_ratio))
                                                            .bg(theme.accent_primary),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .absolute()
                                                    .inset_0()
                                                    .flex()
                                                    .children(seek_steps),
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
                                    .id("bar-viz-btn")
                                    .occlude()
                                    .size(px(28.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .when(self.overlay == OverlayKind::Visualizer, |d| {
                                        d.bg(theme.surface_selected)
                                    })
                                    .hover(|s| s.bg(theme.surface_elevated))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_visualizer(cx);
                                    }))
                                    .child(
                                        svg()
                                            .path("icons/visualizer.svg")
                                            .size(px(16.0))
                                            .text_color(if self.overlay == OverlayKind::Visualizer {
                                                theme.accent_primary
                                            } else {
                                                theme.text_secondary
                                            }),
                                    ),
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
                                    .child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .flex()
                                            .children(vol_steps),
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
                                    .text_color(theme.text_muted)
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
                    .pl(px(14.0))
                    .pr(px(16.0))
                    .gap(px(10.0))
                    .bg(theme.surface_chrome)
                    .child(
                        div()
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
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(13.0))
                                    .text_color(theme.accent_command)
                                    .child(":"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.0))
                                    .text_color(status_left_text.1)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .child(status_left_text.0),
                            ),
                    )
                    .child(div().flex_1().min_w(px(8.0)))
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
                                        "Space Play · h/j/k/l Mixes · Tab Filter · F Flow · / Search · v Viz · d Devices"
                                    } else {
                                        "Space Play · j/k Move · h/l Seek · f Like · v Viz · d Devices · R Similar"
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
