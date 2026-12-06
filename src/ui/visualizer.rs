use crate::audio_viz::{VizMode, VizParticle, NUM_BANDS, NUM_PARTICLES, TRAIL_LEN, WAVEFORM_LEN};
use crate::models::{format_ms, NavSection, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::components::{cover_thumbnail, play_circle_icon, MONO_FONT};
use crate::ui::theme::ThemePalette;
use crate::viz_sims::{
    FluidSim, ReactionSim, SpectrogramBuf, FLUID_H, FLUID_W, REACT_H, REACT_W, SPEC_COLS, SPEC_ROWS,
};
use gpui::{
    canvas, div, fill, point, prelude::*, px, relative, size, svg, Bounds, Context, FontWeight,
    PathBuilder, Pixels, Rgba, SharedString, Window, WindowControlArea,
};
use std::f32::consts::PI;

#[derive(Clone)]
struct VizRenderSnapshot {
    mode: VizMode,
    bars: [f32; NUM_BANDS],
    peaks: [f32; NUM_BANDS],
    raw_db_bars: [f32; NUM_BANDS],
    waveform: [f32; WAVEFORM_LEN],
    particles: [VizParticle; NUM_PARTICLES],
    fluid: Option<FluidSim>,
    reaction: Option<ReactionSim>,
    spectrogram: Option<SpectrogramBuf>,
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
        VizMode::BlackHole => paint_black_hole(ox, oy, w, h, snap, window),
        VizMode::Fractal => paint_fractal(ox, oy, w, h, snap, window),
        VizMode::Fluid => paint_fluid(ox, oy, w, h, snap, window),
        VizMode::Reaction => paint_reaction(ox, oy, w, h, snap, window),
        VizMode::Spectrogram => paint_spectrogram(ox, oy, w, h, snap, window),
        VizMode::Analyzer => paint_analyzer(ox, oy, w, h, snap, window),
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

    // Onset burst sparks radiating around the radial ring (inspired by prototype/visuals/radial.js)
    for p in snap.particles.iter().take(28) {
        let px_c = ox + p.x * w;
        let py_c = oy + p.y * h;
        let pr = (1.6 + p.energy * 3.0 + snap.beat_pulse * 1.8).clamp(1.5, 6.0);
        let col = slot_color(p.color_ix, theme);
        window.paint_quad(
            fill(
                Bounds::new(point(px(px_c - pr), px(py_c - pr)), size(px(pr * 2.0), px(pr * 2.0))),
                with_alpha(col, (0.28 + p.energy * 0.55).clamp(0.1, 0.88)),
            )
            .corner_radii(px(pr)),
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

    // 1. Glowing Curl-Noise Flow Field trails (inspired by prototype/visuals/particles.js)
    for p in &snap.particles {
        let color = slot_color(p.color_ix, theme);
        let mut trail_pb = PathBuilder::stroke(px((1.4 + p.energy * 2.4).clamp(1.2, 4.2)));
        let head_x = ox + p.x * w;
        let head_y = oy + p.y * h;
        trail_pb.move_to(point(px(head_x), px(head_y)));
        let mut drew_seg = false;
        let mut prev_x = head_x;
        let mut prev_y = head_y;
        for &(tx, ty) in p.trail.iter().take(TRAIL_LEN) {
            let sx = ox + tx * w;
            let sy = oy + ty * h;
            let jump = ((sx - prev_x).powi(2) + (sy - prev_y).powi(2)).sqrt();
            if jump > w * 0.18 {
                break; // skip wrapped respawn jump
            }
            trail_pb.line_to(point(px(sx), px(sy)));
            prev_x = sx;
            prev_y = sy;
            drew_seg = true;
        }
        if drew_seg {
            if let Ok(path) = trail_pb.build() {
                window.paint_path(
                    path,
                    with_alpha(color, (0.24 + p.energy * 0.52).clamp(0.12, 0.78)),
                );
            }
        }
    }

    // 2. Subtle harmonic threads between nearby energetic particles
    for i in 0..NUM_PARTICLES {
        let a = snap.particles[i];
        let ax = ox + a.x * w;
        let ay = oy + a.y * h;
        for j in (i + 1)..(i + 5).min(NUM_PARTICLES) {
            let b = snap.particles[j];
            let bx = ox + b.x * w;
            let by = oy + b.y * h;
            let dist = ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt();
            if dist < 130.0 {
                let alpha = (1.0 - dist / 130.0) * (0.12 + snap.mid * 0.22);
                let mut line = PathBuilder::stroke(px(1.0));
                line.move_to(point(px(ax), px(ay)));
                line.line_to(point(px(bx), px(by)));
                if let Ok(path) = line.build() {
                    window.paint_path(path, with_alpha(slot_color(a.color_ix, theme), alpha));
                }
            }
        }
    }

    // 3. Glowing particle heads
    for p in &snap.particles {
        let px_c = ox + p.x * w;
        let py_c = oy + p.y * h;
        let r = p.size * (0.65 + p.energy * 1.25 + snap.beat_pulse * 0.30);
        let color = slot_color(p.color_ix, theme);

        let halo_r = r * 2.2;
        window.paint_quad(
            fill(
                Bounds::new(
                    point(px(px_c - halo_r), px(py_c - halo_r)),
                    size(px(halo_r * 2.0), px(halo_r * 2.0)),
                ),
                with_alpha(color, 0.14 + p.energy * 0.14),
            )
            .corner_radii(px(halo_r)),
        );
        window.paint_quad(
            fill(
                Bounds::new(
                    point(px(px_c - r), px(py_c - r)),
                    size(px(r * 2.0), px(r * 2.0)),
                ),
                with_alpha(color, 0.90),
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

/// Gargantua-style relativistic Black Hole visualizer:
/// pitch-black event horizon, blazing photon ring, seamless continuous gravitational lensing
/// arcs, and a continuous 3D swirling accretion disk (identical back/front parameters so
/// every orbit connects seamlessly with zero gaps) reacting to real-time PCM FFT bands.
fn paint_black_hole(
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
    let event_r = min_dim * (0.148 + snap.bass * 0.022 + snap.beat_pulse * 0.015);

    let hot_core = theme.text_bright;
    let gold = theme.accent_secondary;
    let plasma_orange = theme.accent_command;
    let deep_rim = theme.accent_liked;
    let void_black = Rgba {
        r: 0.018,
        g: 0.018,
        b: 0.024,
        a: 1.0,
    };

    // 1. Subtle distant starfield
    for i in 0..72_usize {
        let seed_a = i as f32 * 2.39996;
        let base_dist = 0.24 + ((i * 29) % 100) as f32 * 0.007;
        let a = seed_a + snap.phase * 0.014 * if i % 2 == 0 { 1.0 } else { -0.6 };
        let sx = cx + a.cos() * w * 0.55 * base_dist;
        let sy = cy + a.sin() * h * 0.55 * base_dist;
        let dist = ((sx - cx).powi(2) + (sy - cy).powi(2)).sqrt();
        if dist < event_r * 1.18 {
            continue;
        }
        let twinkle = 0.24 + 0.36 * ((snap.phase * 2.2 + i as f32).sin() * 0.5 + 0.5);
        let sr = 1.0 + (i % 3) as f32 * 0.55;
        window.paint_quad(
            fill(
                Bounds::new(point(px(sx - sr), px(sy - sr)), size(px(sr * 2.0), px(sr * 2.0))),
                with_alpha(hot_core, twinkle),
            )
            .corner_radii(px(sr)),
        );
    }

    // Shared accretion disk geometry so back half (PI..2*PI) and front half (0..PI)
    // meet at the EXACT same coordinates with zero seam!
    let disk_tilt_y = 0.25_f32;
    let disk_rot = -0.14_f32;
    let (sin_t, cos_t) = disk_rot.sin_cos();
    let project_disk = |x: f32, y: f32| -> (f32, f32) {
        (cx + x * cos_t - y * sin_t, cy + x * sin_t + y * cos_t)
    };

    struct DiskRing {
        rx: f32,
        ry: f32,
        wobble_amp: f32,
        speed: f32,
        color: Rgba,
        alpha: f32,
        stroke_w: f32,
    }

    let ring_count = 14_usize;
    let mut rings = Vec::with_capacity(ring_count);
    for ix in 0..ring_count {
        let frac = ix as f32 / (ring_count - 1) as f32;
        let band_val = snap.bars[(ix * 3 + 1).min(NUM_BANDS - 1)];
        let rx = event_r * (1.22 + frac * 2.15 + band_val * 0.18);
        let ry = rx * disk_tilt_y;
        let color = if frac < 0.20 {
            hot_core
        } else if frac < 0.50 {
            gold
        } else if frac < 0.80 {
            plasma_orange
        } else {
            deep_rim
        };
        let alpha = ((1.0 - frac * 0.68) * (0.42 + band_val * 0.44 + snap.beat_pulse * 0.16))
            .clamp(0.09, 0.94);
        let stroke_w = (7.2 - frac * 3.8 + band_val * 3.2).max(1.8);
        rings.push(DiskRing {
            rx,
            ry,
            wobble_amp: 1.8 + band_val * 5.0,
            speed: 2.6 - frac * 1.2,
            color,
            alpha,
            stroke_w,
        });
    }

    // Helper: draw half of a ring (start_a..end_a) using exact 4*a periodic wobble
    // (sin(4*0 + p) == sin(4*PI + p) == sin(4*2*PI + p) -> guaranteed seamless join!)
    let draw_disk_half = |ring: &DiskRing, start_a: f32, end_a: f32, alpha_mul: f32, window: &mut Window| {
        let segs = 48_usize;
        // Soft outer plasma glow pass
        let mut glow = PathBuilder::stroke(px(ring.stroke_w * 2.1));
        let mut core = PathBuilder::stroke(px(ring.stroke_w));
        for s in 0..=segs {
            let a = start_a + (s as f32 / segs as f32) * (end_a - start_a);
            let wobble = (a * 4.0 + snap.phase * ring.speed).sin() * ring.wobble_amp;
            let lx = a.cos() * (ring.rx + wobble);
            let ly = a.sin() * (ring.ry + wobble * 0.30);
            let (px_c, py_c) = project_disk(lx, ly);
            let pt = point(px(px_c), px(py_c));
            if s == 0 {
                glow.move_to(pt);
                core.move_to(pt);
            } else {
                glow.line_to(pt);
                core.line_to(pt);
            }
        }
        if let Ok(path) = glow.build() {
            window.paint_path(path, with_alpha(ring.color, (ring.alpha * alpha_mul * 0.24).clamp(0.02, 0.45)));
        }
        if let Ok(path) = core.build() {
            window.paint_path(path, with_alpha(ring.color, (ring.alpha * alpha_mul).clamp(0.05, 0.95)));
        }
    };

    // 2. Back half of the accretion disk (PI .. 2*PI, behind the event horizon)
    for ring in rings.iter().rev() {
        draw_disk_half(ring, PI, 2.0 * PI, 0.78, window);
    }

    // 3. Seamless full-loop Gravitational Lensing Halo (closed 0..2*PI Einstein rings
    // curving smoothly over top and bottom of the black hole with zero open ends!)
    let lens_layers = 7_usize;
    for l in (0..lens_layers).rev() {
        let frac = l as f32 / (lens_layers - 1) as f32;
        let band_val = snap.bars[((l + 1) * 4).min(NUM_BANDS - 1)];
        let r_base = event_r * (1.07 + frac * 0.56 + band_val * 0.14 + snap.beat_pulse * 0.045);
        let color = if frac < 0.28 {
            hot_core
        } else if frac < 0.62 {
            gold
        } else {
            plasma_orange
        };
        let alpha = ((1.0 - frac * 0.72) * (0.44 + band_val * 0.38 + snap.beat_pulse * 0.18))
            .clamp(0.07, 0.90);
        let sw = (6.2 - frac * 3.4 + snap.beat_pulse * 2.2).max(1.6);

        let mut glow = PathBuilder::stroke(px(sw * 2.2));
        let mut core = PathBuilder::stroke(px(sw));
        let segs = 96_usize;
        for s in 0..=segs {
            let a = (s as f32 / segs as f32) * 2.0 * PI;
            // Smooth Gargantua silhouette: slightly wider at the equator where disk meets halo
            let eq_flare = a.cos().abs().powf(2.4) * (0.24 + frac * 0.22);
            let ripple = (a * 6.0 + snap.phase * 1.6).sin() * (1.2 + band_val * 3.8);
            let lx = a.cos() * (r_base * (1.0 + eq_flare) + ripple);
            let ly = a.sin() * (r_base * (0.95 + frac * 0.06) + ripple * 0.5);
            let (px_c, py_c) = project_disk(lx, ly);
            let pt = point(px(px_c), px(py_c));
            if s == 0 {
                glow.move_to(pt);
                core.move_to(pt);
            } else {
                glow.line_to(pt);
                core.line_to(pt);
            }
        }
        if let Ok(path) = glow.build() {
            window.paint_path(path, with_alpha(color, (alpha * 0.22).clamp(0.02, 0.38)));
        }
        if let Ok(path) = core.build() {
            window.paint_path(path, with_alpha(color, alpha));
        }
    }

    // 4. Pitch-black Event Horizon (Singularity shadow)
    window.paint_quad(
        fill(
            Bounds::new(
                point(px(cx - event_r), px(cy - event_r)),
                size(px(event_r * 2.0), px(event_r * 2.0)),
            ),
            void_black,
        )
        .corner_radii(px(event_r)),
    );

    // 5. Blazing closed Photon Ring hugging the Event Horizon boundary
    for (dr, sw, col, al) in [
        (4.5_f32, 9.0_f32, plasma_orange, 0.30 + snap.beat_pulse * 0.22),
        (1.8_f32, 3.8_f32, gold, 0.70 + snap.beat_pulse * 0.24),
        (0.5_f32, 2.0_f32, hot_core, 0.92 + snap.beat_pulse * 0.08),
    ] {
        let mut pr = PathBuilder::stroke(px(sw));
        let segs = 84_usize;
        for s in 0..=segs {
            let a = (s as f32 / segs as f32) * 2.0 * PI;
            let b = snap.bars[(s * NUM_BANDS / segs) % NUM_BANDS];
            let r = event_r + dr + b * (2.6 + snap.bass * 3.5);
            let pt = point(px(cx + a.cos() * r), px(cy + a.sin() * r));
            if s == 0 {
                pr.move_to(pt);
            } else {
                pr.line_to(pt);
            }
        }
        if let Ok(path) = pr.build() {
            window.paint_path(path, with_alpha(col, al.clamp(0.0, 1.0)));
        }
    }

    // 6. Front half of the EXACT SAME accretion disk rings (0 .. PI, sweeping in front!)
    for ring in &rings {
        draw_disk_half(ring, 0.0, PI, 1.0, window);
    }

    // 7. Orbiting relativistic plasma sparks spiraling around the accretion disk
    for i in 0..100_usize {
        let frac = (i % 20) as f32 / 19.0;
        let speed = 1.7 - frac * 1.05;
        let a = (i as f32 * 0.67) + snap.phase * speed * (1.0 + snap.mid * 0.5);
        let band_val = snap.bars[i % NUM_BANDS];
        let rx = event_r * (1.22 + frac * 2.15 + band_val * 0.22);
        let ry = rx * disk_tilt_y;
        let lx = a.cos() * rx;
        let ly = a.sin() * ry;
        let is_front = a.sin() >= 0.0;
        let dist_2d = (lx * lx + ly * ly).sqrt();
        if !is_front && dist_2d < event_r * 1.03 {
            continue;
        }
        let (px_c, py_c) = project_disk(lx, ly);
        let doppler = (0.76 - 0.34 * a.cos()).clamp(0.38, 1.0);
        let pr = (1.6 + (1.0 - frac) * 2.1 + band_val * 2.2) * if is_front { 1.15 } else { 0.8 };
        let col = if frac < 0.28 {
            hot_core
        } else if frac < 0.64 {
            gold
        } else {
            plasma_orange
        };
        let al = (doppler * (0.48 + band_val * 0.52) * if is_front { 1.0 } else { 0.55 })
            .clamp(0.12, 0.96);
        window.paint_quad(
            fill(
                Bounds::new(point(px(px_c - pr), px(py_c - pr)), size(px(pr * 2.0), px(pr * 2.0))),
                with_alpha(col, al),
            )
            .corner_radii(px(pr)),
        );
    }
}

/// Rich, glowing infinite Fractal Progression visualizer:
/// 20 dense logarithmically-zooming recursive sacred-geometry generations with double-pass
/// neon glow, luminous translucent facets, inter-generation web spokes, and 2-level budding
/// sub-fractals continuously expanding from the pulsing center singularity.
fn paint_fractal(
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
    let max_dim = (w * w + h * h).sqrt() * 0.64;

    // Continuous infinite logarithmic zoom progression
    let continuous_gen = snap.phase * 0.46;
    let frac_zoom = continuous_gen.fract();
    let base_gen_idx = continuous_gen.floor() as i32;

    let generations = 20_usize;
    let symmetry = 8_usize; // rich 8-fold kaleidoscopic fractal mandala

    // Subtle radial kaleidoscopic guide rays pulsing from center
    for s in 0..(symmetry * 2) {
        let a = snap.phase * 0.12 + (s as f32 / (symmetry * 2) as f32) * 2.0 * PI;
        let b = snap.bars[(s * 3) % NUM_BANDS];
        let mut ray = PathBuilder::stroke(px(1.2 + b * 1.4));
        ray.move_to(point(px(cx), px(cy)));
        ray.line_to(point(px(cx + a.cos() * max_dim), px(cy + a.sin() * max_dim)));
        if let Ok(path) = ray.build() {
            window.paint_path(
                path,
                with_alpha(slot_color((s % 4) as u8, theme), 0.08 + b * 0.16),
            );
        }
    }

    let mut prev_outer_pts: Option<Vec<(f32, f32)>> = None;

    for g in 0..generations {
        let depth = g as f32 + frac_zoom; // 0.0 .. 20.0
        let norm_depth = depth / generations as f32;
        let radius = 7.0 * 1.30_f32.powf(depth);
        if radius > max_dim * 1.35 {
            prev_outer_pts = None;
            continue;
        }

        let fade_in = (depth / 1.6).clamp(0.0, 1.0);
        let fade_out = ((max_dim * 1.28 - radius) / (max_dim * 0.42)).clamp(0.0, 1.0);
        let gen_alpha = fade_in * fade_out;
        if gen_alpha < 0.02 {
            prev_outer_pts = None;
            continue;
        }

        let gen_id = (base_gen_idx - g as i32).rem_euclid(4) as u8;
        let band_ix = (((base_gen_idx - g as i32).rem_euclid(NUM_BANDS as i32)) as usize)
            .min(NUM_BANDS - 1);
        let band_energy = snap.bars[band_ix];
        let color = slot_color(gen_id, theme);
        let alt_color = slot_color(gen_id + 1, theme);

        let dir = if (base_gen_idx - g as i32) % 2 == 0 {
            1.0_f32
        } else {
            -1.0_f32
        };
        let rot = snap.phase * 0.22 * dir + depth * 0.22 + snap.mid * 0.16 * dir;
        let pulse_r = radius * (1.0 + band_energy * 0.18 + snap.beat_pulse * 0.07);
        let inner_ratio = 0.58 + 0.14 * (snap.phase * 0.75 + depth * 0.35).sin() + snap.bass * 0.08;

        let verts = symmetry * 2;
        let mut pts = Vec::with_capacity(verts + 1);
        let mut outer_pts = Vec::with_capacity(symmetry);
        for v in 0..=verts {
            let k = v % verts;
            let a = rot + (k as f32 / verts as f32) * 2.0 * PI;
            let r = if k % 2 == 0 {
                pulse_r
            } else {
                pulse_r * inner_ratio
            };
            let px_c = cx + a.cos() * r;
            let py_c = cy + a.sin() * r;
            pts.push(point(px(px_c), px(py_c)));
            if k % 2 == 0 && v < verts {
                outer_pts.push((px_c, py_c));
            }
        }

        // 1. Translucent glowing filled fractal facet (adds rich depth & saturation!)
        let mut fill_pb = PathBuilder::fill();
        for (ix, &pt) in pts.iter().enumerate() {
            if ix == 0 {
                fill_pb.move_to(pt);
            } else {
                fill_pb.line_to(pt);
            }
        }
        fill_pb.close();
        if let Ok(path) = fill_pb.build() {
            window.paint_path(
                path,
                with_alpha(color, (gen_alpha * (0.045 + band_energy * 0.065)).clamp(0.01, 0.16)),
            );
        }

        // 2. Inter-generation fractal web threads linking this generation to the previous one
        if let Some(ref prev) = prev_outer_pts {
            if prev.len() == outer_pts.len() && radius > 18.0 {
                let mut web = PathBuilder::stroke(px((1.0 + norm_depth * 1.4).clamp(1.0, 2.6)));
                for i in 0..symmetry {
                    let (ax, ay) = prev[i];
                    let (bx, by) = outer_pts[i];
                    web.move_to(point(px(ax), px(ay)));
                    web.line_to(point(px(bx), px(by)));
                }
                if let Ok(path) = web.build() {
                    window.paint_path(
                        path,
                        with_alpha(alt_color, (gen_alpha * (0.22 + band_energy * 0.34)).clamp(0.02, 0.58)),
                    );
                }
            }
        }

        // 3. Double-pass neon glow + crisp core stroke on the main fractal star contour
        let stroke_w = (1.3 + norm_depth * 2.8 + band_energy * 2.2).clamp(1.2, 5.8);
        let mut glow_pb = PathBuilder::stroke(px(stroke_w * 2.6));
        let mut core_pb = PathBuilder::stroke(px(stroke_w));
        for (ix, &pt) in pts.iter().enumerate() {
            if ix == 0 {
                glow_pb.move_to(pt);
                core_pb.move_to(pt);
            } else {
                glow_pb.line_to(pt);
                core_pb.line_to(pt);
            }
        }
        if let Ok(path) = glow_pb.build() {
            window.paint_path(
                path,
                with_alpha(color, (gen_alpha * (0.18 + band_energy * 0.24)).clamp(0.02, 0.42)),
            );
        }
        if let Ok(path) = core_pb.build() {
            window.paint_path(
                path,
                with_alpha(color, (gen_alpha * (0.62 + band_energy * 0.38)).clamp(0.06, 0.98)),
            );
        }

        // 4. Rich self-similar child stars + glowing halos budding on every outer vertex
        if radius > 24.0 && radius < max_dim * 1.05 {
            let sub_r = pulse_r * (0.25 + band_energy * 0.11 + snap.treble * 0.08);
            let sub_alpha = (gen_alpha * (0.48 + band_energy * 0.42)).clamp(0.04, 0.90);
            let sub_sw = (1.1 + norm_depth * 1.6).clamp(1.0, 3.0);

            for &(vx, vy) in &outer_pts {
                // Child star polygon (filled glow + crisp stroke)
                let mut sub_fill = PathBuilder::fill();
                let mut sub_stroke = PathBuilder::stroke(px(sub_sw));
                let sub_verts = 12_usize;
                for j in 0..=sub_verts {
                    let jk = j % sub_verts;
                    let sa = -rot * 1.6 + (jk as f32 / sub_verts as f32) * 2.0 * PI;
                    let sr = if jk % 2 == 0 { sub_r } else { sub_r * 0.52 };
                    let sp = point(px(vx + sa.cos() * sr), px(vy + sa.sin() * sr));
                    if j == 0 {
                        sub_fill.move_to(sp);
                        sub_stroke.move_to(sp);
                    } else {
                        sub_fill.line_to(sp);
                        sub_stroke.line_to(sp);
                    }
                }
                sub_fill.close();
                if let Ok(path) = sub_fill.build() {
                    window.paint_path(path, with_alpha(alt_color, (sub_alpha * 0.16).clamp(0.01, 0.22)));
                }
                if let Ok(path) = sub_stroke.build() {
                    window.paint_path(path, with_alpha(alt_color, sub_alpha));
                }

                // Glowing luminous vertex orb + outer halo
                let node_r = (2.2 + norm_depth * 3.0 + band_energy * 2.4).clamp(2.0, 7.5);
                let halo_r = node_r * 2.3;
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(vx - halo_r), px(vy - halo_r)),
                            size(px(halo_r * 2.0), px(halo_r * 2.0)),
                        ),
                        with_alpha(color, (gen_alpha * (0.20 + snap.beat_pulse * 0.20)).clamp(0.02, 0.42)),
                    )
                    .corner_radii(px(halo_r)),
                );
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(vx - node_r), px(vy - node_r)),
                            size(px(node_r * 2.0), px(node_r * 2.0)),
                        ),
                        with_alpha(theme.text_bright, (gen_alpha * (0.60 + snap.beat_pulse * 0.35)).clamp(0.08, 0.96)),
                    )
                    .corner_radii(px(node_r)),
                );
            }
        }

        prev_outer_pts = Some(outer_pts);
    }

    // 5. Radiant multi-ring fractal origin core pulsing at center
    let seed_r = (6.0 + snap.bass * 10.0 + snap.beat_pulse * 8.0).clamp(5.0, 26.0);
    window.paint_quad(
        fill(
            Bounds::new(
                point(px(cx - seed_r * 2.6), px(cy - seed_r * 2.6)),
                size(px(seed_r * 5.2), px(seed_r * 5.2)),
            ),
            with_alpha(theme.accent_secondary, 0.18 + snap.beat_pulse * 0.22),
        )
        .corner_radii(px(seed_r * 2.6)),
    );
    window.paint_quad(
        fill(
            Bounds::new(
                point(px(cx - seed_r * 1.4), px(cy - seed_r * 1.4)),
                size(px(seed_r * 2.8), px(seed_r * 2.8)),
            ),
            with_alpha(theme.accent_primary, 0.45 + snap.beat_pulse * 0.30),
        )
        .corner_radii(px(seed_r * 1.4)),
    );
    window.paint_quad(
        fill(
            Bounds::new(
                point(px(cx - seed_r * 0.7), px(cy - seed_r * 0.7)),
                size(px(seed_r * 1.4), px(seed_r * 1.4)),
            ),
            with_alpha(theme.text_bright, 0.95),
        )
        .corner_radii(px(seed_r * 0.7)),
    );
}

