use crate::audio_viz::WAVEFORM_BINS;
use crate::models::{format_ms, LyricsKind, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::components::{cover_thumbnail, MONO_FONT};
use crate::ui::visualizer::with_alpha;
use gpui::{
    canvas, div, fill, point, prelude::*, px, relative, size, Bounds, Context, FontWeight,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollWheelEvent,
    SharedString, Window,
};

fn ratio_from_bounds(bounds: Bounds<Pixels>, x: Pixels) -> Option<f32> {
    let left: f32 = bounds.origin.x.into();
    let width: f32 = bounds.size.width.into();
    if width <= 1.0 {
        return None;
    }
    let px_x: f32 = x.into();
    Some(((px_x - left) / width).clamp(0.0, 1.0))
}

fn bin_at_ratio(bins: &[u8; WAVEFORM_BINS], ratio: f32) -> u8 {
    let idx = ((ratio.clamp(0.0, 0.9999)) * WAVEFORM_BINS as f32) as usize;
    bins[idx.min(WAVEFORM_BINS - 1)]
}

fn format_relative_peak_db(raw: u8, track_max: u8) -> String {
    if raw == 0 || track_max == 0 {
        return "--".to_string();
    }
    let rel = (raw as f32 / track_max as f32).clamp(0.02, 1.0);
    let db = 20.0 * rel.log10();
    if db.abs() < 0.05 {
        "0.0 dB".to_string()
    } else {
        format!("{db:.1} dB")
    }
}

fn sampled_bin_at_ratio(bins: &[u8; WAVEFORM_BINS], ratio: f32) -> f32 {
    let f = ratio.clamp(0.0, 1.0) * (WAVEFORM_BINS - 1) as f32;
    let i0 = (f.floor() as usize).min(WAVEFORM_BINS - 1);
    let i1 = (i0 + 1).min(WAVEFORM_BINS - 1);
    let b0 = bins[i0];
    let b1 = bins[i1];
    if b0 == 0 && b1 == 0 {
        return 0.0;
    }
    if b0 > 0 && b1 > 0 {
        let frac = f - i0 as f32;
        b0 as f32 * (1.0 - frac) + b1 as f32 * frac
    } else if (f - i0 as f32) < 0.5 {
        b0 as f32
    } else {
        b1 as f32
    }
}

fn paint_waveform_bars(
    bounds: Bounds<Pixels>,
    bins: &[u8; WAVEFORM_BINS],
    play_ratio: f32,
    hover_ratio: Option<f32>,
    accent: gpui::Rgba,
    track_bg: gpui::Rgba,
    unmeasured: gpui::Rgba,
    datum: gpui::Rgba,
    needle: gpui::Rgba,
    window: &mut Window,
) {
    let ox: f32 = bounds.origin.x.into();
    let oy: f32 = bounds.origin.y.into();
    let w: f32 = bounds.size.width.into();
    let h: f32 = bounds.size.height.into();
    if w <= 8.0 || h <= 8.0 {
        return;
    }

    // Dynamic auto-range over measured bins so quiet tracks still render full studio contrast
    let mut min_val = 255.0_f32;
    let mut max_val = 0.0_f32;
    for &b in bins.iter() {
        if b > 0 {
            let v = b as f32;
            if v < min_val {
                min_val = v;
            }
            if v > max_val {
                max_val = v;
            }
        }
    }
    let scale_hi = max_val.max(24.0);
    let scale_lo = if max_val > min_val + 8.0 {
        (min_val * 0.72).max(1.0)
    } else {
        0.0
    };
    let span = (scale_hi - scale_lo).max(16.0);

    let mid_y = oy + h * 0.5;
    // 1px center datum hairline
    window.paint_quad(fill(
        Bounds::new(point(px(ox), px(mid_y - 0.5)), size(px(w), px(1.0))),
        datum,
    ));

    let bar_w = 3.0_f32;
    let gap = 2.0_f32;
    let step = bar_w + gap;
    let count = ((w + gap) / step).floor().max(1.0) as usize;
    let pad_v = 10.0_f32;
    let max_bh = (h - pad_v * 2.0).max(8.0);
    let preview_color = with_alpha(accent, 0.52);
    let (p_lo, p_hi) = match hover_ratio {
        Some(hr) => (play_ratio.min(hr), play_ratio.max(hr)),
        None => (-1.0, -1.0),
    };

    for i in 0..count {
        let bx = ox + i as f32 * step;
        let r = if count > 1 {
            i as f32 / (count - 1) as f32
        } else {
            0.0
        };
        let raw = sampled_bin_at_ratio(bins, r);
        let in_preview = hover_ratio.is_some() && r >= p_lo && r <= p_hi;

        let (bh, color) = if raw <= 0.5 {
            (2.0, if in_preview { preview_color } else { unmeasured })
        } else {
            let norm = ((raw - scale_lo) / span).clamp(0.0, 1.0);
            let shaped = 0.10 + 0.90 * norm.powf(1.35);
            let bh = (shaped * max_bh).max(8.0);
            let color = if r <= play_ratio {
                accent
            } else if in_preview {
                preview_color
            } else {
                track_bg
            };
            (bh, color)
        };

        window.paint_quad(
            fill(
                Bounds::new(point(px(bx), px(mid_y - bh * 0.5)), size(px(bar_w), px(bh))),
                color,
            )
            .corner_radii(px(1.0)),
        );
    }

    // Crisp 2px playhead needle
    let px_pos = ox + (play_ratio.clamp(0.0, 1.0) * w).clamp(0.0, (w - 2.0).max(0.0));
    window.paint_quad(
        fill(
            Bounds::new(point(px(px_pos), px(oy)), size(px(2.0), px(h))),
            needle,
        )
        .corner_radii(px(1.0)),
    );
}

impl SpotiflowApp {
    pub(super) fn render_waveform_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let pb = &self.playback;
        let bins = self.active_waveform_bins;
        let captured_bins = bins.iter().filter(|&&b| b > 0).count();
        let track_max = bins.iter().copied().max().unwrap_or(0);
        let is_cached_full = captured_bins >= WAVEFORM_BINS - 2;
        let coverage_pct = if is_cached_full {
            100
        } else {
            ((captured_bins as f32 / WAVEFORM_BINS as f32) * 100.0).round() as u32
        };

        let playback_ratio = if pb.duration_ms > 0 {
            (pb.position_ms as f32 / pb.duration_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let display_ratio = self.waveform_scrubbing.unwrap_or(playback_ratio);
        let display_pos_ms = self
            .waveform_scrubbing
            .map(|r| (pb.duration_ms as f32 * r).round() as u32)
            .unwrap_or(pb.position_ms);
        let remaining_ms = pb.duration_ms.saturating_sub(display_pos_ms);
        let hover_ratio = self.waveform_scrubbing.or(self.waveform_hover_ratio);
        let peak_raw = bin_at_ratio(&bins, hover_ratio.unwrap_or(display_ratio));
        let peak_label = format_relative_peak_db(peak_raw, track_max);

        let (title, subtitle, cover) = match &pb.current_track {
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
                (SharedString::from(t.name.clone()), SharedString::from(sub), cov)
            }
            None => (
                SharedString::from("Nothing playing"),
                SharedString::from("Play a track to inspect its waveform"),
                None,
            ),
        };

        let (badge_dot, badge_text) = if is_cached_full {
            (theme.accent_connected, "Cached · 100%".to_string())
        } else if self.waveform_recording {
            (theme.accent_secondary, format!("Recording · {coverage_pct}%"))
        } else {
            (theme.text_muted, format!("Recording off · {coverage_pct}%"))
        };

        let active_lyric = self.active_lyrics.as_ref().and_then(|ly| {
            let cur_uri = self.playback.current_track.as_ref()?.uri.as_str();
            if ly.track_uri != cur_uri {
                return None;
            }
            if let LyricsKind::Synced(ref lines) = ly.kind {
                let target_ms = (display_pos_ms as i32 + self.lyrics_offset_ms).max(0) as u32;
                lines
                    .iter()
                    .rev()
                    .find(|l| l.time_ms <= target_ms && !l.text.trim().is_empty())
                    .map(|l| l.text.clone())
            } else {
                None
            }
        });

        let duration_ms = pb.duration_ms;
        let bounds_cell = self.waveform_bounds.clone();
        let accent = theme.accent_primary;
        let track_bg = theme.surface_track_bg;
        let unmeasured = theme.border_strong;
        let datum = theme.border_subtle;
        let needle = theme.text_bright;

        let ruler_labels: Vec<String> = (0..6)
            .map(|i| {
                let t = (duration_ms as f32 * (i as f32 / 5.0)).round() as u32;
                format_ms(t)
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .justify_between()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .px(px(16.0))
            .py(px(12.0))
            .gap(px(20.0))
            // 1. Header row: track identity + status pill + Close Esc
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.0))
                            .min_w(px(0.0))
                            .child(if pb.current_track.is_some() {
                                cover_thumbnail(cover, 56.0, 6.0, theme.accent_primary)
                            } else {
                                div()
                                    .size(px(56.0))
                                    .flex_none()
                                    .rounded(px(6.0))
                                    .bg(theme.surface_elevated)
                                    .border_1()
                                    .border_color(theme.border_default)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(theme.text_muted)
                                    .child("∿")
                                    .into_any_element()
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .text_size(px(20.0))
                                            .line_height(px(26.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_bright)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(theme.text_secondary)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .child(subtitle),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("wave-recording-badge")
                                    .h(px(28.0))
                                    .px(px(12.0))
                                    .rounded(px(6.0))
                                    .bg(theme.surface_panel)
                                    .border_1()
                                    .border_color(theme.border_default)
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_waveform_recording(cx);
                                    }))
                                    .child(div().size(px(6.0)).rounded_full().bg(badge_dot))
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_primary)
                                            .child(badge_text),
                                    ),
                            )
                            .child(
                                div()
                                    .id("wave-close-btn")
                                    .h(px(28.0))
                                    .px(px(12.0))
                                    .rounded(px(6.0))
                                    .bg(theme.surface_panel)
                                    .border_1()
                                    .border_color(theme.border_default)
                                    .flex()
                                    .items_center()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_secondary)
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(theme.accent_primary))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.focus_handle.focus(window);
                                        this.toggle_waveform(cx);
                                    }))
                                    .child("Close  Esc"),
                            ),
                    ),
            )
            // 2. Centered middle studio stage: 220px waveform + hairline + ruler + live lyric grouped tightly
            .child(
                div()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .gap(px(12.0))
                    .child(
                        div()
                            .id("wave-hero-hit")
                            .relative()
                            .w_full()
                            .h(px(220.0))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                    this.focus_handle.focus(window);
                                    if let Some(ratio) =
                                        ratio_from_bounds(this.waveform_bounds.get(), ev.position.x)
                                    {
                                        this.waveform_scrubbing = Some(ratio);
                                        this.waveform_hover_ratio = Some(ratio);
                                        cx.notify();
                                    }
                                }),
                            )
                            .on_mouse_move(cx.listener(
                                |this, ev: &MouseMoveEvent, _window, cx| {
                                    let left_pressed =
                                        ev.pressed_button == Some(MouseButton::Left);
                                    if let Some(ratio) =
                                        ratio_from_bounds(this.waveform_bounds.get(), ev.position.x)
                                    {
                                        this.waveform_hover_ratio = Some(ratio);
                                        if this.waveform_scrubbing.is_some() {
                                            if left_pressed {
                                                this.waveform_scrubbing = Some(ratio);
                                            } else {
                                                this.waveform_scrubbing = None;
                                                let target_ms = (this.playback.duration_ms as f32
                                                    * ratio)
                                                    .round()
                                                    as u32;
                                                this.playback.position_ms = target_ms;
                                                this.bridge.send(UiCommand::SeekMs(target_ms));
                                            }
                                        }
                                        cx.notify();
                                    }
                                },
                            ))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, ev: &MouseUpEvent, _window, cx| {
                                    if let Some(prev_r) = this.waveform_scrubbing.take() {
                                        let ratio = ratio_from_bounds(
                                            this.waveform_bounds.get(),
                                            ev.position.x,
                                        )
                                        .unwrap_or(prev_r);
                                        let target_ms =
                                            (this.playback.duration_ms as f32 * ratio).round()
                                                as u32;
                                        this.playback.position_ms = target_ms;
                                        this.bridge.send(UiCommand::SeekMs(target_ms));
                                        cx.notify();
                                    }
                                }),
                            )
                            .on_mouse_up_out(
                                MouseButton::Left,
                                cx.listener(|this, ev: &MouseUpEvent, _window, cx| {
                                    if let Some(prev_r) = this.waveform_scrubbing.take() {
                                        let ratio = ratio_from_bounds(
                                            this.waveform_bounds.get(),
                                            ev.position.x,
                                        )
                                        .unwrap_or(prev_r);
                                        let target_ms =
                                            (this.playback.duration_ms as f32 * ratio).round()
                                                as u32;
                                        this.playback.position_ms = target_ms;
                                        this.bridge.send(UiCommand::SeekMs(target_ms));
                                        cx.notify();
                                    }
                                }),
                            )
                            .on_hover(cx.listener(|this, hovered, _window, cx| {
                                if !hovered
                                    && this.waveform_scrubbing.is_none()
                                    && this.waveform_hover_ratio.is_some()
                                {
                                    this.waveform_hover_ratio = None;
                                    cx.notify();
                                }
                            }))
                            .on_scroll_wheel(cx.listener(
                                |this, ev: &ScrollWheelEvent, _window, cx| {
                                    let delta_y: f32 =
                                        ev.delta.pixel_delta(px(20.0)).y.into();
                                    let step: i32 = if delta_y > 0.0 { 5_000 } else { -5_000 };
                                    let next = (this.playback.position_ms as i32 + step)
                                        .clamp(0, this.playback.duration_ms as i32)
                                        as u32;
                                    this.playback.position_ms = next;
                                    this.bridge.send(UiCommand::SeekMs(next));
                                    cx.notify();
                                },
                            ))
                            .child(
                                canvas(
                                    move |bounds, _, _| {
                                        bounds_cell.set(bounds);
                                        bounds
                                    },
                                    move |_, bounds, window, _| {
                                        paint_waveform_bars(
                                            bounds,
                                            &bins,
                                            display_ratio,
                                            hover_ratio,
                                            accent,
                                            track_bg,
                                            unmeasured,
                                            datum,
                                            needle,
                                            window,
                                        );
                                    },
                                )
                                .size_full(),
                            )
                            .when_some(hover_ratio.filter(|_| duration_ms > 0), |d, hr| {
                                let hover_ms = (duration_ms as f32 * hr).round() as u32;
                                d.child(
                                    div()
                                        .absolute()
                                        .top(px(-22.0))
                                        .left(relative(hr))
                                        .ml(px(-22.0))
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(theme.surface_elevated)
                                        .border_1()
                                        .border_color(theme.border_strong)
                                        .font_family(MONO_FONT)
                                        .text_size(px(10.0))
                                        .text_color(theme.text_bright)
                                        .whitespace_nowrap()
                                        .child(format_ms(hover_ms)),
                                )
                            }),
                    )
                    .child(div().w_full().h(px(1.0)).bg(theme.border_subtle))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .w_full()
                            .font_family(MONO_FONT)
                            .text_size(px(11.0))
                            .text_color(theme.text_subtle)
                            .children(ruler_labels.into_iter().map(|lbl| div().child(lbl))),
                    )
                    .child(
                        div()
                            .mt(px(16.0))
                            .h(px(28.0))
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_bright)
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(active_lyric.unwrap_or_default()),
                    ),
            )
            // 3. Bottom readout + keycap hints grouped together
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .gap(px(14.0))
                    .child(
                        div()
                            .w_full()
                            .h(px(72.0))
                            .px(px(24.0))
                            .rounded(px(12.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(metric_cell(
                                "Position",
                                format_ms(display_pos_ms),
                                theme.text_subtle,
                                theme.text_bright,
                            ))
                            .child(metric_cell(
                                "Remaining",
                                format!("-{}", format_ms(remaining_ms)),
                                theme.text_subtle,
                                theme.text_bright,
                            ))
                            .child(metric_cell(
                                "Captured",
                                format!("{captured_bins} / {WAVEFORM_BINS} bins"),
                                theme.text_subtle,
                                if is_cached_full {
                                    theme.accent_connected
                                } else {
                                    theme.accent_primary
                                },
                            ))
                            .child(metric_cell(
                                "Peak at cursor",
                                peak_label,
                                theme.text_subtle,
                                theme.text_bright,
                            )),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .font_family(MONO_FONT)
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child("[Space] Play / Pause   [h/l] Seek ±10s   [Drag / Scroll] Scrub   [L] Lyrics   [v] Visualizer   [W / Esc] Close"),
                    ),
            )
    }
}

fn metric_cell(
    label: &'static str,
    value: String,
    label_color: gpui::Rgba,
    value_color: gpui::Rgba,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .min_w(px(120.0))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(label_color)
                .child(label),
        )
        .child(
            div()
                .font_family(MONO_FONT)
                .text_size(px(15.0))
                .text_color(value_color)
                .child(value),
        )
}
