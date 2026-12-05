use crate::models::{format_ms, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::theme::Theme;
use gpui::{div, prelude::*, px, relative, Context, SharedString};

impl SpotiflowApp {
    pub fn render_player_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let pb = &self.playback;
        let (title, subtitle) = match &pb.current_track {
            Some(t) => (
                SharedString::from(t.name.clone()),
                SharedString::from(if t.album.is_empty() {
                    t.artists.clone()
                } else {
                    format!("{} • {}", t.artists, t.album)
                }),
            ),
            None => (
                SharedString::from("Нічого не відтворюється"),
                SharedString::from("Оберіть трек або підключіться через Spotify Connect"),
            ),
        };

        let progress_ratio = if pb.duration_ms > 0 {
            (pb.position_ms as f32 / pb.duration_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let duration_ms = pb.duration_ms;
        let vol_pct = (pb.volume * 100.0).round() as u32;

        // 20 clickable seek segments (clean, zero layout measurement overhead)
        let seek_segments = (0_usize..20).map(|step| {
            let frac = (step as f32 + 0.5) / 20.0;
            let filled = (step as f32 / 20.0) < progress_ratio;
            div()
                .id(("seek-step", step))
                .flex_1()
                .h(px(6.0))
                .bg(if filled {
                    Theme::accent()
                } else {
                    Theme::bg_surface_hover()
                })
                .cursor_pointer()
                .hover(|s| s.bg(Theme::accent_hover()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if duration_ms > 0 {
                        let target = (duration_ms as f32 * frac) as u32;
                        this.playback.position_ms = target;
                        this.bridge.send(UiCommand::SeekMs(target));
                        cx.notify();
                    }
                }))
        });

        // 10 clickable volume segments
        let volume_segments = (0_usize..10).map(|step| {
            let level = (step + 1) as f32 / 10.0;
            let active = pb.volume >= (step as f32 / 10.0) + 0.01;
            div()
                .id(("vol-step", step))
                .w(px(9.0))
                .h(px(8.0))
                .rounded_sm()
                .bg(if active {
                    Theme::accent()
                } else {
                    Theme::bg_surface_hover()
                })
                .cursor_pointer()
                .hover(|s| s.bg(Theme::accent_hover()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.playback.volume = level;
                    this.bridge.send(UiCommand::SetVolume(level));
                    cx.notify();
                }))
        });

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(86.0))
            .w_full()
            .px_4()
            .bg(Theme::bg_player_bar())
            .border_t_1()
            .border_color(Theme::border())
            .gap_4()
            // Left: Now Playing info
            .child(
                div()
                    .w(px(280.0))
                    .min_w(px(160.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .overflow_hidden()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(Theme::text_primary())
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(Theme::text_secondary())
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(subtitle),
                    ),
            )
            // Center: Transport buttons + Seek bar
            .child(
                div()
                    .flex_1()
                    .max_w(px(540.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(
                                div()
                                    .id("btn-prev")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .text_sm()
                                    .text_color(Theme::text_secondary())
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(Theme::text_primary()))
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.bridge.send(UiCommand::PrevTrack);
                                    }))
                                    .child("⏮"),
                            )
                            .child(
                                div()
                                    .id("btn-play-pause")
                                    .size(px(36.0))
                                    .rounded_full()
                                    .bg(Theme::accent())
                                    .text_color(Theme::bg_base())
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(Theme::accent_hover()))
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.bridge.send(UiCommand::TogglePlayPause);
                                    }))
                                    .child(if pb.is_loading {
                                        "…"
                                    } else if pb.is_playing {
                                        "⏸"
                                    } else {
                                        "▶"
                                    }),
                            )
                            .child(
                                div()
                                    .id("btn-next")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .text_sm()
                                    .text_color(Theme::text_secondary())
                                    .cursor_pointer()
                                    .hover(|s| s.text_color(Theme::text_primary()))
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.bridge.send(UiCommand::NextTrack);
                                    }))
                                    .child("⏭"),
                            ),
                    )
                    .child(
                        div()
                            .w(relative(1.0))
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(38.0))
                                    .text_xs()
                                    .text_color(Theme::text_muted())
                                    .child(format_ms(pb.position_ms)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .rounded_full()
                                    .overflow_hidden()
                                    .children(seek_segments),
                            )
                            .child(
                                div()
                                    .w(px(38.0))
                                    .flex()
                                    .justify_end()
                                    .text_xs()
                                    .text_color(Theme::text_muted())
                                    .child(format_ms(pb.duration_ms)),
                            ),
                    ),
            )
            // Right: Volume controls
            .child(
                div()
                    .w(px(210.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        div()
                            .id("btn-vol-down")
                            .px_1()
                            .text_xs()
                            .text_color(Theme::text_secondary())
                            .cursor_pointer()
                            .hover(|s| s.text_color(Theme::text_primary()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let v = (this.playback.volume - 0.1).max(0.0);
                                this.playback.volume = v;
                                this.bridge.send(UiCommand::SetVolume(v));
                                cx.notify();
                            }))
                            .child("−"),
                    )
                    .child(div().flex().items_center().gap(px(2.0)).children(volume_segments))
                    .child(
                        div()
                            .id("btn-vol-up")
                            .px_1()
                            .text_xs()
                            .text_color(Theme::text_secondary())
                            .cursor_pointer()
                            .hover(|s| s.text_color(Theme::text_primary()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let v = (this.playback.volume + 0.1).min(1.0);
                                this.playback.volume = v;
                                this.bridge.send(UiCommand::SetVolume(v));
                                cx.notify();
                            }))
                            .child("+"),
                    )
                    .child(
                        div()
                            .w(px(36.0))
                            .flex()
                            .justify_end()
                            .text_xs()
                            .text_color(Theme::text_muted())
                            .child(format!("{vol_pct}%")),
                    ),
            )
    }
}