/// Stam Stable Fluids visualizer (`8 · Fluid`, inspired by prototype/visuals/fluid.js):
/// renders the live 2D incompressible Navier-Stokes dye field as silky overlapping ink clouds.
fn paint_fluid(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    let Some(ref fluid) = snap.fluid else {
        return;
    };
    let theme = &snap.theme;
    let cell_w = w / FLUID_W as f32;
    let cell_h = h / FLUID_H as f32;
    let c0 = theme.accent_command;
    let c1 = theme.accent_connected;
    let c2 = theme.accent_info;

    for y in 0..FLUID_H {
        let cy = oy + (y as f32 + 0.5) * cell_h;
        for x in 0..FLUID_W {
            let i = y * FLUID_W + x;
            let dr = fluid.dye_r[i];
            let dg = fluid.dye_g[i];
            let db = fluid.dye_b[i];
            let density = (dr + dg + db) * 0.42;
            if density < 0.03 {
                continue;
            }
            let sum = (dr + dg + db).max(1e-4);
            let wr = dr / sum;
            let wg = dg / sum;
            let wb = db / sum;
            let col = Rgba {
                r: (c0.r * wr + c1.r * wg + c2.r * wb).clamp(0.0, 1.0),
                g: (c0.g * wr + c1.g * wg + c2.g * wb).clamp(0.0, 1.0),
                b: (c0.b * wr + c1.b * wg + c2.b * wb).clamp(0.0, 1.0),
                a: (density * 0.58).clamp(0.03, 0.78),
            };
            let cx = ox + (x as f32 + 0.5) * cell_w;
            // Overlapping soft circular blobs blend smoothly with zero blocky edges!
            let rx = cell_w * (0.95 + density.min(1.0) * 0.45);
            let ry = cell_h * (0.95 + density.min(1.0) * 0.45);
            window.paint_quad(
                fill(
                    Bounds::new(point(px(cx - rx), px(cy - ry)), size(px(rx * 2.0), px(ry * 2.0))),
                    col,
                )
                .corner_radii(px(rx.min(ry))),
            );
        }
    }
}

