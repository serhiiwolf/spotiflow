use super::{band_color, fast_cos, fast_sin, lerp_rgba, plasma_palette, with_alpha, VizRenderSnapshot};
use crate::audio_viz::NUM_BANDS;
use crate::viz_sims::{VizQuality, PLASMA_EXTRA_H, PLASMA_EXTRA_W, PLASMA_NORMAL_H, PLASMA_NORMAL_W};
use gpui::{fill, point, px, size, Bounds, Window};
use std::f32::consts::PI;

pub(super) fn paint_plasma(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    if snap.quality == VizQuality::Extra {
        paint_plasma_extra(ox, oy, w, h, snap, window);
        return;
    }

    let theme = &snap.theme;
    let cols = PLASMA_NORMAL_W;
    let rows = PLASMA_NORMAL_H;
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
    let s1 = (
        0.5 + (t * 0.65).cos() * (0.22 + snap.mid * 0.10),
        0.5 + (t * 0.50).sin() * (0.20 + snap.bass * 0.10),
    );
    let s2 = (
        0.5 - (t * 0.55).cos() * (0.24 + snap.treble * 0.08),
        0.5 - (t * 0.72).sin() * (0.18 + snap.mid * 0.10),
    );

    for r in 0..rows {
        let ny = r as f32 / (rows - 1) as f32;
        for c in 0..cols {
            let nx = c as f32 / (cols - 1) as f32;
            let band = snap.bars[(c * NUM_BANDS) / cols];
            let raw_wave =
                eval_plasma_formula(formula, nx, ny, t, freq_mul, arms, s1, s2, snap);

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

/// Evaluates one of the 5 song-adaptive Plasma interference formulas at normalized coords `(nx, ny)`.
#[inline]
fn eval_plasma_formula(
    formula: usize,
    nx: f32,
    ny: f32,
    t: f32,
    freq_mul: f32,
    arms: f32,
    s1: (f32, f32),
    s2: (f32, f32),
    snap: &VizRenderSnapshot,
) -> f32 {
    let dx = nx - 0.5;
    let dy = ny - 0.5;
    let dist = (dx * dx + dy * dy).sqrt();
    match formula {
        // 0: Concentric Wave Rings
        0 => {
            let v1 = fast_sin(nx * 7.4 * freq_mul + t * 1.15);
            let v2 = fast_cos(ny * 6.0 * freq_mul - t * 0.90);
            let v3 = fast_sin(
                (dist * 12.5 * freq_mul) - t * (1.85 + snap.bass * 1.45 + snap.treble * 0.85),
            );
            (v1 + v2 + v3) / 3.0
        }
        // 1: Spiral Vortex Plasma
        1 => {
            let ang = dy.atan2(dx);
            let v1 =
                fast_sin(ang * arms + dist * 13.0 * freq_mul - t * (2.0 + snap.bass * 1.4));
            let v2 = fast_cos(dist * 10.0 * freq_mul - t * 1.35 + snap.mid * 2.2);
            v1 * 0.62 + v2 * 0.38
        }
        // 2: Diamond / Kaleidoscope Grid
        2 => {
            let u = (nx + ny) * 8.5 * freq_mul;
            let v = (nx - ny) * 8.5 * freq_mul;
            let v1 = fast_sin(u + t * (1.2 + snap.mid)) * fast_cos(v - t * (1.0 + snap.treble));
            let v2 = fast_sin(dist * 14.0 - t * (1.9 + snap.bass * 1.6));
            v1 * 0.65 + v2 * 0.35
        }
        // 3: Twin-Source Ripple Interference
        3 => {
            let d1 = ((nx - s1.0).powi(2) + (ny - s1.1).powi(2)).sqrt();
            let d2 = ((nx - s2.0).powi(2) + (ny - s2.1).powi(2)).sqrt();
            let v1 = fast_sin(d1 * 16.0 * freq_mul - t * (2.2 + snap.bass * 1.5));
            let v2 = fast_sin(d2 * 16.0 * freq_mul - t * (1.8 + snap.treble * 1.2));
            (v1 + v2) * 0.5
        }
        // 4: Hyperbolic Warp Field
        _ => {
            let ang = dy.atan2(dx);
            let v1 = fast_sin((dx * dx - dy * dy) * 24.0 * freq_mul + t * (1.5 + snap.bass * 1.3));
            let v2 = fast_cos((2.0 * dx * dy) * 24.0 * freq_mul - t * (1.2 + snap.mid));
            let v3 = fast_sin(ang * 2.0 + dist * 9.0 - t * 1.6);
            (v1 + v2 + v3) / 3.0
        }
    }
}

/// Liquid-Chrome / OLED Neon Plasma Extra mode (`192×108`):
/// 2-level recursive Domain Warping (`q -> r`) + physical traveling beat shockwave ripple +
/// deep OLED S-curve contrast & dark trough culling + Dual-Tone 3D Blinn-Phong chrome lighting
/// (warm key + cool counter rim) + Fresnel iridescence + neon iso-contours + 2×2 strided bloom.
fn paint_plasma_extra(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    let theme = &snap.theme;
    let cols = PLASMA_EXTRA_W;
    let rows = PLASMA_EXTRA_H;
    let pad_x = (w * 0.018).clamp(8.0, 26.0);
    let pad_y = (h * 0.022).clamp(8.0, 22.0);
    let cell_w = ((w - pad_x * 2.0) / cols as f32).max(2.0);
    let cell_h = ((h - pad_y * 2.0) / rows as f32).max(2.0);
    let t = snap.phase;
    let pulse = snap.beat_pulse;

    // Song-adaptive DNA (same 5 formulas as Normal, enriched with recursive warp & 2nd octave)
    let formula = (snap.track_seed % 5) as usize;
    let freq_mul = 0.85 + (((snap.track_seed >> 8) & 0x3F) as f32 / 63.0) * 0.45;
    let color_shift = (((snap.track_seed >> 16) & 0xFF) as f32 / 255.0) * 0.45;
    let arms = 3.0 + ((snap.track_seed >> 24) % 4) as f32;

    let s1 = (
        0.5 + (t * 0.65).cos() * (0.22 + snap.mid * 0.10),
        0.5 + (t * 0.50).sin() * (0.20 + snap.bass * 0.10),
    );
    let s2 = (
        0.5 - (t * 0.55).cos() * (0.24 + snap.treble * 0.08),
        0.5 - (t * 0.72).sin() * (0.18 + snap.mid * 0.10),
    );

    // Physical traveling beat shockwave parameters (bends heightfield + 3D normals!)
    let wave_r = snap.plasma_wave_r;
    let wave_str = snap.plasma_wave_strength;
    let wave_active = wave_str > 0.02;
    let wave_band = 0.11_f32;
    let wave_min_r = (wave_r - wave_band).max(0.0);
    let wave_max_r = wave_r + wave_band;

    // Pass 1: Evaluate 2-level domain-warped liquid-chrome heightfield into contiguous buffer
    let warp1 = 0.042 + snap.bass * 0.036;
    let warp_amp = 0.036 + snap.bass * 0.044 + pulse * 0.024;
    let inv_cols = 1.0 / (cols - 1) as f32;
    let inv_rows = 1.0 / (rows - 1) as f32;
    let mut field = [0.0_f32; PLASMA_EXTRA_W * PLASMA_EXTRA_H];

    for r in 0..rows {
        let ny = r as f32 * inv_rows;
        let dy0 = ny - 0.5;
        let dy0_sq = dy0 * dy0;
        let row_off = r * cols;
        let sin_q1 = fast_sin(ny * 4.8 + t * 0.62);
        let sin_q2 = fast_sin(ny * 3.9 + t * 0.52);

        for c in 0..cols {
            let nx = c as f32 * inv_cols;
            let dx0 = nx - 0.5;
            let dist0 = (dx0 * dx0 + dy0_sq).sqrt();

            // Level-1 domain warp q(p)
            let qx = sin_q1 + fast_cos(nx * 3.4 - t * 0.48);
            let qy = fast_cos(nx * 4.6 - t * 0.56) + sin_q2;
            let px1 = nx + qx * warp1;
            let py1 = ny + qy * warp1;

            // Level-2 recursive domain warp r(p + q) -> silky liquid-mercury vortices
            let rx = fast_sin(py1 * 6.4 - t * 0.85) + fast_cos(px1 * 5.2 + t * 0.70);
            let ry = fast_cos(px1 * 6.0 + t * 0.76) - fast_sin(py1 * 5.6 - t * 0.66);
            let ux = nx + (qx * 0.52 + rx * 0.48) * warp_amp;
            let uy = ny + (qy * 0.52 + ry * 0.48) * warp_amp;

            let base_wave = eval_plasma_formula(formula, ux, uy, t, freq_mul, arms, s1, s2, snap);
            // 2nd harmonic micro-ripple octave for rich liquid-chrome specular detail
            let detail = fast_sin(ux * 15.0 * freq_mul - t * 1.40)
                * fast_cos(uy * 13.0 * freq_mul + t * 1.10);
            let wave_01 = ((base_wave * 0.80 + detail * 0.20) + 1.0) * 0.5;

            // Blend horizontal + radial FFT spectrum so kicks ripple outward from center
            let band_x = snap.bars[(c * NUM_BANDS) / cols];
            let r_ix = ((dist0 * 1.42).clamp(0.0, 0.999) * NUM_BANDS as f32) as usize;
            let band_r = snap.bars[r_ix];
            let band = band_x * 0.40 + band_r * 0.60;

            // Physical beat shockwave crest (modifies heightfield before normal calculation)
            let shock = if wave_active && dist0 >= wave_min_r && dist0 <= wave_max_r {
                let d_norm = ((dist0 - wave_r).abs() / wave_band).clamp(0.0, 1.0);
                let env = (1.0 - d_norm) * (1.0 - d_norm);
                let ripple = fast_cos((dist0 - wave_r) * 32.0) * 0.5 + 0.5;
                env * (0.65 + 0.35 * ripple) * wave_str * 0.34
            } else {
                0.0
            };

            let raw_h = (wave_01 * 0.64 + band * 0.32 + snap.bass * 0.08 + pulse * 0.10 + shock)
                .clamp(0.0, 1.0);

            // Deep OLED S-curve contrast + soft radial vignette so metallic crests glow on dark canvas
            let s_in = ((raw_h - 0.18) / 0.78).clamp(0.0, 1.0);
            let oled_h = s_in * s_in * (3.0 - 2.0 * s_in);
            let vig = (1.0 - (dist0 * 1.15).powf(2.4) * 0.42).clamp(0.32, 1.0);
            field[row_off + c] = (oled_h * vig + shock * 0.55).clamp(0.0, 1.0);
        }
    }

    // Dual-Tone 3D Chrome Lighting:
    // 1. Warm Key Light orbiting smoothly
    let key_a = t * 0.44;
    let (ks, kc) = key_a.sin_cos();
    let l1x = kc * 0.74;
    let l1y = ks * 0.74;
    let l1z = 0.672;
    let h1_len = (l1x * l1x + l1y * l1y + (l1z + 1.0) * (l1z + 1.0)).sqrt();
    let h1x = l1x / h1_len;
    let h1y = l1y / h1_len;
    let h1z = (l1z + 1.0) / h1_len;

    // 2. Cool Counter Rim Light on opposite side for two-tone liquid-chrome slopes
    let rim_a = key_a + PI * 0.88;
    let (rs, rc) = rim_a.sin_cos();
    let l2x = rc * 0.84;
    let l2y = rs * 0.84;
    let l2z = 0.542;
    let h2_len = (l2x * l2x + l2y * l2y + (l2z + 1.0) * (l2z + 1.0)).sqrt();
    let h2x = l2x / h2_len;
    let h2y = l2y / h2_len;
    let h2z = (l2z + 1.0) / h2_len;

    let c_hot = theme.text_bright;
    let c_warm_spec = lerp_rgba(theme.accent_secondary, c_hot, 0.55);
    let c_cool_rim = lerp_rgba(theme.accent_info, theme.accent_connected, 0.45);
    let c_neon = lerp_rgba(
        theme.accent_secondary,
        theme.accent_command,
        (snap.treble * 0.65 + pulse * 0.35).clamp(0.0, 1.0),
    );
    let c_irid = lerp_rgba(theme.accent_primary, theme.accent_command, 0.60);

    // Pass 2: Dual-Tone 3D chrome shading + neon iso-contours + dark trough culling + 3×3 bloom
    let quad_w = cell_w * 1.10;
    let quad_h = cell_h * 1.10;
    let half_qw = quad_w * 0.5;
    let half_qh = quad_h * 0.5;
    let bloom_rx = cell_w * 3.5;
    let bloom_ry = cell_h * 3.5;

    for r in 0..rows {
        let rm = r.saturating_sub(1);
        let rp = (r + 1).min(rows - 1);
        let row_off = r * cols;
        let row_m = rm * cols;
        let row_p = rp * cols;
        let cy = oy + pad_y + (r as f32 + 0.5) * cell_h;
        let bloom_row = r % 3 == 0;

        for c in 0..cols {
            let idx = row_off + c;
            let h_val = field[idx];
            // Dark OLED trough culling: deep valleys stay pure dark canvas (higher contrast & FPS!)
            if h_val < 0.085 {
                continue;
            }

            let cm = c.saturating_sub(1);
            let cp = (c + 1).min(cols - 1);

            // Spatial gradient -> crisp 3D liquid-chrome surface normal
            let gx = field[row_off + cp] - field[row_off + cm];
            let gy = field[row_p + c] - field[row_m + c];
            let snx = -gx * 7.2;
            let sny = -gy * 7.2;
            let inv_n = 1.0 / (snx * snx + sny * sny + 1.0).sqrt();
            let nx_n = snx * inv_n;
            let ny_n = sny * inv_n;
            let nz_n = inv_n;

            // Key light diffuse + sharp metallic specular (N·H1)^16
            let diff1 = (nx_n * l1x + ny_n * l1y + nz_n * l1z).clamp(0.0, 1.0);
            let nh1 = (nx_n * h1x + ny_n * h1y + nz_n * h1z).clamp(0.0, 1.0);
            let nh1_2 = nh1 * nh1;
            let nh1_4 = nh1_2 * nh1_2;
            let nh1_8 = nh1_4 * nh1_4;
            let spec1 = (nh1_8 * nh1_8) * (0.50 + 0.50 * h_val + pulse * 0.45);

            // Cool counter rim light diffuse + specular (N·H2)^8
            let diff2 = (nx_n * l2x + ny_n * l2y + nz_n * l2z).clamp(0.0, 1.0);
            let nh2 = (nx_n * h2x + ny_n * h2y + nz_n * h2z).clamp(0.0, 1.0);
            let nh2_2 = nh2 * nh2;
            let nh2_4 = nh2_2 * nh2_2;
            let spec2 = (nh2_4 * nh2_4) * (0.42 + 0.48 * h_val + snap.treble * 0.25);

            let fresnel = ((1.0 - nz_n) * (0.55 + 0.45 * (diff1 + diff2).min(1.0))).clamp(0.0, 0.78);

            // Crisp pulsing neon topographic iso-contour ridges
            let iso_phase = (h_val * 5.8 + t * 0.12).fract();
            let iso_dist = (iso_phase - 0.5).abs() * 2.0;
            let ridge_raw = (1.0 - (iso_dist * 6.0).min(1.0)).max(0.0);
            let ridge = ridge_raw * ridge_raw * (0.34 + snap.treble * 0.58 + pulse * 0.38) * h_val;

            // Smooth liquid-chrome base palette shifted by track DNA
            let pal_t = h_val * 0.80 + (c as f32 * inv_cols) * 0.16 + color_shift + t * 0.025;
            let mut color = plasma_palette(pal_t, theme);
            let shade = (0.20 + 0.72 * diff1 + 0.28 * diff2).clamp(0.16, 1.15);
            color.r = (color.r * shade).clamp(0.0, 1.0);
            color.g = (color.g * shade).clamp(0.0, 1.0);
            color.b = (color.b * shade).clamp(0.0, 1.0);

            if fresnel > 0.06 {
                color = lerp_rgba(color, c_irid, (fresnel * 0.52).clamp(0.0, 0.52));
            }
            if spec2 > 0.10 {
                color = lerp_rgba(color, c_cool_rim, (spec2 * 0.72).clamp(0.0, 0.78));
            }
            if ridge > 0.05 {
                color = lerp_rgba(color, c_neon, (ridge * 0.82).clamp(0.0, 0.88));
            }
            if spec1 > 0.10 {
                color = lerp_rgba(color, c_warm_spec, (spec1 * 0.88).clamp(0.0, 0.94));
            }
            if spec1 > 0.55 {
                color = lerp_rgba(color, c_hot, ((spec1 - 0.55) * 1.4).clamp(0.0, 0.80));
            }

            let alpha = ((h_val - 0.06) * 0.86 + ridge * 0.30 + spec1 * 0.28 + spec2 * 0.18)
                .clamp(0.08, 0.98);
            let cx = ox + pad_x + (c as f32 + 0.5) * cell_w;

            // Main high-density seamless axis-aligned quad (zero SDF corner overhead)
            window.paint_quad(fill(
                Bounds::new(point(px(cx - half_qw), px(cy - half_qh)), size(px(quad_w), px(quad_h))),
                with_alpha(color, alpha),
            ));

            // 3×3 strided soft neon bloom on hot ridges & metallic specular crests
            if bloom_row && (c % 3 == 0) && (spec1 > 0.34 || ridge > 0.38 || h_val > 0.86) {
                let bloom_str = (spec1 * 0.72 + ridge * 0.68 + (h_val - 0.78).max(0.0) * 1.5)
                    .clamp(0.0, 1.0);
                let bloom_col = lerp_rgba(c_neon, c_hot, (spec1 * 0.65).clamp(0.0, 0.72));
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
}
