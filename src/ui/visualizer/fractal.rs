use super::{fast_cos, fast_log2, fast_sin, lerp_rgba, plasma_palette, with_alpha, VizRenderSnapshot};
use crate::audio_viz::NUM_BANDS;
use crate::viz_sims::{VizQuality, FRACTAL_EXTRA_H, FRACTAL_EXTRA_W};
use gpui::{fill, point, px, size, Bounds, Window};
use std::f32::consts::PI;

#[derive(Clone, Copy)]
pub(super) struct FractalParams {
    pub(super) formula: usize,
    pub(super) cx: f32,
    pub(super) cy: f32,
    pub(super) px: f32,
    pub(super) py: f32,
    pub(super) degree: usize,
}

impl FractalParams {
    pub(super) fn from_snapshot(snap: &VizRenderSnapshot) -> Self {
        let formula = (snap.track_seed % 5) as usize;
        let seed_phase = (((snap.track_seed >> 8) & 0xFF) as f32 / 255.0) * 2.0 * PI;
        let t = snap.phase;
        let bass = snap.bass;
        let mid = snap.mid;
        let pulse = snap.beat_pulse;

        match formula {
            // 0: Electric Julia — c(t) orbits the Mandelbrot main cardioid boundary
            // (Seahorse Valley -> Douady's Rabbit -> Dendrite Spirals) so it never goes blank.
            0 => {
                let a = t * 0.20 + seed_phase;
                let scale = 1.018 + bass * 0.032 + pulse * 0.022;
                let cx = (0.5 * fast_cos(a) - 0.25 * fast_cos(2.0 * a)) * scale;
                let cy = (0.5 * fast_sin(a) - 0.25 * fast_sin(2.0 * a)) * scale;
                Self {
                    formula,
                    cx,
                    cy,
                    px: 0.0,
                    py: 0.0,
                    degree: 2,
                }
            }
            // 1: Kaliset Fold — Pablo Andrioli inversion-fold sacred-circuitry fractal
            1 => {
                let a = t * 0.16 + seed_phase;
                let cx = 0.80 + 0.20 * fast_cos(a) + bass * 0.065 + pulse * 0.035;
                let cy = 0.78 + 0.20 * fast_sin(a * 0.87 + 0.7) + mid * 0.055;
                Self {
                    formula,
                    cx,
                    cy,
                    px: 0.0,
                    py: 0.0,
                    degree: 2,
                }
            }
            // 2: Burning Ship Julia — sharp crystalline spires & gothic fractal wings
            2 => {
                let a = t * 0.18 + seed_phase;
                let cx = -0.56 + 0.24 * fast_cos(a) - bass * 0.048 - pulse * 0.025;
                let cy = -0.50 + 0.24 * fast_sin(a * 0.83) + mid * 0.042;
                Self {
                    formula,
                    cx,
                    cy,
                    px: 0.0,
                    py: 0.0,
                    degree: 2,
                }
            }
            // 3: Phoenix Spiral — Ushiki feathered double-spiral fractal (z^2 + c + p * z_prev)
            3 => {
                let a = t * 0.17 + seed_phase;
                let cx = 0.5667 + 0.072 * fast_cos(a) + bass * 0.032;
                let cy = 0.060 * fast_sin(a * 1.13);
                let px = -0.50 + 0.085 * fast_sin(a * 0.71) + mid * 0.05;
                let py = 0.055 * fast_cos(a * 0.91) + pulse * 0.025;
                Self {
                    formula,
                    cx,
                    cy,
                    px,
                    py,
                    degree: 2,
                }
            }
            // 4: Newton Prism — complex-relaxed Newton-Raphson basin webs for z^k - 1 = 0
            _ => {
                let degree = 3 + ((snap.track_seed >> 24) % 3) as usize; // 3, 4, or 5-fold symmetry
                let a = t * 0.24 + seed_phase;
                let cx = 1.02 + 0.18 * fast_cos(a) + bass * 0.10 + pulse * 0.06;
                let cy = 0.18 * fast_sin(a * 0.89) + mid * 0.08;
                Self {
                    formula,
                    cx,
                    cy,
                    px: 0.0,
                    py: 0.0,
                    degree,
                }
            }
        }
    }
}