/// Gray-Scott Reaction-Diffusion visualizer (`9 · Reaction`, inspired by prototype/visuals/reaction.js):
/// renders live chemical concentration `V` as organic glowing Turing corals & labyrinths.
fn paint_reaction(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    let Some(ref react) = snap.reaction else {
        return;
    };
    let theme = &snap.theme;
    let pad_x = (w * 0.03).clamp(12.0, 36.0);
    let pad_y = (h * 0.04).clamp(12.0, 36.0);
    let cell_w = (w - pad_x * 2.0) / REACT_W as f32;
    let cell_h = (h - pad_y * 2.0) / REACT_H as f32;

    for y in 0..REACT_H {
        let cy = oy + pad_y + (y as f32 + 0.5) * cell_h;
        for x in 0..REACT_W {
            let v = react.v[y * REACT_W + x];
            if v < 0.08 {
                continue;
            }
            let t = ((v - 0.08) / 0.55).clamp(0.0, 1.0);
            let color = if t > 0.78 {
                theme.text_bright
            } else if t > 0.52 {
                theme.accent_secondary
            } else if t > 0.28 {
                theme.accent_connected
            } else {
                theme.accent_info
            };
            let cx = ox + pad_x + (x as f32 + 0.5) * cell_w;
            let rad_x = cell_w * (0.38 + t * 0.46);
            let rad_y = cell_h * (0.38 + t * 0.46);
            window.paint_quad(
                fill(
                    Bounds::new(
                        point(px(cx - rad_x), px(cy - rad_y)),
                        size(px(rad_x * 2.0), px(rad_y * 2.0)),
                    ),
                    with_alpha(color, (0.18 + t * 0.78).clamp(0.12, 0.96)),
                )
                .corner_radii(px(rad_x.min(rad_y))),
            );
        }
    }
}

