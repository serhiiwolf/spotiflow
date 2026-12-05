use crate::models::{format_ms, NavSection, RepeatMode, UiCommand};
use crate::ui::app::{InputMode, OverlayKind, SpotiflowApp};
use crate::ui::components::{cover_thumbnail, play_circle_icon, MONO_FONT};
use gpui::{div, prelude::*, px, svg, Context, FontWeight, SharedString};

impl SpotiflowApp {
    /// Figma `BottomPlayerBar` (`6:244`, 84px) + `TUICommandStatusBar` (`6:292`, 28px).
    pub fn render_bottom_chrome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let pb = &self.playback;

        let (title, subtitle, current_uri, mini_cover) = match &pb.current_track {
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
                    cov,
                )
            }
            None => (
                SharedString::from("Nothing playing"),
                SharedString::from("Select a track or press Space"),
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
        let vol_pct = (pb.volume * 100.0).round() as u32;

        // 40 seamless pill scrubber steps (5px height, rounded outer container)
        let seek_steps = (0_usize..40).map(|step| {
            let frac = (step as f32 + 0.5) / 40.0;
            let filled = (step as f32 / 40.0) < progress_ratio;
            div()
                .id(("scrubber-seg", step))
                .flex_1()
                .h(px(5.0))
                .bg(if filled {
                    theme.accent_primary
                } else {
                    theme.surface_track_bg
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if duration_ms > 0 {
                        let target = (duration_ms as f32 * frac) as u32;
                        this.playback.position_ms = target;
                        this.bridge.send(UiCommand::SeekMs(target));
                        cx.notify();
                    }
                }))
        });

        // 20 seamless volume track steps (96px total width, 4px height)
        let vol_steps = (0_usize..20).map(|step| {
            let level = (step + 1) as f32 / 20.0;
            let filled = pb.volume >= (step as f32 / 20.0) + 0.01;
            div()
                .id(("vol-seg", step))
                .flex_1()
                .h(px(4.0))
                .bg(if filled {
                    theme.accent_primary
                } else {
                    theme.surface_track_bg
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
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
            .flex()
            .flex_col()
            .w_full()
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
                    // 1. NowPlayingLeft (280px)
                    .child(
                        div()
                            .w(px(280.0))
                            .h(px(52.0))
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(cover_thumbnail(
                                mini_cover,
                                48.0,
                                4.0,
                                theme.accent_command,
                            ))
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
                                            .text_size(px(12.0))
                                            .line_height(px(16.0))
                                            .text_color(theme.text_secondary)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .child(subtitle),
                                    ),
                            )
                            .child(
                                div()
                                    .id("player-like-btn")
                                    .size(px(22.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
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
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(20.0))
                                    // Shuffle
                                    .child(
                                        div()
                                            .id("bar-shuffle")
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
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
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.8))
                                            .on_click(cx.listener(|this, _, _, _| {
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
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.9))
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::TogglePlayPause);
                                            }))
                                            .child(play_circle_icon(pb.is_playing, &theme)),
                                    )
                                    // Next
                                    .child(
                                        div()
                                            .id("bar-next")
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.8))
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.bridge.send(UiCommand::NextTrack);
                                            }))
                                            .child(
                                                svg()
                                                    .path("icons/next.svg")
                                                    .size(px(18.0))
                                                    .text_color(theme.text_primary),
                                            ),
                                    )
                                    // Repeat
                                    .child(
                                        div()
                                            .id("bar-repeat")
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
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
                                            ),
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
                                            .flex_1()
                                            .h(px(5.0))
                                            .rounded_full()
                                            .overflow_hidden()
                                            .flex()
                                            .children(seek_steps),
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
                    // 3. VolumeAndQueue (280px)
                    .child(
                        div()
                            .w(px(280.0))
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .id("bar-queue-btn")
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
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
                                svg()
                                    .path("icons/volume.svg")
                                    .size(px(16.0))
                                    .text_color(theme.text_secondary),
                            )
                            .child(
                                div()
                                    .w(px(96.0))
                                    .h(px(4.0))
                                    .rounded_full()
                                    .overflow_hidden()
                                    .flex()
                                    .children(vol_steps),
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
                    .gap(px(12.0))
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
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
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
                    .child(div().flex_1())
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(12.0))
                            .text_color(theme.chrome_subtle)
                            .whitespace_nowrap()
                            .child(
                                "Space Play/Pause · j/k Move · 1-6 Nav · s Shuffle · R Similar · : Command",
                            ),
                    ),
            )
    }
}