/// Evaluates one of the 5 real complex-plane fractals at `(zx0, zy0)`.
/// Zero `ln`/`exp`/`powf`/`sqrt` in the hot loop for locked 60 FPS even in dev builds.
/// Returns `(potential, orbit_trap, color_tint)` each normalized in `0.0..=1.0`.
#[inline]
pub(super) fn eval_fractal_sample(
    zx0: f32,
    zy0: f32,
    p: &FractalParams,
    max_iter: usize,
) -> (f32, f32, f32) {
    const BAILOUT: f32 = 16.0;
    let inv_max = 1.0 / max_iter as f32;

    match p.formula {
        // 0: Electric Julia (z -> z^2 + c)
        0 => {
            let mut zx = zx0;
            let mut zy = zy0;
            let mut min_r2 = 1e6_f32;
            let mut min_cross = 1e6_f32;
            let mut min_ring = 1e6_f32;
            let mut iter = 0_usize;
            let mut r2 = 0.0_f32;

            while iter < max_iter {
                let zx2 = zx * zx;
                let zy2 = zy * zy;
                r2 = zx2 + zy2;
                if r2 > BAILOUT {
                    break;
                }
                if r2 < min_r2 {
                    min_r2 = r2;
                }
                let cross = zx.abs().min(zy.abs());
                if cross < min_cross {
                    min_cross = cross;
                }
                let ring = (r2 - 0.85).abs();
                if ring < min_ring {
                    min_ring = ring;
                }
                zy = 2.0 * zx * zy + p.cy;
                zx = zx2 - zy2 + p.cx;
                iter += 1;
            }

            if iter < max_iter {
                let log_zn = (0.5 * fast_log2(r2)).max(0.01);
                let smooth = (iter as f32 + 1.0 - fast_log2(log_zn)).max(0.0);
                let nu = (smooth * inv_max).clamp(0.0, 1.0);
                // Crisp contrast curve: deep dark far exterior, blazing lacy tendrils near boundary
                let pot = (nu * nu * (2.2 - 1.2 * nu)).clamp(0.0, 1.0);
                let t_cross = 1.0 / (1.0 + min_cross * min_cross * 36.0);
                let t_ring = 1.0 / (1.0 + min_ring * min_ring * 24.0);
                let trap = ((t_cross * 0.62 + t_ring * 0.42) * (0.20 + 0.80 * pot)).clamp(0.0, 1.0);
                let tint = (nu * 1.55 + min_r2 * 0.18).fract();
                (pot, trap, tint)
            } else {
                let t_cross = 1.0 / (1.0 + min_cross * min_cross * 48.0);
                let t_core = 1.0 / (1.0 + min_r2 * 4.5);
                let vein = (t_cross * 0.68 + t_core * 0.48).clamp(0.0, 1.0);
                let pot = (vein * vein * 0.82).clamp(0.0, 1.0);
                let tint = (0.62 + vein * 0.38).fract();
                (pot, vein, tint)
            }
        }
        // 1: Kaliset Fold — clean 6-fold soft-clamped inversion cathedral (zero aliasing, deep OLED contrast)
        1 => {
            let mut zx = zx0 * 0.92;
            let mut zy = zy0 * 0.92;
            let folds = if max_iter > 16 { 7_usize } else { 6_usize };
            let mut min_ring = 1e6_f32;
            let mut min_axis = 1e6_f32;
            let mut min_r2 = 1e6_f32;

            for _ in 0..folds {
                // Soft-clamped inversion radius (0.22) prevents high-frequency aliasing noise on grid!
                let r2 = (zx * zx + zy * zy).max(0.22);
                let inv = 1.12 / r2;
                zx = zx.abs() * inv - p.cx;
                zy = zy.abs() * inv - p.cy;
                let nr2 = zx * zx + zy * zy;
                if nr2 < min_r2 {
                    min_r2 = nr2;
                }
                let ring = (nr2 - 0.72).abs();
                if ring < min_ring {
                    min_ring = ring;
                }
                let ax = zx.abs().min(zy.abs());
                if ax < min_axis {
                    min_axis = ax;
                }
            }

            let fil_ring = 1.0 / (1.0 + min_ring * min_ring * 32.0);
            let fil_axis = 1.0 / (1.0 + min_axis * min_axis * 42.0);
            let fil_core = 1.0 / (1.0 + min_r2 * 5.0);
            let raw = (fil_ring * 0.56 + fil_axis * 0.44 + fil_core * 0.25).clamp(0.0, 1.0);
            // High-contrast S-curve keeps spaces between cathedral arches deep OLED black
            let s = ((raw - 0.22) / 0.78).clamp(0.0, 1.0);
            let pot = (s * s * (3.0 - 2.0 * s)).clamp(0.0, 1.0);
            let trap = ((fil_axis * 0.65 + fil_ring * 0.50) * s).clamp(0.0, 1.0);
            let tint = (fil_ring * 0.55 + fil_core * 0.45 + min_axis * 0.35).fract();
            (pot, trap, tint)
        }
        // 2: Burning Ship Julia (z -> (|x| + i|y|)^2 + c)
        2 => {
            let mut zx = zx0;
            let mut zy = zy0;
            let mut min_r2 = 1e6_f32;
            let mut min_cross = 1e6_f32;
            let mut iter = 0_usize;
            let mut r2 = 0.0_f32;

            while iter < max_iter {
                let ax = zx.abs();
                let ay = zy.abs();
                let zx2 = ax * ax;
                let zy2 = ay * ay;
                r2 = zx2 + zy2;
                if r2 > BAILOUT {
                    break;
                }
                if r2 < min_r2 {
                    min_r2 = r2;
                }
                let cross = ax.min(ay);
                if cross < min_cross {
                    min_cross = cross;
                }
                zx = zx2 - zy2 + p.cx;
                zy = 2.0 * ax * ay + p.cy;
                iter += 1;
            }

            if iter < max_iter {
                let log_zn = (0.5 * fast_log2(r2)).max(0.01);
                let smooth = (iter as f32 + 1.0 - fast_log2(log_zn)).max(0.0);
                let nu = (smooth * inv_max).clamp(0.0, 1.0);
                let pot = (nu * nu * (2.2 - 1.2 * nu)).clamp(0.0, 1.0);
                let t_cross = 1.0 / (1.0 + min_cross * min_cross * 38.0);
                let t_core = 1.0 / (1.0 + min_r2 * 3.5);
                let trap = ((t_cross * 0.70 + t_core * 0.38) * (0.20 + 0.80 * pot)).clamp(0.0, 1.0);
                let tint = (nu * 1.48 + min_cross * 0.55).fract();
                (pot, trap, tint)
            } else {
                let t_cross = 1.0 / (1.0 + min_cross * min_cross * 46.0);
                let t_core = 1.0 / (1.0 + min_r2 * 4.2);
                let vein = (t_cross * 0.72 + t_core * 0.44).clamp(0.0, 1.0);
                let pot = (vein * vein * 0.80).clamp(0.0, 1.0);
                let tint = (0.55 + vein * 0.42).fract();
                (pot, vein, tint)
            }
        }
        // 3: Phoenix Spiral (z_{n+1} = z_n^2 + c + p * z_{n-1})
        3 => {
            let mut zx = zy0;
            let mut zy = zx0;
            let mut prev_x = 0.0_f32;
            let mut prev_y = 0.0_f32;
            let mut min_r2 = 1e6_f32;
            let mut min_cross = 1e6_f32;
            let mut iter = 0_usize;
            let mut r2 = 0.0_f32;

            while iter < max_iter {
                let zx2 = zx * zx;
                let zy2 = zy * zy;
                r2 = zx2 + zy2;
                if r2 > BAILOUT {
                    break;
                }
                if r2 < min_r2 {
                    min_r2 = r2;
                }
                let cross = zx.abs().min(zy.abs());
                if cross < min_cross {
                    min_cross = cross;
                }
                let nx = zx2 - zy2 + p.cx + p.px * prev_x - p.py * prev_y;
                let ny = 2.0 * zx * zy + p.cy + p.px * prev_y + p.py * prev_x;
                prev_x = zx;
                prev_y = zy;
                zx = nx;
                zy = ny;
                iter += 1;
            }

            if iter < max_iter {
                let log_zn = (0.5 * fast_log2(r2)).max(0.01);
                let smooth = (iter as f32 + 1.0 - fast_log2(log_zn)).max(0.0);
                let nu = (smooth * inv_max).clamp(0.0, 1.0);
                let pot = (nu * nu * (2.2 - 1.2 * nu)).clamp(0.0, 1.0);
                let t_cross = 1.0 / (1.0 + min_cross * min_cross * 36.0);
                let t_core = 1.0 / (1.0 + min_r2 * 3.8);
                let trap = ((t_cross * 0.66 + t_core * 0.44) * (0.20 + 0.80 * pot)).clamp(0.0, 1.0);
                let tint = (nu * 1.60 + min_r2 * 0.16).fract();
                (pot, trap, tint)
            } else {
                let t_cross = 1.0 / (1.0 + min_cross * min_cross * 48.0);
                let t_core = 1.0 / (1.0 + min_r2 * 4.5);
                let vein = (t_cross * 0.70 + t_core * 0.48).clamp(0.0, 1.0);
                let pot = (vein * vein * 0.82).clamp(0.0, 1.0);
                let tint = (0.48 + vein * 0.46).fract();
                (pot, vein, tint)
            }
        }
        // 4: Newton Prism — complex-relaxed Newton-Raphson for z^k - 1 = 0
        _ => {
            let mut zx = zx0;
            let mut zy = zy0;
            let deg = p.degree;
            let inv_deg = 1.0 / deg as f32;
            let mut iter = 0_usize;
            let mut step_energy = 0.0_f32;

            while iter < max_iter {
                let mut pr = zx;
                let mut pi = zy;
                for _ in 2..deg {
                    let nr = pr * zx - pi * zy;
                    let ni = pr * zy + pi * zx;
                    pr = nr;
                    pi = ni;
                }
                let zr = pr * zx - pi * zy;
                let zi = pr * zy + pi * zx;
                let inv_denom = inv_deg / (pr * pr + pi * pi).max(1e-5);
                let fr = zr - 1.0;
                let fi = zi;
                let qr = (fr * pr + fi * pi) * inv_denom;
                let qi = (fi * pr - fr * pi) * inv_denom;
                let dr = p.cx * qr - p.cy * qi;
                let di = p.cx * qi + p.cy * qr;
                zx -= dr;
                zy -= di;
                let d2 = dr * dr + di * di;
                step_energy += (d2 * 0.85).min(0.65);
                iter += 1;
                if d2 < 9.0e-4 {
                    break;
                }
            }

            let nu = (iter as f32 * inv_max).clamp(0.0, 1.0);
            // Only the intricate basin boundaries glow brightly; flat basins stay deep OLED dark
            let pot = (nu * nu * (2.2 - 1.2 * nu)).clamp(0.0, 1.0);
            let trap = ((step_energy * 0.24).clamp(0.0, 1.0) * pot).clamp(0.0, 1.0);
            let root_hue = (zy.atan2(zx) * (0.5 / PI) + 1.0).fract();
            let tint = (root_hue * 0.75 + nu * 0.45).fract();
            (pot, trap, tint)
        }
    }
}

