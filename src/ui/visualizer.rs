use crate::audio_viz::{VizMode, VizParticle, NUM_BANDS, NUM_PARTICLES, WAVEFORM_LEN};
use crate::models::{format_ms, NavSection, UiCommand};
use crate::ui::app::SpotiflowApp;
use crate::ui::components::{cover_thumbnail, play_circle_icon, MONO_FONT};
use crate::ui::theme::ThemePalette;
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

/// Gargantua-style relativistic Black Hole visualizer:
/// pitch-black event horizon, blazing photon ring, gravitational lensing arcs,
/// and a swirling 3D accretion disk reacting to real-time PCM FFT bands and bass kicks.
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
    let event_r = min_dim * (0.145 + snap.bass * 0.022 + snap.beat_pulse * 0.016);

    // Hot accretion palette derived from theme accents (gold -> orange -> crimson/warm glow)
    let hot_core = theme.text_bright;
    let gold = theme.accent_secondary;
    let plasma_orange = theme.accent_command;
    let deep_rim = theme.accent_liked;
    let void_black = Rgba {
        r: 0.02,
        g: 0.02,
        b: 0.028,
        a: 1.0,
    };

    // 1. Subtle gravitationally-bent distant starfield
    for i in 0..64_usize {
        let seed_a = i as f32 * 2.39996;
        let base_dist = 0.24 + ((i * 29) % 100) as f32 * 0.0068;
        let a = seed_a + snap.phase * 0.015 * if i % 2 == 0 { 1.0 } else { -0.6 };
        let sx = cx + a.cos() * w * 0.55 * base_dist;
        let sy = cy + a.sin() * h * 0.55 * base_dist;
        let dist = ((sx - cx).powi(2) + (sy - cy).powi(2)).sqrt();
        if dist < event_r * 1.15 {
            continue;
        }
        let twinkle = 0.22 + 0.35 * ((snap.phase * 2.2 + i as f32).sin() * 0.5 + 0.5);
        let sr = 1.0 + (i % 3) as f32 * 0.55;
        window.paint_quad(
            fill(
                Bounds::new(point(px(sx - sr), px(sy - sr)), size(px(sr * 2.0), px(sr * 2.0))),
                with_alpha(hot_core, twinkle),
            )
            .corner_radii(px(sr)),
        );
    }

    // 2. Back half of the tilted accretion disk (behind the black hole, y < cy)
    let disk_tilt_y = 0.27_f32;
    let disk_rot = -0.14_f32; // slight cinematic Gargantua tilt
    let (sin_t, cos_t) = disk_rot.sin_cos();
    let project_disk = |x: f32, y: f32| -> (f32, f32) {
        (cx + x * cos_t - y * sin_t, cy + x * sin_t + y * cos_t)
    };

    for ring_ix in (0..9_usize).rev() {
        let frac = ring_ix as f32 / 8.0; // 0 = inner hot, 1 = outer cool
        let band_val = snap.bars[(ring_ix * 5).min(NUM_BANDS - 1)];
        let rx = event_r * (1.32 + frac * 1.95 + band_val * 0.22);
        let ry = rx * disk_tilt_y;
        let color = if frac < 0.25 {
            hot_core
        } else if frac < 0.55 {
            gold
        } else if frac < 0.82 {
            plasma_orange
        } else {
            deep_rim
        };
        let alpha = ((1.0 - frac * 0.72) * (0.28 + band_val * 0.42 + snap.bass * 0.16)).clamp(0.06, 0.88);
        let stroke_w = (4.5 - frac * 2.4 + band_val * 2.8).max(1.4);

        let mut arc = PathBuilder::stroke(px(stroke_w));
        let segs = 40_usize;
        for s in 0..=segs {
            // Back half: PI .. 2*PI
            let a = PI + (s as f32 / segs as f32) * PI;
            let wobble = (a * 6.0 - snap.phase * (2.6 - frac)).sin() * (2.0 + band_val * 6.0);
            let lx = a.cos() * (rx + wobble);
            let ly = a.sin() * (ry + wobble * 0.35);
            let (px_c, py_c) = project_disk(lx, ly);
            if s == 0 {
                arc.move_to(point(px(px_c), px(py_c)));
            } else {
                arc.line_to(point(px(px_c), px(py_c)));
            }
        }
        if let Ok(path) = arc.build() {
            window.paint_path(path, with_alpha(color, alpha));
        }
    }

    // 3. Gravitational lensing halo — upper & lower Einstein arcs bending light over/under the void
    for (dir, layer_count) in [(-1.0_f32, 5_usize), (1.0_f32, 4_usize)] {
        for l in 0..layer_count {
            let frac = l as f32 / layer_count as f32;
            let band_val = snap.bars[((l + 2) * 4).min(NUM_BANDS - 1)];
            let r_lens = event_r * (1.08 + frac * 0.55 + band_val * 0.16 + snap.beat_pulse * 0.05);
            let color = if frac < 0.35 {
                hot_core
            } else if frac < 0.7 {
                gold
            } else {
                plasma_orange
            };
            let alpha = ((1.0 - frac * 0.75) * (0.42 + band_val * 0.38 + snap.beat_pulse * 0.22)).clamp(0.08, 0.92);
            let sw = (5.0 - frac * 2.6 + snap.beat_pulse * 2.5).max(1.5);

            let mut lens = PathBuilder::stroke(px(sw));
            let segs = 48_usize;
            for s in 0..=segs {
                let u = s as f32 / segs as f32; // 0..1 across left-to-right
                let a = if dir < 0.0 {
                    PI + u * PI // top arch
                } else {
                    u * PI // bottom arch
                };
                // Slight horizontal flare near the equator where it meets the accretion disk
                let eq_flare = (a.cos().abs()).powf(2.2) * (0.28 + frac * 0.25);
                let ripple = (a * 8.0 + snap.phase * 1.9 * dir).sin() * (1.5 + band_val * 5.0);
                let lx = a.cos() * (r_lens * (1.0 + eq_flare) + ripple);
                let ly = a.sin() * (r_lens * (0.94 + frac * 0.08) + ripple * 0.6);
                let (px_c, py_c) = project_disk(lx, ly);
                if s == 0 {
                    lens.move_to(point(px(px_c), px(py_c)));
                } else {
                    lens.line_to(point(px(px_c), px(py_c)));
                }
            }
            if let Ok(path) = lens.build() {
                window.paint_path(path, with_alpha(color, alpha));
            }
        }
    }

    // 4. Pitch-black Event Horizon (the Singularity shadow)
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

    // 5. Razor-sharp glowing Photon Ring right on the Event Horizon boundary
    for (dr, sw, col, al) in [
        (4.0_f32, 7.0_f32, plasma_orange, 0.28 + snap.beat_pulse * 0.22),
        (1.5_f32, 3.2_f32, gold, 0.65 + snap.beat_pulse * 0.25),
        (0.5_f32, 1.8_f32, hot_core, 0.88 + snap.beat_pulse * 0.12),
    ] {
        let mut pr = PathBuilder::stroke(px(sw));
        let segs = 72_usize;
        for s in 0..=segs {
            let a = (s as f32 / segs as f32) * 2.0 * PI;
            let b = snap.bars[(s * NUM_BANDS / segs) % NUM_BANDS];
            let r = event_r + dr + b * (3.0 + snap.bass * 4.0);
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

    // 6. Front half of the swirling accretion disk (sweeping IN FRONT of the black hole!)
    for ring_ix in 0..10_usize {
        let frac = ring_ix as f32 / 9.0;
        let band_val = snap.bars[(ring_ix * 4 + 2).min(NUM_BANDS - 1)];
        let rx = event_r * (1.28 + frac * 2.05 + band_val * 0.25);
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
        let alpha = ((1.0 - frac * 0.65) * (0.48 + band_val * 0.42 + snap.beat_pulse * 0.20)).clamp(0.10, 0.96);
        let stroke_w = (5.8 - frac * 2.8 + band_val * 3.5).max(1.6);

        let mut arc = PathBuilder::stroke(px(stroke_w));
        let segs = 44_usize;
        for s in 0..=segs {
            // Front half: 0 .. PI
            let a = (s as f32 / segs as f32) * PI;
            let wobble = (a * 5.0 + snap.phase * (3.0 - frac * 1.4)).sin() * (2.5 + band_val * 7.0);
            let lx = a.cos() * (rx + wobble);
            let ly = a.sin() * (ry + wobble * 0.35);
            let (px_c, py_c) = project_disk(lx, ly);
            if s == 0 {
                arc.move_to(point(px(px_c), px(py_c)));
            } else {
                arc.line_to(point(px(px_c), px(py_c)));
            }
        }
        if let Ok(path) = arc.build() {
            window.paint_path(path, with_alpha(color, alpha));
        }
    }

    // 7. Orbiting relativistic plasma sparks spiraling around the accretion disk
    for i in 0..90_usize {
        let frac = (i % 18) as f32 / 17.0;
        let speed = 1.65 - frac * 1.05; // Keplerian: inner orbits spin much faster!
        let a = (i as f32 * 0.71) + snap.phase * speed * (1.0 + snap.mid * 0.5);
        let band_val = snap.bars[i % NUM_BANDS];
        let rx = event_r * (1.22 + frac * 2.15 + band_val * 0.28);
        let ry = rx * disk_tilt_y;
        let lx = a.cos() * rx;
        let ly = a.sin() * ry;
        let is_front = a.sin() >= 0.0;
        let dist_2d = (lx * lx + ly * ly).sqrt();
        if !is_front && dist_2d < event_r * 1.02 {
            continue; // occluded behind event horizon!
        }
        let (px_c, py_c) = project_disk(lx, ly);
        // Relativistic Doppler beaming: approaching left side glows brighter!
        let doppler = (0.72 - 0.35 * a.cos()).clamp(0.35, 1.0);
        let pr = (1.6 + (1.0 - frac) * 2.2 + band_val * 2.4) * if is_front { 1.15 } else { 0.8 };
        let col = if frac < 0.3 {
            hot_core
        } else if frac < 0.65 {
            gold
        } else {
            plasma_orange
        };
        let al = (doppler * (0.45 + band_val * 0.55) * if is_front { 1.0 } else { 0.55 }).clamp(0.1, 0.96);
        window.paint_quad(
            fill(
                Bounds::new(point(px(px_c - pr), px(py_c - pr)), size(px(pr * 2.0), px(pr * 2.0))),
                with_alpha(col, al),
            )
            .corner_radii(px(pr)),
        );
    }
}

/// Endless self-similar Fractal Progression visualizer:
/// 14 logarithmically-zooming recursive fractal generations continuously expanding outward
/// from the singularity center while spawning new nested fractal stars & branching sub-fractals
/// driven by real-time FFT bands, bass/mid/treble energy, and beat kicks.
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
    let max_dim = (w * w + h * h).sqrt() * 0.62;

    // Continuous infinite zoom progression (0.0..1.0 repeating seamlessly across generations)
    let zoom_speed = 0.42;
    let continuous_gen = snap.phase * zoom_speed;
    let frac_zoom = continuous_gen.fract();
    let base_gen_idx = continuous_gen.floor() as i32;

    let generations = 14_usize;
    let symmetry = 6_usize; // hexagonal sacred-fractal symmetry (6-fold Koch/star)

    // Draw from deepest/smallest to largest so outer glowing layers sit crisply on top
    for g in 0..generations {
        // Logarithmic scale: each generation is 1.46x larger than the previous one
        let depth = g as f32 + frac_zoom; // 0.0 .. 14.0
        let norm_depth = depth / generations as f32; // 0 = newborn center, 1 = flying past edge
        let radius = 8.0 * 1.44_f32.powf(depth);
        if radius > max_dim * 1.35 {
            continue;
        }

        // Smooth fade-in at birth (center) and fade-out at screen edge
        let fade_in = (depth / 1.8).clamp(0.0, 1.0);
        let fade_out = ((max_dim * 1.25 - radius) / (max_dim * 0.45)).clamp(0.0, 1.0);
        let gen_alpha = fade_in * fade_out;
        if gen_alpha < 0.02 {
            continue;
        }

        // Persistent identity per fractal generation so colors stay locked to each layer as it zooms!
        let gen_id = (base_gen_idx - g as i32).rem_euclid(4) as u8;
        let band_ix = (((base_gen_idx - g as i32).rem_euclid(NUM_BANDS as i32)) as usize)
            .min(NUM_BANDS - 1);
        let band_energy = snap.bars[band_ix];
        let color = slot_color(gen_id, theme);

        // Alternate subtle rotation per generation + audio twist
        let dir = if (base_gen_idx - g as i32) % 2 == 0 {
            1.0_f32
        } else {
            -1.0_f32
        };
        let rot = snap.phase * 0.24 * dir + depth * 0.28 + snap.mid * 0.18 * dir;
        let pulse_r = radius * (1.0 + band_energy * 0.16 + snap.beat_pulse * 0.06);

        // 1. Main Koch-star / recursive fractal contour (2*symmetry vertices with fractal inward/outward spikes)
        let verts = symmetry * 2;
        let mut pts = Vec::with_capacity(verts + 1);
        let inner_ratio = 0.56 + 0.14 * (snap.phase * 0.7 + depth * 0.4).sin() + snap.bass * 0.08;
        for v in 0..=verts {
            let k = v % verts;
            let a = rot + (k as f32 / verts as f32) * 2.0 * PI;
            let r = if k % 2 == 0 {
                pulse_r
            } else {
                pulse_r * inner_ratio
            };
            pts.push(point(px(cx + a.cos() * r), px(cy + a.sin() * r)));
        }

        let stroke_w = (1.1 + norm_depth * 2.6 + band_energy * 2.0).clamp(1.0, 5.2);
        let mut pb = PathBuilder::stroke(px(stroke_w));
        for (ix, &pt) in pts.iter().enumerate() {
            if ix == 0 {
                pb.move_to(pt);
            } else {
                pb.line_to(pt);
            }
        }
        if let Ok(path) = pb.build() {
            window.paint_path(
                path,
                with_alpha(color, (gen_alpha * (0.45 + band_energy * 0.55)).clamp(0.04, 0.94)),
            );
        }

        // 2. Self-similar child sub-fractals recursively budding on each outer vertex!
        if radius > 28.0 && radius < max_dim * 0.95 {
            let sub_r = pulse_r * (0.24 + band_energy * 0.10 + snap.treble * 0.08);
            let sub_color = slot_color(gen_id + 1, theme);
            let sub_alpha = (gen_alpha * (0.34 + band_energy * 0.45)).clamp(0.03, 0.78);
            let sub_sw = (0.9 + norm_depth * 1.4).clamp(0.9, 2.6);

            for s in 0..symmetry {
                let a_v = rot + (s as f32 / symmetry as f32) * 2.0 * PI;
                let vx = cx + a_v.cos() * pulse_r;
                let vy = cy + a_v.sin() * pulse_r;

                // Mini self-similar hexagon/star at each vertex
                let mut sub_pb = PathBuilder::stroke(px(sub_sw));
                for j in 0..=symmetry {
                    let sa = -rot * 1.5 + (j as f32 / symmetry as f32) * 2.0 * PI;
                    let sp = point(px(vx + sa.cos() * sub_r), px(vy + sa.sin() * sub_r));
                    if j == 0 {
                        sub_pb.move_to(sp);
                    } else {
                        sub_pb.line_to(sp);
                    }
                }
                if let Ok(path) = sub_pb.build() {
                    window.paint_path(path, with_alpha(sub_color, sub_alpha));
                }

                // Glowing recursive node seed at each vertex
                let node_r = (2.0 + norm_depth * 2.8 + band_energy * 2.2).clamp(1.8, 7.0);
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(vx - node_r), px(vy - node_r)),
                            size(px(node_r * 2.0), px(node_r * 2.0)),
                        ),
                        with_alpha(theme.text_bright, (gen_alpha * (0.45 + snap.beat_pulse * 0.4)).clamp(0.05, 0.9)),
                    )
                    .corner_radii(px(node_r)),
                );
            }
        }
    }

    // 3. Radiant fractal origin seed pulsing at the center
    let seed_r = (5.0 + snap.bass * 9.0 + snap.beat_pulse * 7.0).clamp(4.0, 24.0);
    window.paint_quad(
        fill(
            Bounds::new(
                point(px(cx - seed_r * 2.0), px(cy - seed_r * 2.0)),
                size(px(seed_r * 4.0), px(seed_r * 4.0)),
            ),
            with_alpha(theme.accent_primary, 0.18 + snap.beat_pulse * 0.18),
        )
        .corner_radii(px(seed_r * 2.0)),
    );
    window.paint_quad(
        fill(
            Bounds::new(
                point(px(cx - seed_r), px(cy - seed_r)),
                size(px(seed_r * 2.0), px(seed_r * 2.0)),
            ),
            with_alpha(theme.text_bright, 0.85),
        )
        .corner_radii(px(seed_r)),
    );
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
                                            .child("1-7 Mode · ←/→ Cycle · Space Play/Pause · m Mute · v / Esc Close"),
                                    ),
                            )
                        }),
                )
            })
    }
}
