use crate::audio_viz::{VizMode, VizParticle, NUM_BANDS, NUM_PARTICLES, TRAIL_LEN, WAVEFORM_LEN};
use crate::models::{format_ms, NavSection, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::components::{cover_thumbnail, play_circle_icon, MONO_FONT};
use crate::ui::theme::ThemePalette;
use crate::viz_sims::{FluidSim, ReactionSim, FLUID_H, FLUID_W, REACT_H, REACT_W};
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
    waveform: [f32; WAVEFORM_LEN],
    particles: [VizParticle; NUM_PARTICLES],
    fluid: Option<FluidSim>,
    reaction: Option<ReactionSim>,
    bass: f32,
    mid: f32,
    treble: f32,
    beat_pulse: f32,
    phase: f32,
    track_seed: u64,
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

    // 48 radial frequency rays batched into 4 PathBuilders (12x fewer CPU tessellations!)
    let rot = snap.phase * 0.18;
    let mut band_builders = [
        PathBuilder::stroke(px(4.5)),
        PathBuilder::stroke(px(4.5)),
        PathBuilder::stroke(px(4.5)),
        PathBuilder::stroke(px(4.5)),
    ];
    for i in 0..NUM_BANDS {
        let t = i as f32 / (NUM_BANDS - 1) as f32;
        let angle = rot + (i as f32 / NUM_BANDS as f32) * 2.0 * PI - PI * 0.5;
        let val = snap.bars[i].clamp(0.0, 1.0);
        let peak = snap.peaks[i].clamp(0.0, 1.0);
        let r0 = base_r + 4.0;
        let r1 = r0 + (val * max_ray).max(6.0);
        let slot = if t > 0.72 {
            3
        } else if t > 0.46 {
            2
        } else if t > 0.22 {
            1
        } else {
            0
        };
        band_builders[slot].move_to(point(px(cx + angle.cos() * r0), px(cy + angle.sin() * r0)));
        band_builders[slot].line_to(point(px(cx + angle.cos() * r1), px(cy + angle.sin() * r1)));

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
    let band_colors = [
        theme.accent_primary,
        theme.accent_connected,
        theme.accent_secondary,
        theme.accent_command,
    ];
    for (pb, col) in band_builders.into_iter().zip(band_colors) {
        if let Ok(path) = pb.build() {
            window.paint_path(path, with_alpha(col, 0.92));
        }
    }

    // Onset burst sparks radiating around the radial ring (inspired by prototype/visuals/radial.js)
    for p in snap.particles.iter().take(24) {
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

    // 1. Glowing Curl-Noise Flow Field trails batched into 4 PathBuilders (~50x faster!)
    let mut trail_builders = [
        PathBuilder::stroke(px(2.2)),
        PathBuilder::stroke(px(2.2)),
        PathBuilder::stroke(px(2.2)),
        PathBuilder::stroke(px(2.2)),
    ];
    for p in &snap.particles {
        let slot = (p.color_ix % 4) as usize;
        let head_x = ox + p.x * w;
        let head_y = oy + p.y * h;
        let mut prev_x = head_x;
        let mut prev_y = head_y;
        let mut started = false;
        for &(tx, ty) in p.trail.iter().take(TRAIL_LEN) {
            let sx = ox + tx * w;
            let sy = oy + ty * h;
            let jump = ((sx - prev_x).powi(2) + (sy - prev_y).powi(2)).sqrt();
            if jump > w * 0.16 {
                break;
            }
            if !started {
                trail_builders[slot].move_to(point(px(head_x), px(head_y)));
                started = true;
            }
            trail_builders[slot].line_to(point(px(sx), px(sy)));
            prev_x = sx;
            prev_y = sy;
        }
    }
    for (slot, pb) in trail_builders.into_iter().enumerate() {
        if let Ok(path) = pb.build() {
            window.paint_path(
                path,
                with_alpha(slot_color(slot as u8, theme), 0.45 + snap.mid * 0.30),
            );
        }
    }

    // 2. Glowing particle heads (direct GPU instanced quads)
    for p in &snap.particles {
        let px_c = ox + p.x * w;
        let py_c = oy + p.y * h;
        let r = p.size * (0.65 + p.energy * 1.25 + snap.beat_pulse * 0.30);
        let color = slot_color(p.color_ix, theme);

        let halo_r = r * 2.1;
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
    let cols = 40_usize;
    let rows = 22_usize;
    let pad_x = (w * 0.03).clamp(14.0, 44.0);
    let pad_y = (h * 0.04).clamp(12.0, 36.0);
    let cell_w = ((w - pad_x * 2.0) / cols as f32).max(5.0);
    let cell_h = ((h - pad_y * 2.0) / rows as f32).max(5.0);
    let t = snap.phase;

    // Song-adaptive plasma formula + per-track frequency & palette DNA
    let formula = (snap.track_seed % 5) as usize;
    let freq_mul = 0.85 + (((snap.track_seed >> 8) & 0x3F) as f32 / 63.0) * 0.45;
    let color_shift = (((snap.track_seed >> 16) & 0xFF) as f32 / 255.0) * 0.35;
    let arms = 3.0 + ((snap.track_seed >> 24) % 4) as f32;

    // Orbiting dual wave sources for Formula 3 (Twin Ripples)
    let s1x = 0.5 + (t * 0.65).cos() * (0.22 + snap.mid * 0.10);
    let s1y = 0.5 + (t * 0.50).sin() * (0.20 + snap.bass * 0.10);
    let s2x = 0.5 - (t * 0.55).cos() * (0.24 + snap.treble * 0.08);
    let s2y = 0.5 - (t * 0.72).sin() * (0.18 + snap.mid * 0.10);

    for r in 0..rows {
        let ny = r as f32 / (rows - 1) as f32;
        for c in 0..cols {
            let nx = c as f32 / (cols - 1) as f32;
            let band = snap.bars[(c * NUM_BANDS) / cols];
            let dx = nx - 0.5;
            let dy = ny - 0.5;
            let dist = (dx * dx + dy * dy).sqrt();

            let raw_wave = match formula {
                // 0: Concentric Wave Rings
                0 => {
                    let v1 = (nx * 7.4 * freq_mul + t * 1.15).sin();
                    let v2 = (ny * 6.0 * freq_mul - t * 0.90).cos();
                    let v3 = ((dist * 12.5 * freq_mul)
                        - t * (1.85 + snap.bass * 1.45 + snap.treble * 0.85))
                        .sin();
                    (v1 + v2 + v3) / 3.0
                }
                // 1: Spiral Vortex Plasma
                1 => {
                    let ang = dy.atan2(dx);
                    let v1 = (ang * arms + dist * 13.0 * freq_mul - t * (2.0 + snap.bass * 1.4)).sin();
                    let v2 = (dist * 10.0 * freq_mul - t * 1.35 + snap.mid * 2.2).cos();
                    v1 * 0.62 + v2 * 0.38
                }
                // 2: Diamond / Kaleidoscope Grid
                2 => {
                    let u = (nx + ny) * 8.5 * freq_mul;
                    let v = (nx - ny) * 8.5 * freq_mul;
                    let v1 = (u + t * (1.2 + snap.mid)).sin() * (v - t * (1.0 + snap.treble)).cos();
                    let v2 = (dist * 14.0 - t * (1.9 + snap.bass * 1.6)).sin();
                    v1 * 0.65 + v2 * 0.35
                }
                // 3: Twin-Source Ripple Interference
                3 => {
                    let d1 = ((nx - s1x).powi(2) + (ny - s1y).powi(2)).sqrt();
                    let d2 = ((nx - s2x).powi(2) + (ny - s2y).powi(2)).sqrt();
                    let v1 = (d1 * 16.0 * freq_mul - t * (2.2 + snap.bass * 1.5)).sin();
                    let v2 = (d2 * 16.0 * freq_mul - t * (1.8 + snap.treble * 1.2)).sin();
                    (v1 + v2) * 0.5
                }
                // 4: Hyperbolic Warp Field
                _ => {
                    let ang = dy.atan2(dx);
                    let v1 = ((dx * dx - dy * dy) * 24.0 * freq_mul + t * (1.5 + snap.bass * 1.3)).sin();
                    let v2 = ((2.0 * dx * dy) * 24.0 * freq_mul - t * (1.2 + snap.mid)).cos();
                    let v3 = (ang * 2.0 + dist * 9.0 - t * 1.6).sin();
                    (v1 + v2 + v3) / 3.0
                }
            };

            let field = (raw_wave + 1.0) * 0.5;
            let intensity =
                (field * 0.48 + band * 0.68 + snap.bass * 0.22 + snap.beat_pulse * 0.34)
                    .clamp(0.0, 1.0);

            let color = band_color((field * 0.72 + nx * 0.22 + color_shift).fract(), theme);
            let inset = (1.0 - intensity) * 3.4 + 0.6;
            let bw = (cell_w - inset * 2.0).max(2.5);
            let bh = (cell_h - inset * 2.0).max(2.5);
            let bx = ox + pad_x + c as f32 * cell_w + (cell_w - bw) * 0.5;
            let by = oy + pad_y + r as f32 * cell_h + (cell_h - bh) * 0.5;

            window.paint_quad(
                fill(
                    Bounds::new(point(px(bx), px(by)), size(px(bw), px(bh))),
                    with_alpha(color, 0.14 + intensity * 0.76),
                )
                .corner_radii(px((bw.min(bh) * 0.30).min(5.0))),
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
    let event_r = min_dim * (0.145 + snap.bass * 0.048 + snap.beat_pulse * 0.036);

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

    let ring_count = 9_usize;
    let mut rings = Vec::with_capacity(ring_count);
    for ix in 0..ring_count {
        let frac = ix as f32 / (ring_count - 1) as f32;
        let band_val = snap.bars[(ix * 5 + 1).min(NUM_BANDS - 1)];
        let rx = event_r * (1.22 + frac * 2.15 + band_val * 0.18);
        let ry = rx * disk_tilt_y;
        let color = if frac < 0.22 {
            hot_core
        } else if frac < 0.52 {
            gold
        } else if frac < 0.80 {
            plasma_orange
        } else {
            deep_rim
        };
        let alpha = ((1.0 - frac * 0.65) * (0.45 + band_val * 0.44 + snap.beat_pulse * 0.16))
            .clamp(0.12, 0.94);
        let stroke_w = (7.5 - frac * 3.8 + band_val * 3.0).max(2.0);
        rings.push(DiskRing {
            rx,
            ry,
            wobble_amp: 1.8 + band_val * 4.5,
            speed: 2.6 - frac * 1.2,
            color,
            alpha,
            stroke_w,
        });
    }

    // Single-pass seamless ring half (32 segs -> 3x fewer Lyon vertices, still silky smooth!)
    let draw_disk_half = |ring: &DiskRing, start_a: f32, end_a: f32, alpha_mul: f32, window: &mut Window| {
        let segs = 32_usize;
        let mut core = PathBuilder::stroke(px(ring.stroke_w));
        for s in 0..=segs {
            let a = start_a + (s as f32 / segs as f32) * (end_a - start_a);
            let wobble = (a * 4.0 + snap.phase * ring.speed).sin() * ring.wobble_amp;
            let lx = a.cos() * (ring.rx + wobble);
            let ly = a.sin() * (ring.ry + wobble * 0.30);
            let (px_c, py_c) = project_disk(lx, ly);
            let pt = point(px(px_c), px(py_c));
            if s == 0 {
                core.move_to(pt);
            } else {
                core.line_to(pt);
            }
        }
        if let Ok(path) = core.build() {
            window.paint_path(path, with_alpha(ring.color, (ring.alpha * alpha_mul).clamp(0.05, 0.95)));
        }
    };

    // 2. Back half of the accretion disk (PI .. 2*PI, behind the event horizon)
    for ring in rings.iter().rev() {
        draw_disk_half(ring, PI, 2.0 * PI, 0.78, window);
    }

    // 3. Seamless full-loop Gravitational Lensing Halo (5 closed Einstein rings, 48 segs)
    let lens_layers = 5_usize;
    for l in (0..lens_layers).rev() {
        let frac = l as f32 / (lens_layers - 1) as f32;
        let band_val = snap.bars[((l + 1) * 6).min(NUM_BANDS - 1)];
        let r_base = event_r * (1.07 + frac * 0.56 + band_val * 0.14 + snap.beat_pulse * 0.045);
        let color = if frac < 0.28 {
            hot_core
        } else if frac < 0.62 {
            gold
        } else {
            plasma_orange
        };
        let alpha = ((1.0 - frac * 0.70) * (0.48 + band_val * 0.38 + snap.beat_pulse * 0.18))
            .clamp(0.09, 0.90);
        let sw = (6.8 - frac * 3.4 + snap.beat_pulse * 2.2).max(1.8);

        let mut core = PathBuilder::stroke(px(sw));
        let segs = 48_usize;
        for s in 0..=segs {
            let a = (s as f32 / segs as f32) * 2.0 * PI;
            let eq_flare = a.cos().abs().powf(2.4) * (0.24 + frac * 0.22);
            let ripple = (a * 6.0 + snap.phase * 1.6).sin() * (1.2 + band_val * 3.5);
            let lx = a.cos() * (r_base * (1.0 + eq_flare) + ripple);
            let ly = a.sin() * (r_base * (0.95 + frac * 0.06) + ripple * 0.5);
            let (px_c, py_c) = project_disk(lx, ly);
            let pt = point(px(px_c), px(py_c));
            if s == 0 {
                core.move_to(pt);
            } else {
                core.line_to(pt);
            }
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

    // 5. Blazing closed Photon Ring (2 fast strokes, 48 segs)
    for (dr, sw, col, al) in [
        (3.2_f32, 6.5_f32, gold, 0.50 + snap.beat_pulse * 0.28),
        (0.6_f32, 2.2_f32, hot_core, 0.92 + snap.beat_pulse * 0.08),
    ] {
        let mut pr = PathBuilder::stroke(px(sw));
        let segs = 48_usize;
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

    // 6. Front half of the EXACT SAME accretion disk rings (0 .. PI)
    for ring in &rings {
        draw_disk_half(ring, 0.0, PI, 1.0, window);
    }

    // 7. Orbiting relativistic plasma sparks (64 direct GPU quads)
    for i in 0..64_usize {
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
    let lens_r = w.min(h) * 0.50;
    let max_dim = (w * w + h * h).sqrt() * 0.68;

    // Inverted Fisheye (Concave Pincushion / Hyperspace Tunnel warp):
    // pulls the center inward into depth while curving & stretching outer fractal edges
    // outward toward the corners of the screen, punching aggressively with bass & beats!
    let pin_k = 0.58 + snap.bass * 0.95 + snap.beat_pulse * 0.55;
    let fisheye = |x: f32, y: f32| -> (f32, f32) {
        let dx = (x - cx) / lens_r;
        let dy = (y - cy) / lens_r;
        let r = (dx * dx + dy * dy).sqrt();
        if r < 1e-4 {
            return (cx, cy);
        }
        let r_clamped = r.min(2.2);
        let r_warped = r * (0.48 + pin_k * r_clamped * r_clamped);
        let scale = r_warped / r;
        (cx + dx * scale * lens_r, cy + dy * scale * lens_r)
    };

    // Continuous infinite logarithmic zoom progression
    let continuous_gen = snap.phase * 0.46;
    let frac_zoom = continuous_gen.fract();
    let base_gen_idx = continuous_gen.floor() as i32;

    let generations = 13_usize;
    let symmetry = 8_usize; // rich 8-fold kaleidoscopic fractal mandala

    // Fisheye-curved radial kaleidoscopic guide rays batched into 1 PathBuilder
    let mut rays_pb = PathBuilder::stroke(px(1.4 + snap.bass * 1.0));
    for s in 0..(symmetry * 2) {
        let a = snap.phase * 0.12 + (s as f32 / (symmetry * 2) as f32) * 2.0 * PI;
        let ray_steps = 8_usize;
        for step in 0..=ray_steps {
            let f = step as f32 / ray_steps as f32;
            let (wx, wy) = fisheye(cx + a.cos() * max_dim * f, cy + a.sin() * max_dim * f);
            if step == 0 {
                rays_pb.move_to(point(px(wx), px(wy)));
            } else {
                rays_pb.line_to(point(px(wx), px(wy)));
            }
        }
    }
    if let Ok(path) = rays_pb.build() {
        window.paint_path(path, with_alpha(theme.accent_connected, 0.13 + snap.bass * 0.15));
    }

    let mut prev_outer_pts: Option<Vec<(f32, f32)>> = None;

    for g in 0..generations {
        let depth = g as f32 + frac_zoom; // 0.0 .. 13.0
        let norm_depth = depth / generations as f32;
        let radius = 8.0 * 1.48_f32.powf(depth);
        if radius > max_dim * 1.45 {
            prev_outer_pts = None;
            continue;
        }

        let fade_in = (depth / 1.4).clamp(0.0, 1.0);
        let fade_out = ((max_dim * 1.38 - radius) / (max_dim * 0.45)).clamp(0.0, 1.0);
        let gen_alpha = fade_in * fade_out;
        if gen_alpha < 0.03 {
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
        let rot = snap.phase * 0.26 * dir + depth * 0.24 + snap.mid * 0.32 * dir;
        let pulse_r = radius * (1.0 + band_energy * 0.34 + snap.beat_pulse * 0.18);
        let inner_ratio = 0.55 + 0.16 * (snap.phase * 0.85 + depth * 0.35).sin() + snap.bass * 0.15;

        // Build raw star vertices, then subdivide edges (3 steps/edge) through fisheye lens
        // so straight fractal edges bend into lush spherical arcs!
        let verts = symmetry * 2;
        let mut raw_verts = Vec::with_capacity(verts + 1);
        let mut outer_pts = Vec::with_capacity(symmetry);
        for v in 0..=verts {
            let k = v % verts;
            let a = rot + (k as f32 / verts as f32) * 2.0 * PI;
            let r = if k % 2 == 0 {
                pulse_r
            } else {
                pulse_r * inner_ratio
            };
            let rx = cx + a.cos() * r;
            let ry = cy + a.sin() * r;
            raw_verts.push((rx, ry));
            if k % 2 == 0 && v < verts {
                outer_pts.push(fisheye(rx, ry));
            }
        }

        let subdiv = if radius > 55.0 { 3_usize } else { 1_usize };
        let mut pts = Vec::with_capacity(verts * subdiv + 1);
        for v in 0..verts {
            let (x0, y0) = raw_verts[v];
            let (x1, y1) = raw_verts[v + 1];
            for s in 0..subdiv {
                let f = s as f32 / subdiv as f32;
                let (wx, wy) = fisheye(x0 + (x1 - x0) * f, y0 + (y1 - y0) * f);
                pts.push(point(px(wx), px(wy)));
            }
        }
        if let Some(&first) = pts.first() {
            pts.push(first);
        }

        // 1. Translucent glowing filled fractal facet (only on mid/large layers)
        if radius > 26.0 {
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
                    with_alpha(color, (gen_alpha * (0.055 + band_energy * 0.075)).clamp(0.01, 0.18)),
                );
            }
        }

        // 2. Crisp fisheye-curved main fractal star contour
        let stroke_w = (1.5 + norm_depth * 3.0 + band_energy * 2.0).clamp(1.4, 5.8);
        let mut core_pb = PathBuilder::stroke(px(stroke_w));
        for (ix, &pt) in pts.iter().enumerate() {
            if ix == 0 {
                core_pb.move_to(pt);
            } else {
                core_pb.line_to(pt);
            }
        }
        if let Ok(path) = core_pb.build() {
            window.paint_path(
                path,
                with_alpha(color, (gen_alpha * (0.68 + band_energy * 0.32)).clamp(0.08, 0.98)),
            );
        }

        // 3. Batch all 8 fisheye-warped child sub-fractal stars + inter-gen web spokes into ONE PathBuilder!
        if radius > 28.0 && radius < max_dim * 1.15 {
            let sub_r = pulse_r * (0.24 + band_energy * 0.10 + snap.treble * 0.07);
            let sub_alpha = (gen_alpha * (0.50 + band_energy * 0.40)).clamp(0.05, 0.90);
            let sub_sw = (1.2 + norm_depth * 1.5).clamp(1.1, 2.8);
            let mut sub_batch = PathBuilder::stroke(px(sub_sw));

            if let Some(ref prev) = prev_outer_pts {
                if prev.len() == outer_pts.len() {
                    for i in 0..symmetry {
                        sub_batch.move_to(point(px(prev[i].0), px(prev[i].1)));
                        sub_batch.line_to(point(px(outer_pts[i].0), px(outer_pts[i].1)));
                    }
                }
            }

            let sub_verts = 8_usize;
            for v_idx in 0..symmetry {
                let (raw_vx, raw_vy) = raw_verts[v_idx * 2];
                let (vx, vy) = outer_pts[v_idx];
                for j in 0..=sub_verts {
                    let jk = j % sub_verts;
                    let sa = -rot * 1.6 + (jk as f32 / sub_verts as f32) * 2.0 * PI;
                    let sr = if jk % 2 == 0 { sub_r } else { sub_r * 0.50 };
                    let (swx, swy) = fisheye(raw_vx + sa.cos() * sr, raw_vy + sa.sin() * sr);
                    let sp = point(px(swx), px(swy));
                    if j == 0 {
                        sub_batch.move_to(sp);
                    } else {
                        sub_batch.line_to(sp);
                    }
                }

                // Glowing luminous vertex orb (fast GPU quad)
                let node_r = (2.2 + norm_depth * 2.6 + band_energy * 2.0).clamp(2.0, 6.8);
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(vx - node_r), px(vy - node_r)),
                            size(px(node_r * 2.0), px(node_r * 2.0)),
                        ),
                        with_alpha(theme.text_bright, (gen_alpha * (0.65 + snap.beat_pulse * 0.30)).clamp(0.08, 0.96)),
                    )
                    .corner_radii(px(node_r)),
                );
            }
            if let Ok(path) = sub_batch.build() {
                window.paint_path(path, with_alpha(alt_color, sub_alpha));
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
            let density = (dr + dg + db) * 0.46;
            if density < 0.045 {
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
                a: (density * (0.58 + snap.beat_pulse * 0.22)).clamp(0.04, 0.86),
            };
            let cx = ox + (x as f32 + 0.5) * cell_w;
            // Overlapping soft circular blobs blend smoothly with zero blocky edges!
            let rx = cell_w * (0.92 + density.min(1.0) * 0.42 + snap.bass * 0.16);
            let ry = cell_h * (0.92 + density.min(1.0) * 0.42 + snap.bass * 0.16);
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
            bass: viz.bass,
            mid: viz.mid,
            treble: viz.treble,
            beat_pulse: viz.beat_pulse,
            phase: viz.phase,
            track_seed: viz.track_seed,
            theme,
        };

        let mut bpm_label = if viz.estimated_bpm > 0 {
            format!("PCM LIVE · 320k · {} BPM", viz.estimated_bpm)
        } else if pb.is_playing {
            "PCM LIVE · 320k".to_string()
        } else {
            "PCM READY · PAUSED".to_string()
        };
        if let Some(formula) = viz.active_formula_label() {
            bpm_label.push_str(" · ");
            bpm_label.push_str(formula);
        }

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
                                            .child("1-9 Mode · ←/→ Cycle · Space Play/Pause · m Mute · v / Esc Close"),
                                    ),
                            )
                        }),
                )
            })
    }
}