/// Real-time Complex-Plane Fractal Visualizer (`7 · Fractal`):
/// Infinite seamless 2-octave fly-through dive into 5 song-adaptive mathematical fractals
/// (`Electric Julia`, `Kaliset Fold`, `Burning Ship`, `Phoenix Spiral`, `Newton Prism`)
/// with concave hyperspace perspective warp, fast zero-transcendental smooth escape potential,
/// crystalline orbit-trap filaments, traveling beat shockwaves, OLED dark culling, and
/// (in `Extra` quality) 144×81 dual-tone 3D Blinn-Phong relief + Fresnel + 3×3 neon bloom.
pub(super) fn paint_fractal(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    let theme = &snap.theme;
    let is_extra = snap.quality == VizQuality::Extra;
    let (cols, rows) = snap.quality.fractal_dims();
    let max_iter = if is_extra { 20_usize } else { 14_usize };

    let pad_x = (w * 0.018).clamp(8.0, 26.0);
    let pad_y = (h * 0.022).clamp(8.0, 22.0);
    let usable_w = (w - pad_x * 2.0).max(40.0);
    let usable_h = (h - pad_y * 2.0).max(40.0);
    let cell_w = (usable_w / cols as f32).max(2.0);
    let cell_h = (usable_h / rows as f32).max(2.0);
    let aspect = usable_w / usable_h;

    let t = snap.phase;
    let pulse = snap.beat_pulse;
    let params = FractalParams::from_snapshot(snap);
    let color_shift = (((snap.track_seed >> 16) & 0xFF) as f32 / 255.0) * 0.65;
    let seed_rot = ((snap.track_seed >> 32) & 0x3F) as f32 * 0.1;

    // Continuous infinite 2-octave forward dive:
    // Each fractal emerges from the vanishing point, rushes toward the camera, parts open as you
    // fly THROUGH its center, and sweeps completely off the viewport edges before recycling!
    const NUM_LAYERS: usize = 2;
    const SCALE_RATIO: f32 = 4.20;
    let dive_t = t * 0.20;
    let dive_frac = dive_t.fract();
    let base_layer = dive_t.floor() as i32;
    let base_zoom = match params.formula {
        1 => 0.23, // Kaliset Fold
        4 => 0.22, // Newton Prism
        _ => 0.24, // Julia / Burning Ship / Phoenix
    } * (1.0 + snap.bass * 0.08 + pulse * 0.06);

    struct DiveLayer {
        inv_zoom: f32,
        max_r_screen_sq: f32,
        cos_r: f32,
        sin_r: f32,
        weight: f32,
        hue_off: f32,
    }

    let mut layers = [
        DiveLayer { inv_zoom: 1.0, max_r_screen_sq: 0.0, cos_r: 1.0, sin_r: 0.0, weight: 0.0, hue_off: 0.0 },
        DiveLayer { inv_zoom: 1.0, max_r_screen_sq: 0.0, cos_r: 1.0, sin_r: 0.0, weight: 0.0, hue_off: 0.0 },
    ];
    for k in 0..NUM_LAYERS {
        let depth = k as f32 + dive_frac; // 0.0 .. 2.0 continuous
        let layer_id = base_layer - k as i32;
        let zoom = base_zoom * SCALE_RATIO.powf(depth);
        let fi = (depth / 0.45).clamp(0.0, 1.0);
        // Stay vivid as it sweeps off the screen; only finish fading at the very end
        let fo = ((NUM_LAYERS as f32 - depth) / 0.28).clamp(0.0, 1.0);
        let smooth_in = fi * fi * (3.0 - 2.0 * fi);
        let smooth_out = fo * fo * (3.0 - 2.0 * fo);
        // Atmospheric Z-depth cue: distant emerging layers start moodier, foreground layers blaze bright
        let depth_cue = 0.56 + (depth * 0.30).min(0.54);
        let weight = smooth_in * smooth_out * depth_cue;
        let rot = t * 0.10 + seed_rot + (layer_id as f32) * 0.48 + depth * 0.22;
        let max_r = zoom * 2.40;
        // Each object smoothly shifts its hue over its lifetime (+0.28/depth) AND each generation
        // starts at a strongly contrasting tone (+0.38 golden-ratio-like offset) so overlapping layers stay distinct!
        let hue_off = ((layer_id as f32) * 0.38 + depth * 0.24).rem_euclid(1.0);
        layers[k] = DiveLayer {
            inv_zoom: 1.0 / zoom,
            max_r_screen_sq: max_r * max_r,
            cos_r: fast_cos(rot),
            sin_r: fast_sin(rot),
            weight,
            hue_off,
        };
    }

    // Concave hyperspace perspective warp (pulls center into vanishing depth, curves outer arms)
    let warp_k = 0.22 + snap.bass * 0.18 + pulse * 0.12;

    // Physical traveling beat shockwave parameters (bends heightfield + 3D normals!)
    let wave_r = snap.plasma_wave_r;
    let wave_str = snap.plasma_wave_strength;
    let wave_active = wave_str > 0.02;
    let wave_band = 0.12_f32;
    let wave_min_r = (wave_r - wave_band).max(0.0);
    let wave_max_r = wave_r + wave_band;
    let wave_min_r2 = wave_min_r * wave_min_r;
    let wave_max_r2 = wave_max_r * wave_max_r;

    let inv_cols = 1.0 / (cols - 1) as f32;
    let inv_rows = 1.0 / (rows - 1) as f32;

    // Pass 1: Evaluate 2-octave flying fractal heightfield (pot), orbit-trap filaments (trap), and tint
    let mut pot_buf = [0.0_f32; FRACTAL_EXTRA_W * FRACTAL_EXTRA_H];
    let mut trap_buf = [0.0_f32; FRACTAL_EXTRA_W * FRACTAL_EXTRA_H];
    let mut tint_buf = [0.0_f32; FRACTAL_EXTRA_W * FRACTAL_EXTRA_H];

    for r in 0..rows {
        let ny = r as f32 * inv_rows;
        let dy0 = ny - 0.5;
        let dy0_sq = dy0 * dy0;
        let sy_raw = ny * 2.0 - 1.0;
        let sy_raw_sq = sy_raw * sy_raw;
        let row_off = r * cols;

        for c in 0..cols {
            let nx = c as f32 * inv_cols;
            let dx0 = nx - 0.5;
            let dist0_sq = dx0 * dx0 + dy0_sq;
            let sx_raw = (nx * 2.0 - 1.0) * aspect;

            // Concave hyperspace tunnel lens warp (zero sqrt!)
            let r_raw_sq = (sx_raw * sx_raw + sy_raw_sq).min(3.4);
            let lens_scale = 0.78 + warp_k * r_raw_sq;
            let sx = sx_raw * lens_scale;
            let sy = sy_raw * lens_scale;
            let r_screen_sq = sx * sx + sy * sy;

            let mut acc_pot = 0.0_f32;
            let mut acc_trap = 0.0_f32;
            let mut best_contrib = -1.0_f32;
            let mut dom_tint = 0.0_f32;

            for layer in &layers {
                if layer.weight < 0.02 || r_screen_sq > layer.max_r_screen_sq {
                    continue;
                }
                let lx = sx * layer.inv_zoom;
                let ly = sy * layer.inv_zoom;
                let r_c_sq = r_screen_sq * layer.inv_zoom * layer.inv_zoom;
                // Smooth squared outer-edge envelope (zero sqrt!)
                let edge_t = ((5.76 - r_c_sq) * 0.34).clamp(0.0, 1.0);
                let eff_w = layer.weight * edge_t * edge_t * (3.0 - 2.0 * edge_t);
                if eff_w < 0.02 {
                    continue;
                }

                let zx0 = lx * layer.cos_r - ly * layer.sin_r;
                let zy0 = lx * layer.sin_r + ly * layer.cos_r;
                let (l_pot, l_trap, l_tint) = eval_fractal_sample(zx0, zy0, &params, max_iter);

                let cp = l_pot * eff_w;
                let ct = l_trap * eff_w;
                // Peak-preserving overlap: layers intersect cleanly without washing into flat mush,
                // while the dominant ridge selects its own distinct lifetime hue!
                let hi = acc_pot.max(cp);
                let lo = acc_pot.min(cp);
                acc_pot = (hi + lo * 0.22).min(1.0);
                acc_trap = acc_trap.max(ct);
                let score = cp + ct * 0.45;
                if score > best_contrib {
                    best_contrib = score;
                    dom_tint = (l_tint * 0.52 + layer.hue_off).rem_euclid(1.0);
                }
            }

            // Radial + horizontal FFT band modulation (fast dist0_sq lookup)
            let band_x = snap.bars[(c * NUM_BANDS) / cols];
            let r_ix = ((dist0_sq * 2.0).clamp(0.0, 0.999) * NUM_BANDS as f32) as usize;
            let band = band_x * 0.35 + snap.bars[r_ix] * 0.65;

            // Physical traveling beat shockwave crest (only takes sqrt inside narrow wave ring)
            let shock = if wave_active && dist0_sq >= wave_min_r2 && dist0_sq <= wave_max_r2 {
                let dist0 = dist0_sq.sqrt();
                let d_norm = ((dist0 - wave_r).abs() / wave_band).clamp(0.0, 1.0);
                let env = (1.0 - d_norm) * (1.0 - d_norm);
                let ripple = fast_cos((dist0 - wave_r) * 30.0) * 0.5 + 0.5;
                env * (0.65 + 0.35 * ripple) * wave_str * 0.32
            } else {
                0.0
            };

            let vig = (1.0 - dist0_sq * 0.68).clamp(0.40, 1.0);
            let raw_pot = (acc_pot * (0.82 + band * 0.34 + pulse * 0.16)
                + acc_trap * (0.24 + snap.treble * 0.30)
                + shock)
                * vig;
            // Deep OLED contrast S-curve: crushes muddy mid-lows into dark voids, pops fractal ridges
            let s_in = ((raw_pot - 0.15) / 0.80).clamp(0.0, 1.0);
            let contrast_pot = s_in * s_in * (3.0 - 2.0 * s_in);
            let idx = row_off + c;
            pot_buf[idx] = (contrast_pot + shock * 0.45).clamp(0.0, 1.0);
            trap_buf[idx] = (acc_trap * (0.76 + snap.treble * 0.48 + pulse * 0.28) + shock * 0.90)
                .clamp(0.0, 1.0);
            tint_buf[idx] = dom_tint;
        }
    }

    // Raking Dual-Tone 3D Lighting (low-angle orbiting key casts dramatic shadow/highlight volume!)
    let key_a = t * 0.40;
    let (ks, kc) = key_a.sin_cos();
    let l1x = kc * 0.88;
    let l1y = ks * 0.88;
    let l1z = 0.475;
    let h1_len = (l1x * l1x + l1y * l1y + (l1z + 1.0) * (l1z + 1.0)).sqrt();
    let h1x = l1x / h1_len;
    let h1y = l1y / h1_len;
    let h1z = (l1z + 1.0) / h1_len;

    let rim_a = key_a + PI * 0.88;
    let (rs, rc) = rim_a.sin_cos();
    let l2x = rc * 0.92;
    let l2y = rs * 0.92;
    let l2z = 0.392;
    let h2_len = (l2x * l2x + l2y * l2y + (l2z + 1.0) * (l2z + 1.0)).sqrt();
    let h2x = l2x / h2_len;
    let h2y = l2y / h2_len;
    let h2z = (l2z + 1.0) / h2_len;

    let c_hot = theme.text_bright;
    let c_warm_spec = lerp_rgba(theme.accent_secondary, c_hot, 0.62);
    let c_cool_rim = lerp_rgba(theme.accent_info, theme.accent_connected, 0.45);
    let c_filament = lerp_rgba(
        theme.accent_secondary,
        theme.accent_command,
        (snap.treble * 0.60 + pulse * 0.40).clamp(0.0, 1.0),
    );
    let c_irid = lerp_rgba(theme.accent_primary, theme.accent_command, 0.58);

    // Pass 2: Seamless quad rasterization with aggressive OLED dark culling + dramatic 3D relief
    let quad_w = cell_w * 1.10;
    let quad_h = cell_h * 1.10;
    let half_qw = quad_w * 0.5;
    let half_qh = quad_h * 0.5;
    let bloom_rx = cell_w * 3.2;
    let bloom_ry = cell_h * 3.2;
    let cutoff = if is_extra { 0.11_f32 } else { 0.10_f32 };

    for r in 0..rows {
        let rm = r.saturating_sub(1);
        let rp = (r + 1).min(rows - 1);
        let row_off = r * cols;
        let row_m = rm * cols;
        let row_p = rp * cols;
        let cy = oy + pad_y + (r as f32 + 0.5) * cell_h;
        let bloom_row = is_extra && (r % 3 == 0);

        for c in 0..cols {
            let idx = row_off + c;
            let h_val = pot_buf[idx];
            let trap = trap_buf[idx];
            if h_val < cutoff && trap < 0.28 {
                continue;
            }

            let cm = c.saturating_sub(1);
            let cp = (c + 1).min(cols - 1);
            let gx = pot_buf[row_off + cp] - pot_buf[row_off + cm];
            let gy = pot_buf[row_p + c] - pot_buf[row_m + c];

            let pal_t = tint_buf[idx] * 0.78 + h_val * 0.34 + color_shift + t * 0.022;
            let mut color = plasma_palette(pal_t, theme);
            let mut spec1 = 0.0_f32;
            let mut ridge = 0.0_f32;

            // Cavity ambient occlusion: deep valleys stay darkly shadowed, crests catch full light
            let ao = (0.14 + h_val * 0.86).clamp(0.14, 1.0);

            if is_extra {
                // Steep 3D fractal heightfield surface normal for sculptural depth
                let snx = -gx * 11.5;
                let sny = -gy * 11.5;
                let inv_n = 1.0 / (snx * snx + sny * sny + 1.0).sqrt();
                let nx_n = snx * inv_n;
                let ny_n = sny * inv_n;
                let nz_n = inv_n;

                // Raking key light: deep shadow on back slopes, blazing highlights on front slopes
                let diff1 = (nx_n * l1x + ny_n * l1y + nz_n * l1z).clamp(0.0, 1.0);
                let diff1_punch = diff1 * (0.45 + 0.55 * diff1);
                let nh1 = (nx_n * h1x + ny_n * h1y + nz_n * h1z).clamp(0.0, 1.0);
                let nh1_2 = nh1 * nh1;
                let nh1_4 = nh1_2 * nh1_2;
                let nh1_8 = nh1_4 * nh1_4;
                spec1 = (nh1_8 * nh1_8) * (0.62 + 0.55 * h_val + pulse * 0.50);

                let diff2 = (nx_n * l2x + ny_n * l2y + nz_n * l2z).clamp(0.0, 1.0);
                let nh2 = (nx_n * h2x + ny_n * h2y + nz_n * h2z).clamp(0.0, 1.0);
                let nh2_2 = nh2 * nh2;
                let nh2_4 = nh2_2 * nh2_2;
                let spec2 = (nh2_4 * nh2_4) * (0.48 + 0.52 * h_val + snap.treble * 0.30);

                // Steep-wall Fresnel rim makes 3D fractal cliffs pop out from dark voids
                let fresnel =
                    ((1.0 - nz_n) * (0.45 + 0.55 * (diff1 + diff2).min(1.0))).clamp(0.0, 0.86);

                // Crisp glowing iso-potential contour lines along fractal escape walls
                let iso_phase = (h_val * 6.2 + t * 0.14).fract();
                let iso_dist = (iso_phase - 0.5).abs() * 2.0;
                let ridge_raw = (1.0 - (iso_dist * 6.5).min(1.0)).max(0.0);
                ridge = ridge_raw * ridge_raw * (0.34 + snap.treble * 0.60 + pulse * 0.40) * h_val;

                // Deep obsidian shadow floor (0.07) -> vivid sculpted lit faces (1.28)
                let shade = ((0.07 + 0.96 * diff1_punch + 0.28 * diff2) * ao).clamp(0.06, 1.28);
                color.r = (color.r * shade).clamp(0.0, 1.0);
                color.g = (color.g * shade).clamp(0.0, 1.0);
                color.b = (color.b * shade).clamp(0.0, 1.0);

                if fresnel > 0.08 {
                    color = lerp_rgba(color, c_irid, (fresnel * 0.58).clamp(0.0, 0.58));
                }
                if spec2 > 0.08 {
                    color = lerp_rgba(color, c_cool_rim, (spec2 * 0.78).clamp(0.0, 0.82));
                }
                if trap > 0.22 {
                    color = lerp_rgba(color, c_filament, ((trap - 0.22) * 0.88).clamp(0.0, 0.80));
                }
                if ridge > 0.05 {
                    color = lerp_rgba(color, c_filament, (ridge * 0.85).clamp(0.0, 0.90));
                }
                if spec1 > 0.08 {
                    color = lerp_rgba(color, c_warm_spec, (spec1 * 0.92).clamp(0.0, 0.96));
                }
                if spec1 > 0.45 || trap > 0.78 {
                    let hot = ((spec1 - 0.45) * 1.55 + (trap - 0.78) * 2.4).clamp(0.0, 0.88);
                    color = lerp_rgba(color, c_hot, hot);
                }
            } else {
                // Normal quality: ultra-fast directional 3D emboss (zero sqrt!) + cavity AO + hot crests
                let slope = (-gx * l1x - gy * l1y) * 4.4;
                let relief = (0.14 + h_val * 0.78 + slope).clamp(0.07, 1.32) * ao;
                color.r = (color.r * relief).clamp(0.0, 1.0);
                color.g = (color.g * relief).clamp(0.0, 1.0);
                color.b = (color.b * relief).clamp(0.0, 1.0);
                if slope > 0.22 {
                    color = lerp_rgba(color, c_warm_spec, ((slope - 0.22) * 0.85).clamp(0.0, 0.72));
                }
                if trap > 0.26 {
                    color = lerp_rgba(color, c_filament, ((trap - 0.26) * 0.90).clamp(0.0, 0.80));
                }
                if trap > 0.76 || slope > 0.65 {
                    let hot = ((trap - 0.76) * 2.3 + (slope - 0.65).max(0.0) * 1.2).clamp(0.0, 0.80);
                    color = lerp_rgba(color, c_hot, hot);
                }
            }

            let alpha = ((h_val - 0.06) * 0.96 + trap * 0.30 + ridge * 0.30 + spec1 * 0.28)
                .clamp(0.08, 0.98);
            let cx = ox + pad_x + (c as f32 + 0.5) * cell_w;

            window.paint_quad(fill(
                Bounds::new(
                    point(px(cx - half_qw), px(cy - half_qh)),
                    size(px(quad_w), px(quad_h)),
                ),
                with_alpha(color, alpha),
            ));

            // 3×3 strided soft neon bloom on blazing orbit-trap filaments & specular crests (Extra)
            if bloom_row && (c % 3 == 0) && (spec1 > 0.36 || ridge > 0.40 || trap > 0.74) {
                let bloom_str = (spec1 * 0.70 + ridge * 0.65 + (trap - 0.55).max(0.0) * 1.4)
                    .clamp(0.0, 1.0);
                let bloom_col =
                    lerp_rgba(c_filament, c_hot, (spec1 * 0.60 + trap * 0.30).clamp(0.0, 0.75));
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(cx - bloom_rx), px(cy - bloom_ry)),
                            size(px(bloom_rx * 2.0), px(bloom_ry * 2.0)),
                        ),
                        with_alpha(bloom_col, (0.05 + bloom_str * 0.13).clamp(0.04, 0.19)),
                    )
                    .corner_radii(px(bloom_rx.min(bloom_ry))),
                );
            }
        }
    }

    // Radiant vanishing-point portal core pulsing at the center where new fractal layers emerge
    let center_x = ox + w * 0.5;
    let center_y = oy + h * 0.5;
    let core_r = (5.0 + snap.bass * 8.0 + pulse * 6.5).clamp(4.5, 22.0);
    for (mul, col, al) in [
        (3.0_f32, theme.accent_secondary, 0.14 + pulse * 0.16),
        (1.5_f32, theme.accent_primary, 0.36 + pulse * 0.24),
        (0.65_f32, theme.text_bright, 0.88),
    ] {
        let rr = core_r * mul;
        window.paint_quad(
            fill(
                Bounds::new(
                    point(px(center_x - rr), px(center_y - rr)),
                    size(px(rr * 2.0), px(rr * 2.0)),
                ),
                with_alpha(col, al.clamp(0.0, 0.96)),
            )
            .corner_radii(px(rr)),
        );
    }
}
