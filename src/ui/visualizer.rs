use crate::audio_viz::{VizMode, VizParticle, NUM_BANDS, NUM_PARTICLES, WAVEFORM_LEN};
use crate::models::{format_ms, NavSection, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::components::{cover_thumbnail, play_circle_icon, MONO_FONT};
use crate::ui::theme::ThemePalette;
use gpui::{
    canvas, div, fill, point, prelude::*, px, relative, size, svg, Bounds, Context, FontWeight,
    PathBuilder, Pixels, Rgba, SharedString, Window,
};
use std::f32::consts::PI;

#[derive(Clone)]
struct VizRenderSnapshot {
    mode: VizMode,
    bars: [f32; NUM_BANDS],
    peaks: [f32; NUM_BANDS],
    waveform: [f32; WAVEFORM_LEN],
    particles: [VizParticle; NUM_PARTICLES],
    bass: f32,
    mid: f32,
    treble: f32,
    beat_pulse: f32,
    phase: f32,
    theme: ThemePalette,
}

fn with_alpha(mut c: Rgba, alpha: f32) -> Rgba {
    c.a = alpha.clamp(0.0, 1.0);
    c
}

fn band_color(t: f32, theme: &ThemePalette) -> Rgba {
    if t > 0.72 {
        theme.accent_command
    } else if t > 0.46 {
        theme.accent_secondary
    } else if t > 0.22 {
        theme.accent_connected
    } else {
        theme.accent_primary
    }
}

fn slot_color(slot: u8, theme: &ThemePalette) -> Rgba {
    match slot % 4 {
        0 => theme.accent_primary,
        1 => theme.accent_connected,
        2 => theme.accent_secondary,
        _ => theme.accent_command,
    }
}

fn paint_visualizer_canvas(bounds: Bounds<Pixels>, snap: &VizRenderSnapshot, window: &mut Window) {
    let w: f32 = bounds.size.width.into();
    let h: f32 = bounds.size.height.into();
    if w < 40.0 || h < 40.0 {
        return;
    }
    let ox: f32 = bounds.origin.x.into();
    let oy: f32 = bounds.origin.y.into();
    let theme = &snap.theme;

    // Soft concentric ambient glow (multiple low-alpha feathered circles, no hard edges)
    let cx = ox + w * 0.5;
    let cy = oy + h * 0.50;
    let max_r = (w.min(h) * (0.48 + snap.bass * 0.06 + snap.beat_pulse * 0.04)).max(140.0);
    let base_alpha = 0.012 + snap.bass * 0.014 + snap.beat_pulse * 0.010;
    for step in (1..=5).rev() {
        let frac = step as f32 / 5.0;
        let r = max_r * frac;
        let color = if step % 2 == 0 {
            theme.accent_connected
        } else {
            theme.accent_primary
        };
        window.paint_quad(
            fill(
                Bounds::new(point(px(cx - r), px(cy - r)), size(px(r * 2.0), px(r * 2.0))),
                with_alpha(color, base_alpha),
            )
            .corner_radii(px(r)),
        );
    }

    match snap.mode {
        VizMode::Spectrum => paint_spectrum(ox, oy, w, h, snap, window),
        VizMode::Waveform => paint_waveform(ox, oy, w, h, snap, window),
        VizMode::Radial => paint_radial(ox, oy, w, h, snap, window),
        VizMode::Particles => paint_particles(ox, oy, w, h, snap, window),
        VizMode::Plasma => paint_plasma(ox, oy, w, h, snap, window),
    }
}

fn paint_spectrum(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    let theme = &snap.theme;
    let pad_x = (w * 0.06).clamp(24.0, 96.0);
    let usable_w = (w - pad_x * 2.0).max(120.0);
    let baseline_y = oy + h * 0.72;
    let max_bar_h = (h * 0.56).max(60.0);
    let max_refl_h = (h * 0.17).max(20.0);

    // Subtle horizontal baseline
    window.paint_quad(fill(
        Bounds::new(point(px(ox + pad_x), px(baseline_y)), size(px(usable_w), px(1.0))),
        with_alpha(theme.border_strong, 0.7),
    ));

    let step = usable_w / NUM_BANDS as f32;
    let bar_w = (step * 0.62).clamp(4.0, 22.0);
    let bar_offset = (step - bar_w) * 0.5;
    let radius = (bar_w * 0.35).min(5.0);

    for i in 0..NUM_BANDS {
        let t = i as f32 / (NUM_BANDS - 1) as f32;
        let color = band_color(t, theme);
        let val = snap.bars[i].clamp(0.0, 1.0);
        let peak = snap.peaks[i].clamp(0.0, 1.0);

        let bh = (val * max_bar_h).max(4.0);
        let bx = ox + pad_x + i as f32 * step + bar_offset;

        // Upper spectrum bar
        window.paint_quad(
            fill(
                Bounds::new(point(px(bx), px(baseline_y - 3.0 - bh)), size(px(bar_w), px(bh))),
                with_alpha(color, 0.92),
            )
            .corner_radii(px(radius)),
        );

        // Floating peak cap
        let peak_y = baseline_y - 3.0 - (peak * max_bar_h).max(4.0) - 9.0;
        window.paint_quad(
            fill(
                Bounds::new(point(px(bx), px(peak_y)), size(px(bar_w), px(3.5))),
                with_alpha(theme.text_bright, 0.78),
            )
            .corner_radii(px(2.0)),
        );

        // Mirrored soft reflection below baseline
        let refl_h = (val * max_refl_h).max(4.0);
        window.paint_quad(
            fill(
                Bounds::new(point(px(bx), px(baseline_y + 4.0)), size(px(bar_w), px(refl_h))),
                with_alpha(color, 0.22),
            )
            .corner_radii(px(radius)),
        );
    }

    // Subtle flowing waveform ribbon across the spectrum
    let mut pb = PathBuilder::stroke(px(2.2));
    let wf_mid_y = oy + h * 0.44;
    let wf_amp = h * 0.14;
    for i in 0..WAVEFORM_LEN {
        let x = ox + pad_x + (i as f32 / (WAVEFORM_LEN - 1) as f32) * usable_w;
        let y = wf_mid_y + snap.waveform[i] * wf_amp;
        if i == 0 {
            pb.move_to(point(px(x), px(y)));
        } else {
            pb.line_to(point(px(x), px(y)));
        }
    }
    if let Ok(path) = pb.build() {
        window.paint_path(path, with_alpha(theme.accent_secondary, 0.58));
    }
}

fn paint_waveform(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    let theme = &snap.theme;
    let pad_x = (w * 0.05).clamp(24.0, 80.0);
    let usable_w = (w - pad_x * 2.0).max(120.0);
    let mid_y = oy + h * 0.50;
    let amp = h * (0.30 + snap.beat_pulse * 0.06);

    // Center axis
    window.paint_quad(fill(
        Bounds::new(point(px(ox + pad_x), px(mid_y)), size(px(usable_w), px(1.0))),
        with_alpha(theme.border_strong, 0.45),
    ));

    // Background vertical harmonic echo bars
    let step = usable_w / WAVEFORM_LEN as f32;
    let bw = (step * 0.35).clamp(2.0, 8.0);
    for i in 0..WAVEFORM_LEN {
        let v = snap.waveform[i].abs();
        let bh = (v * amp * 1.15).max(2.0);
        let x = ox + pad_x + i as f32 * step;
        let color = band_color(i as f32 / (WAVEFORM_LEN - 1) as f32, theme);
        window.paint_quad(
            fill(
                Bounds::new(point(px(x), px(mid_y - bh * 0.5)), size(px(bw), px(bh))),
                with_alpha(color, 0.22),
            )
            .corner_radii(px(2.0)),
        );
    }

    // Secondary harmonic ribbon
    let mut pb2 = PathBuilder::stroke(px(2.0));
    for i in 0..WAVEFORM_LEN {
        let frac = i as f32 / (WAVEFORM_LEN - 1) as f32;
        let x = ox + pad_x + frac * usable_w;
        let harmonic = (frac * 10.0 + snap.phase * 1.8).sin() * 14.0 * (0.25 + snap.mid);
        let y = mid_y - snap.waveform[i] * amp * 0.72 + harmonic;
        if i == 0 {
            pb2.move_to(point(px(x), px(y)));
        } else {
            pb2.line_to(point(px(x), px(y)));
        }
    }
    if let Ok(path) = pb2.build() {
        window.paint_path(path, with_alpha(theme.accent_connected, 0.55));
    }

    // Primary thick glowing waveform ribbon
    let mut pb1 = PathBuilder::stroke(px(3.5));
    for i in 0..WAVEFORM_LEN {
        let frac = i as f32 / (WAVEFORM_LEN - 1) as f32;
        let x = ox + pad_x + frac * usable_w;
        let y = mid_y + snap.waveform[i] * amp;
        if i == 0 {
            pb1.move_to(point(px(x), px(y)));
        } else {
            pb1.line_to(point(px(x), px(y)));
        }
    }
    if let Ok(path) = pb1.build() {
        window.paint_path(path, with_alpha(theme.accent_primary, 0.95));
    }
}

fn paint_radial(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    let theme = &snap.theme;
    let cx = ox + w * 0.5;
    let cy = oy + h * 0.5;
    let min_dim = w.min(h);
    let base_r = min_dim * (0.19 + snap.beat_pulse * 0.032 + snap.bass * 0.025);
    let max_ray = min_dim * 0.27;

    // Soft center pulse disc
    let disc_r = base_r * 0.88;
    window.paint_quad(
        fill(
            Bounds::new(
                point(px(cx - disc_r), px(cy - disc_r)),
                size(px(disc_r * 2.0), px(disc_r * 2.0)),
            ),
            with_alpha(theme.accent_primary, 0.12 + snap.beat_pulse * 0.14),
        )
        .corner_radii(px(disc_r)),
    );

    // Inner ring outline
    let mut ring = PathBuilder::stroke(px(2.0));
    let ring_pts = 64;
    for i in 0..=ring_pts {
        let a = (i as f32 / ring_pts as f32) * 2.0 * PI;
        let p = point(px(cx + a.cos() * base_r), px(cy + a.sin() * base_r));
        if i == 0 {
            ring.move_to(p);
        } else {
            ring.line_to(p);
        }
    }
    if let Ok(path) = ring.build() {
        window.paint_path(path, with_alpha(theme.border_strong, 0.8));
    }

    // 48 radial frequency rays (mirrored smoothly around 360°)
    let rot = snap.phase * 0.18;
    for i in 0..NUM_BANDS {
        let t = i as f32 / (NUM_BANDS - 1) as f32;
        let angle = rot + (i as f32 / NUM_BANDS as f32) * 2.0 * PI - PI * 0.5;
        let val = snap.bars[i].clamp(0.0, 1.0);
        let peak = snap.peaks[i].clamp(0.0, 1.0);
        let r0 = base_r + 4.0;
        let r1 = r0 + (val * max_ray).max(6.0);
        let color = band_color(t, theme);

        let mut ray = PathBuilder::stroke(px(4.5));
        ray.move_to(point(px(cx + angle.cos() * r0), px(cy + angle.sin() * r0)));
        ray.line_to(point(px(cx + angle.cos() * r1), px(cy + angle.sin() * r1)));
        if let Ok(path) = ray.build() {
            window.paint_path(path, with_alpha(color, 0.92));
        }

        // Outer peak dot
        let pr = r0 + (peak * max_ray).max(6.0) + 7.0;
        let px_c = cx + angle.cos() * pr;
        let py_c = cy + angle.sin() * pr;
        window.paint_quad(
            fill(
                Bounds::new(point(px(px_c - 2.5), px(py_c - 2.5)), size(px(5.0), px(5.0))),
                with_alpha(theme.text_bright, 0.8),
            )
            .corner_radii(px(2.5)),
        );
    }
}

fn paint_particles(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    let theme = &snap.theme;

    // Connecting harmonic threads between nearby energetic particles
    for i in 0..NUM_PARTICLES {
        let a = snap.particles[i];
        let ax = ox + a.x * w;
        let ay = oy + a.y * h;
        for j in (i + 1)..(i + 6).min(NUM_PARTICLES) {
            let b = snap.particles[j];
            let bx = ox + b.x * w;
            let by = oy + b.y * h;
            let dist = ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt();
            if dist < 150.0 {
                let alpha = (1.0 - dist / 150.0) * (0.14 + snap.mid * 0.25);
                let mut line = PathBuilder::stroke(px(1.2));
                line.move_to(point(px(ax), px(ay)));
                line.line_to(point(px(bx), px(by)));
                if let Ok(path) = line.build() {
                    window.paint_path(path, with_alpha(slot_color(a.color_ix, theme), alpha));
                }
            }
        }
    }

    // Glowing particle orbs
    for p in &snap.particles {
        let px_c = ox + p.x * w;
        let py_c = oy + p.y * h;
        let r = p.size * (0.75 + p.energy * 1.45 + snap.beat_pulse * 0.35);
        let color = slot_color(p.color_ix, theme);

        // Soft outer halo
        let halo_r = r * 2.2;
        window.paint_quad(
            fill(
                Bounds::new(
                    point(px(px_c - halo_r), px(py_c - halo_r)),
                    size(px(halo_r * 2.0), px(halo_r * 2.0)),
                ),
                with_alpha(color, 0.14 + p.energy * 0.12),
            )
            .corner_radii(px(halo_r)),
        );

        // Core orb
        window.paint_quad(
            fill(
                Bounds::new(
                    point(px(px_c - r), px(py_c - r)),
                    size(px(r * 2.0), px(r * 2.0)),
                ),
                with_alpha(color, 0.85),
            )
            .corner_radii(px(r)),
        );
    }
}

fn paint_plasma(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    let theme = &snap.theme;
    let cols = 28_usize;
    let rows = 14_usize;
    let pad_x = (w * 0.05).clamp(20.0, 64.0);
    let pad_y = (h * 0.06).clamp(16.0, 48.0);
    let cell_w = ((w - pad_x * 2.0) / cols as f32).max(8.0);
    let cell_h = ((h - pad_y * 2.0) / rows as f32).max(8.0);
    let t = snap.phase;

    for r in 0..rows {
        let ny = r as f32 / (rows - 1) as f32;
        for c in 0..cols {
            let nx = c as f32 / (cols - 1) as f32;
            let band = snap.bars[(c * NUM_BANDS) / cols];
            let dx = nx - 0.5;
            let dy = ny - 0.5;
            let dist = (dx * dx + dy * dy).sqrt();

            let v1 = (nx * 6.2 + t * 1.1).sin();
            let v2 = (ny * 5.0 - t * 0.85).cos();
            let v3 = ((dist * 10.5) - t * (1.8 + snap.bass * 1.4 + snap.treble * 0.8)).sin();
            let field = ((v1 + v2 + v3) / 3.0 + 1.0) * 0.5;
            let intensity = (field * 0.65 + band * 0.45 + snap.beat_pulse * 0.18).clamp(0.0, 1.0);

            let color = band_color((field * 0.75 + nx * 0.25).clamp(0.0, 1.0), theme);
            let inset = (1.0 - intensity) * 4.5 + 1.5;
            let bw = (cell_w - inset * 2.0).max(3.0);
            let bh = (cell_h - inset * 2.0).max(3.0);
            let bx = ox + pad_x + c as f32 * cell_w + (cell_w - bw) * 0.5;
            let by = oy + pad_y + r as f32 * cell_h + (cell_h - bh) * 0.5;

            window.paint_quad(
                fill(
                    Bounds::new(point(px(bx), px(by)), size(px(bw), px(bh))),
                    with_alpha(color, 0.14 + intensity * 0.72),
                )
                .corner_radii(px((bw.min(bh) * 0.32).min(8.0))),
            );
        }
    }
}

impl SpotiflowApp {
    /// Fullscreen Now Playing + Real-Time Audio Visualizer Overlay (`Spotiflow — 11 Visualizer Overlay`, `50:1010`).
    pub fn render_visualizer_overlay(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let pb = &self.playback;
        let viz = &self.viz;

        let snapshot = VizRenderSnapshot {
            mode: viz.mode,
            bars: viz.bars,
            peaks: viz.peaks,
            waveform: viz.waveform,
            particles: viz.particles,
            bass: viz.bass,
            mid: viz.mid,
            treble: viz.treble,
            beat_pulse: viz.beat_pulse,
            phase: viz.phase,
            theme,
        };

        let bpm_label = if viz.estimated_bpm > 0 {
            format!("PCM LIVE · 320k · {} BPM", viz.estimated_bpm)
        } else if pb.is_playing {
            "PCM LIVE · 320k".to_string()
        } else {
            "PCM READY · PAUSED".to_string()
        };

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
                SharedString::from("Press Space to start playback"),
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

        let seek_steps = (0_usize..40).map(|step| {
            let frac = (step as f32 + 0.5) / 40.0;
            div()
                .id(("viz-scrubber-seg", step))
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

        let vol_steps = (0_usize..20).map(|step| {
            let level = (step + 1) as f32 / 20.0;
            div()
                .id(("viz-vol-seg", step))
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

        let mode_pills = VizMode::ALL.iter().enumerate().map(|(ix, &mode)| {
            let active = viz.mode == mode;
            div()
                .id(("viz-mode-pill", ix))
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(7.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .when(active, |d| {
                    d.bg(with_alpha(theme.accent_primary, 0.16))
                        .border_1()
                        .border_color(with_alpha(theme.accent_primary, 0.6))
                })
                .when(!active, |d| d.hover(|s| s.bg(theme.surface_elevated)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus_handle.focus(window);
                    this.viz.mode = mode;
                    this.last_command_hint = format!("viz {}", mode.label().to_lowercase());
                    cx.notify();
                }))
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
                        .child(format!("{}", ix + 1)),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active {
                            theme.text_bright
                        } else {
                            theme.text_secondary
                        })
                        .child(mode.label()),
                )
        });

        let freq_labels = [
            "32 Hz", "64 Hz", "125 Hz", "250 Hz", "500 Hz", "1 kHz", "2 kHz", "4 kHz", "8 kHz",
            "16 kHz",
        ];

        div()
            .id("visualizer-fullscreen-overlay")
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .bg(theme.surface_canvas)
            // === FLOATING TOP HUD BAR (64px) ===
            .child(
                div()
                    .h(px(64.0))
                    .w_full()
                    .px(px(28.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    // Left: Brand + Live PCM Telemetry
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(14.0))
                                    .text_color(theme.text_primary)
                                    .child("♬ spotiflow"),
                            )
                            .child(
                                div()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded_full()
                                    .bg(theme.surface_panel)
                                    .border_1()
                                    .border_color(theme.border_default)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .size(px(6.0))
                                            .rounded_full()
                                            .bg(if pb.is_playing {
                                                with_alpha(
                                                    theme.accent_primary,
                                                    0.6 + viz.beat_pulse * 0.4,
                                                )
                                            } else {
                                                theme.text_muted
                                            }),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_secondary)
                                            .child(bpm_label),
                                    ),
                            ),
                    )
                    // Center: Mode Selector Pills
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(5.0))
                            .rounded(px(10.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_default)
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .children(mode_pills),
                    )
                    // Right: Close Overlay Button
                    .child(
                        div()
                            .id("viz-close-btn")
                            .px(px(12.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_default)
                            .hover(|s| s.bg(theme.surface_elevated))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.focus_handle.focus(window);
                                this.close_visualizer(cx);
                            }))
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(11.0))
                                    .text_color(theme.text_muted)
                                    .child("Esc"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_primary)
                                    .child("Close ×"),
                            ),
                    ),
            )
            // === CENTER HERO GPU VISUALIZER STAGE ===
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(180.0))
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(
                        div().flex_1().w_full().child(
                            canvas(
                                move |_bounds, _window, _cx| snapshot.clone(),
                                move |bounds, snap, window, _cx| {
                                    paint_visualizer_canvas(bounds, &snap, window);
                                },
                            )
                            .size_full(),
                        ),
                    )
                    .when(viz.mode == VizMode::Spectrum, |d| {
                        d.child(
                            div()
                                .w_full()
                                .px(px(76.0))
                                .pb(px(10.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .children(freq_labels.iter().map(|hz| {
                                    div()
                                        .font_family(MONO_FONT)
                                        .text_size(px(10.0))
                                        .text_color(theme.text_subtle)
                                        .child(*hz)
                                })),
                        )
                    }),
            )
            // === FLOATING NOW PLAYING + TRANSPORT DOCK ===
            .child(
                div()
                    .w_full()
                    .px(px(28.0))
                    .pb(px(18.0))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(920.0))
                            .h(px(84.0))
                            .px(px(20.0))
                            .rounded(px(14.0))
                            .bg(theme.surface_panel)
                            .border_1()
                            .border_color(theme.border_default)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(24.0))
                            // Dock Left: Cover + Meta + Like
                            .child(
                                div()
                                    .w(px(248.0))
                                    .min_w(px(160.0))
                                    .flex_shrink()
                                    .flex()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(if pb.current_track.is_some() {
                                        cover_thumbnail(mini_cover, 50.0, 8.0, theme.accent_command)
                                    } else {
                                        div()
                                            .size(px(50.0))
                                            .flex_none()
                                            .rounded(px(8.0))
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
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_bright)
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(theme.text_secondary)
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .child(subtitle),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("viz-like-btn")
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
                            // Dock Center: Transport + Scrubber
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
                                            .gap(px(18.0))
                                            .child(
                                                div()
                                                    .id("viz-prev-btn")
                                                    .p(px(4.0))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, window, _| {
                                                        this.focus_handle.focus(window);
                                                        this.bridge.send(UiCommand::PrevTrack);
                                                    }))
                                                    .child(
                                                        svg()
                                                            .path("icons/prev.svg")
                                                            .size(px(16.0))
                                                            .text_color(theme.text_secondary),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id("viz-play-btn")
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, window, _| {
                                                        this.focus_handle.focus(window);
                                                        this.bridge.send(UiCommand::TogglePlayPause);
                                                    }))
                                                    .child(play_circle_icon(
                                                        pb.is_playing,
                                                        &theme,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id("viz-next-btn")
                                                    .p(px(4.0))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, window, _| {
                                                        this.focus_handle.focus(window);
                                                        this.bridge.send(UiCommand::NextTrack);
                                                    }))
                                                    .child(
                                                        svg()
                                                            .path("icons/next.svg")
                                                            .size(px(16.0))
                                                            .text_color(theme.text_secondary),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .font_family(MONO_FONT)
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child(format_ms(pb.position_ms)),
                                            )
                                            .child(
                                                div()
                                                    .id("viz-scrubber-hit")
                                                    .relative()
                                                    .flex_1()
                                                    .h(px(14.0))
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
                                                    .text_size(px(11.0))
                                                    .text_color(theme.text_muted)
                                                    .child(format_ms(pb.duration_ms)),
                                            ),
                                    ),
                            )
                            // Dock Right: Active VisualizerBtn + Queue + Volume
                            .child(
                                div()
                                    .w(px(210.0))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .id("viz-dock-toggle-btn")
                                            .size(px(28.0))
                                            .rounded(px(6.0))
                                            .bg(theme.surface_selected)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.focus_handle.focus(window);
                                                this.close_visualizer(cx);
                                            }))
                                            .child(
                                                svg()
                                                    .path("icons/visualizer.svg")
                                                    .size(px(16.0))
                                                    .text_color(theme.accent_primary),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("viz-dock-queue-btn")
                                            .p(px(4.0))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.focus_handle.focus(window);
                                                this.close_visualizer(cx);
                                                this.select_section(NavSection::Queue, cx);
                                            }))
                                            .child(
                                                svg()
                                                    .path("icons/queue.svg")
                                                    .size(px(16.0))
                                                    .text_color(theme.text_secondary),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("viz-vol-hit")
                                            .relative()
                                            .w(px(68.0))
                                            .h(px(14.0))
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
                                            .w(px(30.0))
                                            .flex()
                                            .justify_end()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.text_secondary)
                                            .child(format!("{vol_pct}%")),
                                    ),
                            ),
                    ),
            )
            // === BOTTOM TUI STATUS BAR (28px) ===
            .child(
                div()
                    .h(px(28.0))
                    .w_full()
                    .px(px(16.0))
                    .bg(theme.surface_chrome)
                    .border_t_1()
                    .border_color(theme.border_subtle)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(theme.accent_primary)
                                    .font_family(MONO_FONT)
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(10.0))
                                    .text_color(theme.text_on_accent)
                                    .child("VISUALIZER"),
                            )
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(11.0))
                                    .text_color(theme.chrome_secondary)
                                    .child(format!(
                                        ":viz · {} ({}/5)",
                                        viz.mode.label(),
                                        viz.mode.index() + 1
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(11.0))
                            .text_color(theme.chrome_subtle)
                            .child("1-5 Mode · ←/→ Cycle · Space Play/Pause · m Mute · v / Esc Close"),
                    ),
            )
    }
}