/// Scrolling Time × Frequency Spectrogram Waterfall (`0 · Spectrogram`, inspired by prototype/visuals/spectrogram.js).
fn paint_spectrogram(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    let Some(ref spec) = snap.spectrogram else {
        return;
    };
    let theme = &snap.theme;
    let pad_x = (w * 0.04).clamp(16.0, 48.0);
    let pad_y = (h * 0.09).clamp(24.0, 72.0);
    let usable_w = (w - pad_x * 2.0).max(120.0);
    let usable_h = (h - pad_y * 2.0).max(120.0);
    let col_w = usable_w / SPEC_COLS as f32;
    let row_h = usable_h / SPEC_ROWS as f32;

    // Subtle frame border
    window.paint_quad(fill(
        Bounds::new(
            point(px(ox + pad_x), px(oy + pad_y)),
            size(px(usable_w), px(usable_h)),
        ),
        with_alpha(theme.surface_chrome, 0.55),
    ));

    for c in 0..SPEC_COLS {
        let col = spec.column(c);
        let x = ox + pad_x + c as f32 * col_w;
        for r in 0..SPEC_ROWS {
            let val = col[r];
            if val < 0.04 {
                continue;
            }
            // Low frequencies at bottom, high frequencies at top
            let y = oy + pad_y + (SPEC_ROWS - 1 - r) as f32 * row_h;
            let color = if val > 0.82 {
                theme.text_bright
            } else if val > 0.62 {
                theme.accent_command
            } else if val > 0.40 {
                theme.accent_secondary
            } else if val > 0.20 {
                theme.accent_connected
            } else {
                theme.accent_info
            };
            window.paint_quad(fill(
                Bounds::new(
                    point(px(x), px(y)),
                    size(px(col_w + 0.6), px(row_h + 0.6)),
                ),
                with_alpha(color, (0.14 + val * 0.84).clamp(0.10, 0.98)),
            ));
        }
    }

    // Subtle horizontal octave guide lines
    for step in 1..4 {
        let gy = oy + pad_y + usable_h * (step as f32 / 4.0);
        window.paint_quad(fill(
            Bounds::new(point(px(ox + pad_x), px(gy)), size(px(usable_w), px(1.0))),
            with_alpha(theme.border_strong, 0.35),
        ));
    }
}

