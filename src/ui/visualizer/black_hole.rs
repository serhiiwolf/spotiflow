use super::{fast_cos, fast_log2, fast_sin, lerp_rgba, with_alpha, VizRenderSnapshot};
use crate::audio_viz::NUM_BANDS;
use crate::viz_sims::VizQuality;
use gpui::{fill, point, px, size, Bounds, PathBuilder, Rgba, Window};
use std::f32::consts::PI;

/// turbulent accretion disk with true front-over-shadow occlusion, gravitationally bent
/// upper/lower lensing arches, asymmetric relativistic Doppler beaming, blazing photon ring,
/// bipolar astrophysical jets, traveling beat gravitational shockwaves, and 5 song-adaptive
/// regimes (`Gargantua`, `Quasar Jet`, `Kerr Spin`, `Tidal Surge`, `Void Corona`).
/// Supports both `Normal` (`128×72`) and `Extra` (`192×108` + micro-filaments + 3×3 bloom).
pub(super) fn paint_black_hole(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    snap: &VizRenderSnapshot,
    window: &mut Window,
) {
    let theme = &snap.theme;
    let is_extra = snap.quality == VizQuality::Extra;
    let (cols, rows) = snap.quality.black_hole_dims();

    let pad_x = (w * 0.018).clamp(8.0, 26.0);
    let pad_y = (h * 0.022).clamp(8.0, 22.0);
    let usable_w = (w - pad_x * 2.0).max(40.0);
    let usable_h = (h - pad_y * 2.0).max(40.0);
    let cell_w = (usable_w / cols as f32).max(2.0);
    let cell_h = (usable_h / rows as f32).max(2.0);
    let cx = ox + w * 0.5;
    let cy = oy + h * 0.5;
    let half_h = (usable_h * 0.5).max(20.0);
    let inv_half_h = 1.0 / half_h;

    let t = snap.phase;
    let bass = snap.bass;
    let mid = snap.mid;
    let treble = snap.treble;
    let pulse = snap.beat_pulse;

    // 5 song-adaptive astrophysical regimes + subtle per-track DNA offsets
    let regime = (snap.track_seed % 5) as usize;
    let seed_tilt = (((snap.track_seed >> 8) & 0x1F) as f32 / 31.0 - 0.5) * 0.045;
    let seed_rot = (((snap.track_seed >> 16) & 0x1F) as f32 / 31.0 - 0.5) * 0.09;

    let (base_tilt, base_rot, doppler_str, jet_base, spiral_arms, spin_speed, lens_gain) =
        match regime {
            // 0: Gargantua — classic Interstellar warm golden-amber arches & blazing front band
            0 => (0.23_f32, -0.15_f32, 0.58_f32, 0.06_f32, 3.0_f32, 1.15_f32, 1.08_f32),
            // 1: Quasar Jet — intense relativistic bipolar jets + high-energy accretion disk
            1 => (0.20_f32, -0.22_f32, 0.52_f32, 0.88_f32, 4.0_f32, 1.38_f32, 0.94_f32),
            // 2: Kerr Spin — extreme frame-dragging Doppler asymmetry & fast tight filaments
            2 => (0.26_f32, 0.14_f32, 0.82_f32, 0.20_f32, 5.0_f32, 1.68_f32, 1.14_f32),
            // 3: Tidal Surge — dramatic 2-arm tidal disruption spiral + strong radial FFT waves
            3 => (0.24_f32, -0.09_f32, 0.62_f32, 0.16_f32, 2.0_f32, 1.25_f32, 1.02_f32),
            // 4: Void Corona — shimmering outer Einstein halo + multi-arm corona
            _ => (0.29_f32, 0.07_f32, 0.48_f32, 0.32_f32, 6.0_f32, 0.96_f32, 1.24_f32),
        };

    let disk_tilt = (base_tilt + seed_tilt + fast_sin(t * 0.09) * 0.015).clamp(0.16, 0.34);
    let inv_disk_tilt = 1.0 / disk_tilt;
    let disk_rot = base_rot + seed_rot + fast_sin(t * 0.11) * 0.04;
    let (sin_r, cos_r) = disk_rot.sin_cos();

    // Event horizon shadow radius in aspect-normalized space (sy in -1..1)
    let rs = 0.40 + bass * 0.052 + pulse * 0.038;
    let inv_rs = 1.0 / rs;
    let event_r_px = rs * half_h;
    let r_in = rs * 1.10;
    let inv_r_in = 1.0 / r_in;
    let r_out = rs * (3.85 + bass * 0.48 + pulse * 0.22);
    let inv_disk_span = 1.0 / (r_out - r_in).max(0.01);

    // Theme-aware relativistic blackbody + Doppler blueshift palette
    let c_hot = theme.text_bright;
    let c_gold = theme.accent_secondary;
    let c_orange = theme.accent_command;
    let c_deep = lerp_rgba(
        theme.accent_liked,
        Rgba {
            r: 0.46,
            g: 0.07,
            b: 0.04,
            a: 1.0,
        },
        0.42,
    );
    let c_blue = if regime == 4 {
        lerp_rgba(theme.accent_connected, theme.accent_info, 0.55)
    } else {
        lerp_rgba(theme.accent_info, theme.accent_primary, 0.35)
    };
    let c_jet = lerp_rgba(c_blue, c_hot, 0.42);
    let c_shock = lerp_rgba(c_blue, c_gold, 0.35);

    // 1. Gravitationally Lensed Deep-Space Starfield (Einstein deflection + ghost arcs!)
    let einstein_r = event_r_px * 1.16;
    let einstein_r2 = einstein_r * einstein_r;
    let star_count = if is_extra { 108_usize } else { 76_usize };
    for i in 0..star_count {
        let seed_a = i as f32 * 2.399_963;
        let base_dist = 0.16 + ((i * 29 + 13) % 100) as f32 * 0.0086;
        let a = seed_a + t * 0.011 * if i % 2 == 0 { 1.0 } else { -0.65 };
        let ux = a.cos() * w * 0.54 * base_dist;
        let uy = a.sin() * h * 0.54 * base_dist;
        let d0 = (ux * ux + uy * uy).sqrt().max(1.0);
        // True Schwarzschild point-mass Einstein deflection: d_app = 0.5 * (d0 + sqrt(d0^2 + 4*rE^2))
        let d_app = 0.5 * (d0 + (d0 * d0 + 4.0 * einstein_r2).sqrt());
        if d_app < event_r_px * 1.05 {
            continue;
        }
        let scale = d_app / d0;
        let sx = cx + ux * scale;
        let sy = cy + uy * scale;
        if sx < ox || sx > ox + w || sy < oy || sy > oy + h {
            continue;
        }
        // Gravitational magnification brightens stars near the Einstein ring
        let mag = (1.0 + (einstein_r / d_app).powi(3) * 0.95).min(2.2);
        let twinkle = (0.26 + 0.42 * (fast_sin(t * 2.1 + i as f32 * 1.7) * 0.5 + 0.5)
            + treble * 0.22)
            * (0.65 + 0.35 * mag.min(1.5));
        let sr = (0.95 + (i % 3) as f32 * 0.50) * (0.85 + 0.25 * mag.min(1.8));
        let star_col = if i % 7 == 0 {
            c_blue
        } else if i % 11 == 0 {
            c_gold
        } else {
            c_hot
        };
        window.paint_quad(
            fill(
                Bounds::new(point(px(sx - sr), px(sy - sr)), size(px(sr * 2.0), px(sr * 2.0))),
                with_alpha(star_col, twinkle.clamp(0.10, 0.92)),
            )
            .corner_radii(px(sr)),
        );

        // Tangential Einstein-ring stretch micro-dots for stars passing close to the horizon
        if d_app < einstein_r * 1.65 {
            let inv_d = 1.0 / d_app;
            let tx_v = -uy * scale * inv_d * (sr * 2.2);
            let ty_v = ux * scale * inv_d * (sr * 2.2);
            let arc_r = sr * 0.72;
            let arc_al = (twinkle * 0.48).clamp(0.06, 0.55);
            for dir in [-1.0_f32, 1.0_f32] {
                let ax = sx + tx_v * dir;
                let ay = sy + ty_v * dir;
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(ax - arc_r), px(ay - arc_r)),
                            size(px(arc_r * 2.0), px(arc_r * 2.0)),
                        ),
                        with_alpha(star_col, arc_al),
                    )
                    .corner_radii(px(arc_r)),
                );
            }
        }
    }

    // 1b. Pitch-black Event Horizon Shadow Disc (occludes background glow; front disk draws over it!)
    let shadow_r = event_r_px * 0.995;
    window.paint_quad(
        fill(
            Bounds::new(
                point(px(cx - shadow_r), px(cy - shadow_r)),
                size(px(shadow_r * 2.0), px(shadow_r * 2.0)),
            ),
            Rgba {
                r: 0.012,
                g: 0.012,
                b: 0.018,
                a: 1.0,
            },
        )
        .corner_radii(px(shadow_r)),
    );

    // Traveling physical beat gravitational shockwave expanding from the event horizon
    let wave_str = snap.plasma_wave_strength;
    let wave_active = wave_str > 0.02;
    let wave_r_sc = rs * 1.02 + snap.plasma_wave_r * 1.80;
    let wave_band = 0.19_f32;
    let wave_min_r = (wave_r_sc - wave_band).max(rs * 0.98);
    let wave_max_r = wave_r_sc + wave_band;

    let jet_power = (jet_base + bass * 0.48 + pulse * 0.52).clamp(0.0, 1.40);
    let jets_enabled = jet_power > 0.14;

    // 2. Single-Pass Volumetric Relativistic Grid (Accretion Disk + Bent Lensing Arches + Jets + Photon Ring)
    // Exact integer-snapped cell bounds prevent alpha-overlap crosshatch seams while keeping zero gaps!
    let bloom_rx = cell_w * 4.2;
    let bloom_ry = cell_h * 4.2;
    let cutoff = 0.016_f32;

    let swirl_t1 = t * spin_speed * 2.05;
    let swirl_t2 = t * spin_speed * 3.25;
    let swirl_t3 = t * spin_speed * 4.40;
    let shear_mul = 6.0 + spiral_arms * 0.75;

    for r in 0..rows {
        let y0 = (oy + pad_y + r as f32 * cell_h).floor();
        let y1 = (oy + pad_y + (r + 1) as f32 * cell_h).floor().max(y0 + 1.0);
        let qh = y1 - y0;
        let py_c = y0 + qh * 0.5;
        let sy = (py_c - cy) * inv_half_h;
        let bloom_row = is_extra && (r % 3 == 0);

        for c in 0..cols {
            let x0 = (ox + pad_x + c as f32 * cell_w).floor();
            let x1 = (ox + pad_x + (c + 1) as f32 * cell_w).floor().max(x0 + 1.0);
            let qw = x1 - x0;
            let px_c = x0 + qw * 0.5;
            let sx = (px_c - cx) * inv_half_h;

            // Rotate into black hole frame: x = equatorial axis, y = polar spin axis
            let x = sx * cos_r + sy * sin_r;
            let y = -sx * sin_r + sy * cos_r;
            let r2 = x * x + y * y;
            let r_sc = r2.sqrt().max(1e-4);

            // Physical beat gravitational shockwave ripple (outside the event horizon)
            let shock = if wave_active && r_sc >= wave_min_r && r_sc <= wave_max_r {
                let d_norm = ((r_sc - wave_r_sc).abs() / wave_band).clamp(0.0, 1.0);
                let env = (1.0 - d_norm) * (1.0 - d_norm);
                let ripple = fast_cos((r_sc - wave_r_sc) * 28.0) * 0.5 + 0.5;
                env * (0.62 + 0.38 * ripple) * wave_str * 0.42
            } else {
                0.0
            };

            let mut lum = 0.0_f32;
            let mut temp = 0.0_f32;
            let mut blue_shift = 0.0_f32;

            // --- A. Equatorial Accretion Disk (Front passes OVER the black hole shadow!) ---
            let ey = y * inv_disk_tilt;
            let r_disk = (x * x + ey * ey).sqrt();
            let in_disk_bounds = r_disk >= r_in * 0.84 && r_disk <= r_out;
            // Front half (y >= -0.02*rs) is always visible; back half is occulted inside shadow
            let is_front = y >= -rs * 0.025;
            if in_disk_bounds && (is_front || r_sc >= rs * 0.99) {
                let u = ((r_disk - r_in) * inv_disk_span).clamp(0.0, 1.0);
                let in_ramp = ((r_disk - r_in * 0.84) / (r_in * 0.24)).clamp(0.0, 1.0);
                let out_fade = (1.0 - u) * (1.0 - u);
                let radial_env = in_ramp * out_fade * (0.36 + 1.05 / (1.0 + u * u * 7.2));

                // Smooth front-horizon edge where the front disk slices across the shadow
                let front_mask = if r_sc < rs * 1.02 {
                    ((y + rs * 0.025) / (rs * 0.065)).clamp(0.0, 1.0)
                } else {
                    1.0
                };

                let phi = ey.atan2(x);
                let log_r = fast_log2((r_disk * inv_r_in).max(0.5));
                let shear = log_r * shear_mul;
                let f1 = fast_sin(phi * spiral_arms - shear + swirl_t1) * 0.5 + 0.5;
                let f2 = fast_cos(
                    phi * (spiral_arms * 2.0 + 1.0) - shear * 1.48 + swirl_t2 + f1 * 1.65,
                ) * 0.5
                    + 0.5;
                let ring_mod = fast_sin(u * 20.0 - t * 2.2 + f1 * 1.1) * 0.5 + 0.5;
                let mut turb = 0.24 + 0.76 * (f1 * 0.46 + f2 * 0.34 + ring_mod * 0.20);
                if is_extra {
                    let f3 = fast_sin(phi * 11.0 - shear * 2.25 + swirl_t3) * 0.5 + 0.5;
                    turb = turb * 0.80 + f3 * 0.28;
                }

                // FFT frequency ring coupling
                let band_ix = ((u * 0.92).clamp(0.0, 0.999) * NUM_BANDS as f32) as usize;
                let band_val = snap.bars[band_ix];
                let audio_boost = 0.78 + band_val * 0.55 + bass * 0.16 + pulse * 0.18;

                // Relativistic Doppler beaming: approaching left side blazes bright & blueshifted
                let doppler_x = (-x / (r_disk + 0.08)).clamp(-1.0, 1.0);
                let doppler = (1.0 + doppler_x * doppler_str).clamp(0.28, 1.88);

                let d_lum = radial_env * turb * audio_boost * doppler * front_mask;
                if d_lum > 0.01 {
                    lum += d_lum;
                    let d_temp =
                        ((1.0 - u * 0.78) * 0.62 + d_lum * 0.38 + doppler_x * 0.18).clamp(0.0, 1.0);
                    temp = temp.max(d_temp);
                    if doppler_x > 0.18 {
                        blue_shift =
                            blue_shift.max(((doppler_x - 0.18) * doppler_str * d_lum * 0.72).clamp(0.0, 0.65));
                    }
                }
            }

            // --- B. Gravitationally Bent Upper & Lower Lensing Arches + Photon Ring ---
            if r_sc >= rs * 0.96 {
                let dr = ((r_sc - rs) * inv_rs).max(0.0);
                let inv_r_sc = 1.0 / r_sc;
                let top_factor = (-y * inv_r_sc).clamp(0.0, 1.0);
                let bot_factor = (y * inv_r_sc).clamp(0.0, 1.0);
                // Upper arch is broad and dramatic; lower arch is tighter underneath (Interstellar Gargantua)
                let arch_thick = 0.40 + top_factor * 0.74 + bot_factor * 0.26;
                let edge_ramp = ((r_sc - rs * 0.96) / (rs * 0.065)).clamp(0.0, 1.0);

                let ang = y.atan2(x);
                let ang_ix =
                    (((ang + PI) * (0.5 / PI)).clamp(0.0, 0.999) * NUM_BANDS as f32) as usize;
                let lens_band = snap.bars[ang_ix];

                if dr < arch_thick {
                    let u_lens = (dr / arch_thick).clamp(0.0, 1.0);
                    let lens_env = edge_ramp
                        * (1.0 - u_lens)
                        * (1.0 - u_lens)
                        * (0.28 + 0.85 / (1.0 + u_lens * u_lens * 8.5))
                        * lens_gain;

                    let l_f1 =
                        fast_sin(ang * spiral_arms - dr * 8.5 + swirl_t1 * 0.95) * 0.5 + 0.5;
                    let l_f2 = fast_cos(
                        ang * (spiral_arms * 2.0) + dr * 13.0 - swirl_t2 * 0.88 + l_f1 * 1.4,
                    ) * 0.5
                        + 0.5;
                    let l_turb = 0.30 + 0.70 * (l_f1 * 0.56 + l_f2 * 0.44);
                    let l_doppler_x = -x * inv_r_sc;
                    let l_doppler = (1.0 + l_doppler_x * doppler_str * 0.82).clamp(0.34, 1.72);
                    let arch_weight = 0.56 + top_factor * 0.52 + bot_factor * 0.28;

                    let l_lum = lens_env
                        * l_turb
                        * l_doppler
                        * arch_weight
                        * (0.76 + lens_band * 0.48 + pulse * 0.22);
                    lum += l_lum * 0.92;
                    let l_temp =
                        ((1.0 - u_lens * 0.72) * 0.66 + l_lum * 0.34 + l_doppler_x * 0.14)
                            .clamp(0.0, 1.0);
                    temp = temp.max(l_temp);
                    if l_doppler_x > 0.20 {
                        blue_shift = blue_shift.max(
                            ((l_doppler_x - 0.20) * doppler_str * l_lum * 0.55).clamp(0.0, 0.55),
                        );
                    }
                }

                // Razor-hot Photon Sphere Ring hugging the event horizon
                let pr_d = (r_sc - rs * 1.028) * inv_rs * 18.5;
                let pr_lum = (1.0 / (1.0 + pr_d * pr_d))
                    * edge_ramp
                    * (0.95 + lens_band * 0.52 + bass * 0.22 + pulse * 0.48);
                if pr_lum > 0.05 {
                    lum += pr_lum;
                    temp = temp.max((0.76 + pr_lum * 0.24).clamp(0.0, 1.0));
                }

                // Secondary harmonic Einstein corona ring in Void Corona regime
                if regime == 4 {
                    let e2_d = (r_sc - rs * (1.68 + bass * 0.14)) * inv_rs * 11.0;
                    let e2_lum = (1.0 / (1.0 + e2_d * e2_d))
                        * (0.34 + lens_band * 0.38 + treble * 0.24);
                    if e2_lum > 0.04 {
                        lum += e2_lum * 0.72;
                        blue_shift = blue_shift.max((e2_lum * 0.95).clamp(0.0, 0.82));
                    }
                }
            }

            // --- C. Relativistic Bipolar Astrophysical Jets ---
            let mut jet_lum = 0.0_f32;
            if jets_enabled && y.abs() > rs * 0.92 {
                let z = (y.abs() - rs * 0.92).max(0.0);
                let beam_w = rs * (0.085 + z * 0.21);
                let x_norm = x.abs() / beam_w;
                if x_norm < 3.2 {
                    let edge_soft = (1.0 - x_norm / 3.2).max(0.0);
                    let core = (1.0 / (1.0 + x_norm * x_norm * 2.4)) * edge_soft * edge_soft;
                    let z_fade = 1.0 / (1.0 + z * z * 1.65);
                    let helix = fast_sin(z * 16.0 - t * 6.8 + x * 7.0) * 0.5 + 0.5;
                    let knots = fast_cos(z * 26.0 - t * 9.6) * 0.5 + 0.5;
                    jet_lum = core
                        * z_fade
                        * (0.44 + 0.36 * helix + 0.20 * knots * (0.45 + treble * 0.85))
                        * jet_power;
                    lum += jet_lum * 0.88;
                    temp = temp.max((0.55 + jet_lum * 0.45).clamp(0.0, 1.0));
                }
            }

            // --- D. Traveling Gravitational Shockwave Crest ---
            if shock > 0.015 {
                lum += shock * 0.82;
                temp = temp.max((0.45 + shock * 0.65).clamp(0.0, 1.0));
            }

            // Aggressive OLED dark-space culling: deep space & event horizon shadow stay pure void!
            if lum < cutoff {
                continue;
            }

            // Smooth outer edge feathering so plasma dissolves cleanly into deep space (zero blocky rim)
            let edge_fade = ((lum - cutoff) / 0.14).clamp(0.0, 1.0);
            let smooth_fade = edge_fade * edge_fade * (3.0 - 2.0 * edge_fade);

            // Soft HDR tone-map so blazing core saturates smoothly to white-hot without harsh clipping
            let hdr_lum = (lum / (0.58 + lum)).clamp(0.0, 1.0);
            let t_col = (temp * 0.76 + hdr_lum * 0.34).clamp(0.0, 1.0);

            // Relativistic Blackbody Color Ramp: deep crimson -> plasma orange -> gold -> incandescent white
            let mut color = if t_col < 0.34 {
                lerp_rgba(c_deep, c_orange, t_col / 0.34)
            } else if t_col < 0.72 {
                lerp_rgba(c_orange, c_gold, (t_col - 0.34) / 0.38)
            } else {
                lerp_rgba(c_gold, c_hot, (t_col - 0.72) / 0.28)
            };

            if blue_shift > 0.04 {
                color = lerp_rgba(color, c_blue, blue_shift.clamp(0.0, 0.75));
            }
            if jet_lum > 0.08 {
                color = lerp_rgba(color, c_jet, (jet_lum * 0.88).clamp(0.0, 0.88));
            }
            if shock > 0.06 {
                color = lerp_rgba(color, c_shock, (shock * 0.90).clamp(0.0, 0.65));
            }
            if hdr_lum > 0.78 {
                color = lerp_rgba(color, c_hot, ((hdr_lum - 0.78) * 3.6).clamp(0.0, 0.88));
            }

            let alpha = (hdr_lum * smooth_fade * 1.16).clamp(0.0, 0.98);
            if alpha < 0.012 {
                continue;
            }
            window.paint_quad(fill(
                Bounds::new(point(px(x0), px(y0)), size(px(qw), px(qh))),
                with_alpha(color, alpha),
            ));

            // 3×3 strided soft relativistic bloom on blazing Doppler core, photon ring & jet knots (Extra)
            if bloom_row && (c % 3 == 0) && hdr_lum > 0.68 {
                let bloom_str = ((hdr_lum - 0.64) * 2.8).clamp(0.0, 1.0);
                let bloom_col = lerp_rgba(color, c_hot, 0.40);
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(px_c - bloom_rx), px(py_c - bloom_ry)),
                            size(px(bloom_rx * 2.0), px(bloom_ry * 2.0)),
                        ),
                        with_alpha(bloom_col, (0.04 + bloom_str * 0.14).clamp(0.04, 0.20)),
                    )
                    .corner_radii(px(bloom_rx.min(bloom_ry))),
                );
            }
        }
    }

    // 2b. Razor-crisp Photon Sphere Rim Accent (eliminates any pixel stair-step on the event horizon!)
    {
        let mut pr_outer = PathBuilder::stroke(px(5.0 + pulse * 2.4));
        let mut pr_inner = PathBuilder::stroke(px(2.0 + pulse * 0.9));
        let segs = 64_usize;
        for s in 0..=segs {
            let a = (s as f32 / segs as f32) * 2.0 * PI;
            let b = snap.bars[(s * NUM_BANDS / segs) % NUM_BANDS];
            let r_ring = event_r_px * 1.012 + b * (1.8 + bass * 2.5);
            let pt = point(px(cx + a.cos() * r_ring), px(cy + a.sin() * r_ring));
            if s == 0 {
                pr_outer.move_to(pt);
                pr_inner.move_to(pt);
            } else {
                pr_outer.line_to(pt);
                pr_inner.line_to(pt);
            }
        }
        if let Ok(path) = pr_outer.build() {
            window.paint_path(path, with_alpha(c_gold, (0.34 + pulse * 0.22).clamp(0.0, 0.72)));
        }
        if let Ok(path) = pr_inner.build() {
            window.paint_path(path, with_alpha(c_hot, (0.72 + pulse * 0.22).clamp(0.0, 0.96)));
        }
    }

    // 3. Orbiting Relativistic Plasma Sparks / Embers (3D tilted Keplerian orbits with Doppler beaming)
    let spark_count = if is_extra { 80_usize } else { 56_usize };
    for i in 0..spark_count {
        let frac = (i % 24) as f32 / 23.0;
        let speed = (1.85 - frac * 1.10) * spin_speed;
        let a = (i as f32 * 0.618_034 * 2.0 * PI) + t * speed * (1.0 + mid * 0.42);
        let band_val = snap.bars[i % NUM_BANDS];
        let rx_n = r_in * 1.04 + frac * (r_out - r_in) * 0.92 + band_val * rs * 0.14;
        let ry_n = rx_n * disk_tilt;
        let lx = a.cos() * rx_n;
        let ly = a.sin() * ry_n;
        let is_front = a.sin() >= 0.0;
        let dist_n = (lx * lx + ly * ly).sqrt();
        if !is_front && dist_n < rs * 1.04 {
            continue;
        }
        // Transform back from black-hole frame to screen pixels
        let sx = lx * cos_r - ly * sin_r;
        let sy = lx * sin_r + ly * cos_r;
        let px_c = cx + sx * half_h;
        let py_c = cy + sy * half_h;

        let doppler_x = (-lx / (rx_n + 0.05)).clamp(-1.0, 1.0);
        let doppler = (0.78 + doppler_x * doppler_str * 0.65).clamp(0.32, 1.25);
        let pr = (1.35 + (1.0 - frac) * 2.0 + band_val * 2.1) * if is_front { 1.15 } else { 0.78 };
        let col = if doppler_x > 0.42 && frac < 0.45 {
            lerp_rgba(c_hot, c_blue, 0.35)
        } else if frac < 0.28 {
            c_hot
        } else if frac < 0.64 {
            c_gold
        } else {
            c_orange
        };
        let al = (doppler * (0.45 + band_val * 0.55) * if is_front { 1.0 } else { 0.50 })
            .clamp(0.10, 0.96);

        if is_front && doppler > 0.92 && band_val > 0.30 {
            let halo_r = pr * 2.5;
            window.paint_quad(
                fill(
                    Bounds::new(
                        point(px(px_c - halo_r), px(py_c - halo_r)),
                        size(px(halo_r * 2.0), px(halo_r * 2.0)),
                    ),
                    with_alpha(col, (al * 0.20).clamp(0.04, 0.24)),
                )
                .corner_radii(px(halo_r)),
            );
        }
        window.paint_quad(
            fill(
                Bounds::new(point(px(px_c - pr), px(py_c - pr)), size(px(pr * 2.0), px(pr * 2.0))),
                with_alpha(col, al),
            )
            .corner_radii(px(pr)),
        );
    }
}