/// Technical Spectrum Analyzer (`- · Analyzer`, inspired by prototype/visuals/analyzer.js):
/// compares raw un-AGC'd dB bars + peak-hold against the smoothed post-AGC visual curve.
fn paint_analyzer(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    let theme = &snap.theme;
    let pad_x = (w * 0.06).clamp(24.0, 88.0);
    let pad_top = (h * 0.14).clamp(40.0, 96.0);
    let pad_bot = (h * 0.19).clamp(64.0, 140.0);
    let usable_w = (w - pad_x * 2.0).max(120.0);
    let usable_h = (h - pad_top - pad_bot).max(100.0);
    let base_y = oy + pad_top + usable_h;

    // 1. Horizontal dB reference grid (-72 dB to 0 dB in 6 steps)
    for g in 0..=6 {
        let gy = oy + pad_top + usable_h * (g as f32 / 6.0);
        window.paint_quad(fill(
            Bounds::new(point(px(ox + pad_x), px(gy)), size(px(usable_w), px(1.0))),
            with_alpha(theme.border_strong, if g == 6 { 0.75 } else { 0.30 }),
        ));
    }

    // 2. Raw un-AGC'd dB bars + crisp peak-hold ticks
    let step = usable_w / NUM_BANDS as f32;
    let bar_w = (step * 0.68).clamp(3.0, 20.0);
    let bar_off = (step - bar_w) * 0.5;
    for i in 0..NUM_BANDS {
        let raw_v = snap.raw_db_bars[i].clamp(0.0, 1.0);
        let agc_peak = snap.peaks[i].clamp(0.0, 1.0);
        let bx = ox + pad_x + i as f32 * step + bar_off;
        let bh = (raw_v * usable_h).max(2.0);
        window.paint_quad(fill(
            Bounds::new(point(px(bx), px(base_y - bh)), size(px(bar_w), px(bh))),
            with_alpha(theme.accent_info, 0.58),
        ));

        // Peak-hold marker (post-AGC peak)
        let py = base_y - (agc_peak * usable_h).max(2.0) - 3.0;
        window.paint_quad(fill(
            Bounds::new(point(px(bx), px(py)), size(px(bar_w), px(2.5))),
            with_alpha(theme.accent_command, 0.90),
        ));
    }

    // 3. Post-AGC visual mapping comparison curve (what the visualizers see!)
    let mut curve = PathBuilder::stroke(px(2.6));
    for i in 0..NUM_BANDS {
        let cx = ox + pad_x + (i as f32 + 0.5) * step;
        let cy = base_y - snap.bars[i].clamp(0.0, 1.0) * usable_h;
        if i == 0 {
            curve.move_to(point(px(cx), px(cy)));
        } else {
            curve.line_to(point(px(cx), px(cy)));
        }
    }
    if let Ok(path) = curve.build() {
        window.paint_path(path, with_alpha(theme.accent_primary, 0.95));
    }
}

impl SpotiflowApp {
    /// Fullscreen Now Playing + Real-Time Audio Visualizer Overlay (`Spotiflow — 11 Visualizer Overlay`, `50:1010`).
    /// The visualization fills 100% of the window; all HUD chrome (top bar, floating dock,
    /// and status strip) automatically hides when the cursor is idle and reappears on mouse movement.
    pub fn render_visualizer_overlay(
        &self,
        is_fullscreen: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let pb = &self.playback;
        let viz = &self.viz;
        let show_hud = self.viz_hud_visible;
        let show_status_bar = show_hud && !is_fullscreen;

        let snapshot = VizRenderSnapshot {
            mode: viz.mode,
            bars: viz.bars,
            peaks: viz.peaks,
            raw_db_bars: viz.raw_db_bars,
            waveform: viz.waveform,
            particles: viz.particles,
            fluid: if viz.mode == VizMode::Fluid {
                Some(viz.fluid.clone())
            } else {
                None
            },
            reaction: if viz.mode == VizMode::Reaction {
                Some(viz.reaction.clone())
            } else {
                None
            },
            spectrogram: if viz.mode == VizMode::Spectrogram {
                Some(viz.spectrogram.clone())
            } else {
                None
            },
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
                .px(px(7.0))
                .py(px(4.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap(px(4.0))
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
                        .text_size(px(10.0))
                        .text_color(if active {
                            theme.accent_primary
                        } else {
                            theme.text_muted
                        })
                        .child(mode.key_hint()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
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
                        .child(mode.short_label()),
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
            .overflow_hidden()
            .bg(theme.surface_canvas)
            .on_mouse_move(cx.listener(|this, _, _, cx| {
                this.notify_visualizer_mouse_move(cx);
            }))
            // === FULL-BLEED GPU VISUALIZER CANVAS (always 100% size, zero layout jump) ===
            .child(
                div().absolute().inset_0().size_full().child(
                    canvas(
                        move |_bounds, _window, _cx| snapshot.clone(),
                        move |bounds, snap, window, _cx| {
                            paint_visualizer_canvas(bounds, &snap, window);
                        },
                    )
                    .size_full(),
                ),
            )
            // === FLOATING TOP HUD BAR (auto-hides when cursor is still) ===
            .when(show_hud, |root| {
                root.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(64.0))
                        .px(px(28.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.0))
                        .child(
                            div()
                                .id("viz-top-drag-region")
                                .window_control_area(WindowControlArea::Drag)
                                .absolute()
                                .top(px(6.0))
                                .left(px(6.0))
                                .right(px(6.0))
                                .bottom(px(0.0)),
                        )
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
                            .id("viz-mode-bar")
                            .occlude()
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
                            .occlude()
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
            })
            // === FLOATING BOTTOM CHROME (Freq axis + Now Playing Dock + optional Status Bar) ===
            .when(show_hud, |root| {
                root.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .flex()
                        .flex_col()
                        .when(viz.mode == VizMode::Spectrum || viz.mode == VizMode::Analyzer, |d| {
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
                        })
                        // Floating Now Playing + Transport Dock
                        .child(
                            div()
                                .w_full()
                                .px(px(28.0))
                                .pb(if show_status_bar { px(18.0) } else { px(26.0) })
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
                        // === BOTTOM TUI STATUS BAR (hidden in fullscreen and when cursor is idle) ===
                        .when(show_status_bar, |d| {
                            d.child(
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
                                                        ":viz · {} ({}/{})",
                                                        viz.mode.label(),
                                                        viz.mode.index() + 1,
                                                        VizMode::ALL.len()
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.0))
                                            .text_color(theme.chrome_subtle)
                                            .child("1-9,0,A Mode · ←/→ Cycle · Space Play/Pause · m Mute · v / Esc Close"),
                                    ),
                            )
                        }),
                )
            })
    }
}
