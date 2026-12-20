use super::{lerp_rgba, slot_color, with_alpha, VizRenderSnapshot};
use crate::viz_sims::{VizQuality, REACT_EXTRA_W};
use gpui::{fill, point, px, size, Bounds, PathBuilder, Rgba, Window};

/// Stam Stable Fluids visualizer (`8 · Fluid`):
/// renders the live visible crop of the 2D incompressible Navier-Stokes dye field
/// with luminous density-gradient fronts, hot intersecting cores, and velocity-advected
/// flow tracers (with off-screen overscan so jets never slam into hard edges).
pub(super) fn paint_fluid(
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
    let fluid_w = fluid.vis_w;
    let fluid_h = fluid.vis_h;
    let theme = &snap.theme;
    let cell_w = w / fluid_w as f32;
    let cell_h = h / fluid_h as f32;
    let c0 = theme.accent_command;
    let c1 = theme.accent_connected;
    let c2 = theme.accent_info;
    let c_front = theme.accent_secondary;
    let c_core = theme.text_bright;
    let pulse = snap.beat_pulse;
    let treble = snap.treble;
    // Soft slowly-orbiting directional rim light for silky wave-crest relief
    let (ly, lx) = (snap.phase * 0.25).sin_cos();

    for y in 0..fluid_h {
        let cy = oy + (y as f32 + 0.5) * cell_h;
        let row = y * fluid_w;
        let ym = y.saturating_sub(1) * fluid_w;
        let yp = (y + 1).min(fluid_h - 1) * fluid_w;
        for x in 0..fluid_w {
            let i = row + x;
            let dr = fluid.dye_r[i];
            let dg = fluid.dye_g[i];
            let db = fluid.dye_b[i];
            let sum_raw = dr + dg + db;
            let density = sum_raw * 0.46;
            if density < 0.045 {
                continue;
            }
            let sum = sum_raw.max(1e-4);
            let wr = dr / sum;
            let wg = dg / sum;
            let wb = db / sum;

            // Spatial density gradient + soft directional rim highlights silky overlapping wave crests
            let xm = x.saturating_sub(1);
            let xp = (x + 1).min(fluid_w - 1);
            let d_l = (fluid.dye_r[row + xm] + fluid.dye_g[row + xm] + fluid.dye_b[row + xm]) * 0.46;
            let d_r = (fluid.dye_r[row + xp] + fluid.dye_g[row + xp] + fluid.dye_b[row + xp]) * 0.46;
            let d_u = (fluid.dye_r[ym + x] + fluid.dye_g[ym + x] + fluid.dye_b[ym + x]) * 0.46;
            let d_d = (fluid.dye_r[yp + x] + fluid.dye_g[yp + x] + fluid.dye_b[yp + x]) * 0.46;
            let gx = d_r - d_l;
            let gy = d_d - d_u;
            let grad = (gx.abs() + gy.abs()) * 1.20;
            let dir_rim = (gx * lx + gy * ly).max(0.0) * 2.1;
            let front = ((grad * 0.55 + dir_rim * 0.65) * (0.78 + treble * 0.40)).clamp(0.0, 0.78);
            let hot_core = ((density - 0.58) * 1.35 + dir_rim * 0.30 + pulse * 0.14 * density.min(1.0))
                .clamp(0.0, 0.68);

            let base_col = Rgba {
                r: (c0.r * wr + c1.r * wg + c2.r * wb).clamp(0.0, 1.0),
                g: (c0.g * wr + c1.g * wg + c2.g * wb).clamp(0.0, 1.0),
                b: (c0.b * wr + c1.b * wg + c2.b * wb).clamp(0.0, 1.0),
                a: 1.0,
            };
            let mut shaded = lerp_rgba(base_col, c_front, front * 0.48);
            if hot_core > 0.02 {
                shaded = lerp_rgba(shaded, c_core, hot_core * 0.55);
            }
            shaded.a = (density * (0.56 + pulse * 0.22) + front * 0.14).clamp(0.04, 0.90);

            let cx = ox + (x as f32 + 0.5) * cell_w;
            // Overlapping soft circular blobs blend smoothly with zero blocky edges!
            let rx = cell_w * (0.94 + density.min(1.0) * 0.42 + snap.bass * 0.15);
            let ry = cell_h * (0.94 + density.min(1.0) * 0.42 + snap.bass * 0.15);
            window.paint_quad(
                fill(
                    Bounds::new(point(px(cx - rx), px(cy - ry)), size(px(rx * 2.0), px(ry * 2.0))),
                    shaded,
                )
                .corner_radii(px(rx.min(ry))),
            );
        }
    }

    // Advected flow tracer streaks + luminous heads (batched into 1 PathBuilder + light quads)
    let mut streak_pb = PathBuilder::stroke(px(1.5));
    let mut any_streak = false;
    for tr in &fluid.tracers {
        if tr.x < 0.0 || tr.x > 1.0 || tr.y < 0.0 || tr.y > 1.0 {
            continue;
        }
        // Smooth fade-in and fade-out over particle lifetime
        let fade = (tr.life * 5.0).min(1.0) * ((1.0 - tr.life) * 4.0).min(1.0);
        if fade < 0.04 {
            continue;
        }
        let sx = ox + tr.x * w;
        let sy = oy + tr.y * h;
        let px_s = ox + tr.px * w;
        let py_s = oy + tr.py * h;
        let dx = sx - px_s;
        let dy = sy - py_s;
        let dist2 = dx * dx + dy * dy;
        if dist2 > 0.8 && dist2 < (w * 0.12) * (w * 0.12) {
            // Extend velocity tail slightly so fast currents read as crisp micro-streamlines
            let tail_x = sx - dx * 2.6;
            let tail_y = sy - dy * 2.6;
            streak_pb.move_to(point(px(tail_x), px(tail_y)));
            streak_pb.line_to(point(px(sx), px(sy)));
            any_streak = true;
        }

        let r = (1.3 + tr.speed * 1.9 + treble * 0.9).clamp(1.2, 4.2);
        let alpha = (fade * (0.20 + tr.speed * 0.56 + treble * 0.22 + pulse * 0.12)).clamp(0.04, 0.90);
        let head_col = lerp_rgba(slot_color(tr.tint, theme), c_core, (0.45 + tr.speed * 0.45).clamp(0.0, 0.92));
        window.paint_quad(
            fill(
                Bounds::new(point(px(sx - r), px(sy - r)), size(px(r * 2.0), px(r * 2.0))),
                with_alpha(head_col, alpha),
            )
            .corner_radii(px(r)),
        );
    }
    if any_streak {
        if let Ok(path) = streak_pb.build() {
            window.paint_path(path, with_alpha(c_core, (0.24 + treble * 0.26 + pulse * 0.12).clamp(0.15, 0.62)));
        }
    }
}

/// Gray-Scott Reaction-Diffusion visualizer (`9 · Reaction`):
/// renders live chemical concentration `V` with bioluminescent reaction-front (`U·V²`)
/// and spatial gradient (`∇V`) edge highlighting so Turing corals, cells, and labyrinths
/// look crisp, volumetric, and smoothly shaded instead of flat filled blocks.
pub(super) fn paint_reaction(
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
    let react_w = react.w;
    let react_h = react.h;
    let is_extra = react.quality == VizQuality::Extra;
    let theme = &snap.theme;
    let pad_x = (w * 0.025).clamp(10.0, 32.0);
    let pad_y = (h * 0.035).clamp(10.0, 32.0);
    let cell_w = (w - pad_x * 2.0) / react_w as f32;
    let cell_h = (h - pad_y * 2.0) / react_h as f32;

    let c_deep = theme.accent_info;
    let c_body = theme.accent_connected;
    let c_front = theme.accent_secondary;
    let c_rim = theme.text_bright;
    let c_spec_tint = lerp_rgba(
        theme.accent_primary,
        theme.accent_command,
        (snap.treble * 0.75 + snap.bass * 0.25).clamp(0.0, 1.0),
    );
    let pulse = snap.beat_pulse;

    // Orbiting 3D directional light + Blinn-Phong half-vector for Extra bump/normal shading
    let light_a = snap.phase * 0.42;
    let (ls, lc) = light_a.sin_cos();
    let lx = lc * 0.72;
    let ly = ls * 0.72;
    let lz = 0.694;
    let h_len = (lx * lx + ly * ly + (lz + 1.0) * (lz + 1.0)).sqrt();
    let hx = lx / h_len;
    let hy = ly / h_len;
    let hz = (lz + 1.0) / h_len;

    let wave_r = react.wave_r;
    let wave_str = react.wave_strength;
    let wave_active = wave_str > 0.04;
    let wave_min_r = (wave_r - 0.16).max(0.0);
    let wave_max_r = wave_r + 0.16;
    let wave_min_r2 = wave_min_r * wave_min_r;
    let wave_max_r2 = wave_max_r * wave_max_r;
    let inv_hw = 2.0 / react_w as f32;
    let inv_hh = 2.0 / react_h as f32;

    let mut nx2_tbl = [0.0_f32; REACT_EXTRA_W];
    if wave_active {
        for x in 0..react_w {
            let nx = (x as f32 + 0.5) * inv_hw - 1.0;
            nx2_tbl[x] = nx * nx;
        }
    }

    let v_cutoff = if is_extra { 0.095_f32 } else { 0.075_f32 };
    let v_inv_span = 1.0 / 0.36_f32;

    for y in 0..react_h {
        let ym = if y == 0 { react_h - 1 } else { y - 1 };
        let yp = if y + 1 == react_h { 0 } else { y + 1 };
        let row = y * react_w;
        let row_m = ym * react_w;
        let row_p = yp * react_w;
        let cy = oy + pad_y + (y as f32 + 0.5) * cell_h;
        let ny = (y as f32 + 0.5) * inv_hh - 1.0;
        let ny2 = ny * ny;
        let row_in_wave = wave_active && ny2 <= wave_max_r2;
        let bloom_row = is_extra && (y & 1) == 0;

        for x in 0..react_w {
            let i = row + x;
            let v = react.v[i];
            if v < v_cutoff {
                continue;
            }
            let u = react.u[i];
            let xm = if x == 0 { react_w - 1 } else { x - 1 };
            let xp = if x + 1 == react_w { 0 } else { x + 1 };

            // Traveling radial beat wave highlight across the whole canvas (center -> corners)
            let wave_glow = if row_in_wave {
                let dist2 = nx2_tbl[x] + ny2;
                if dist2 >= wave_min_r2 && dist2 <= wave_max_r2 {
                    let ring = (1.0 - ((dist2.sqrt() - wave_r).abs() / 0.16)).clamp(0.0, 1.0);
                    ring * ring * wave_str
                } else {
                    0.0
                }
            } else {
                0.0
            };

            // Local spatial gradient (edge detector + 3D surface normal) + reaction rate (u * v^2)
            let gx = react.v[row + xp] - react.v[row + xm];
            let gy = react.v[row_p + x] - react.v[row_m + x];
            let grad = (gx.abs() + gy.abs()) * 1.45;
            let front = (u * v * v * 15.0).clamp(0.0, 1.0);
            let edge = (grad * 0.65 + front * 0.75 + wave_glow * 0.45).clamp(0.0, 1.0);

            let body = ((v - v_cutoff) * v_inv_span).clamp(0.0, 1.0);
            let mut lum =
                (body * 0.40 + edge * 0.54 + pulse * 0.06 * edge + wave_glow * 0.34).clamp(0.0, 1.0);
            let mut spec = 0.0_f32;
            let mut irid = 0.0_f32;

            if is_extra {
                // 3D bump-mapped surface normal from heightfield V
                let snx = -gx * 4.4;
                let sny = -gy * 4.4;
                let inv_n = 1.0 / (snx * snx + sny * sny + 1.0).sqrt();
                let nx_n = snx * inv_n;
                let ny_n = sny * inv_n;
                let nz_n = inv_n;

                // Diffuse Lambert relief + glossy Blinn-Phong specular on coral/cell ridges
                let diff = (nx_n * lx + ny_n * ly + nz_n * lz).clamp(0.0, 1.0);
                let ndoth = (nx_n * hx + ny_n * hy + nz_n * hz).clamp(0.0, 1.0);
                let ndoth2 = ndoth * ndoth;
                let ndoth4 = ndoth2 * ndoth2;
                spec = (ndoth4 * ndoth4) * (0.40 + 0.60 * edge + pulse * 0.35);
                // Subtle grazing-angle iridescence along curved flanks
                irid = ((1.0 - nz_n) * (0.55 + 0.45 * diff)).clamp(0.0, 0.55);
                lum = (lum * (0.48 + 0.68 * diff) + spec * 0.48).clamp(0.0, 1.0);
            }

            let mut color = if lum < 0.38 {
                lerp_rgba(c_deep, c_body, lum / 0.38)
            } else if lum < 0.76 {
                lerp_rgba(c_body, c_front, (lum - 0.38) / 0.38)
            } else {
                lerp_rgba(c_front, c_rim, (lum - 0.76) / 0.24)
            };
            if is_extra {
                if irid > 0.05 {
                    color = lerp_rgba(color, c_spec_tint, irid * 0.50);
                }
                if spec > 0.18 {
                    color = lerp_rgba(color, c_rim, (spec * 0.65).clamp(0.0, 0.85));
                }
            }

            let alpha = (0.14 + body * 0.40 + edge * 0.40 + wave_glow * 0.22 + spec * 0.18)
                .clamp(0.10, 0.98);
            let cx = ox + pad_x + (x as f32 + 0.5) * cell_w;

            if is_extra {
                // 2×2 strided soft neon bloom halos (~8× fewer bloom quads, smoother continuous glow!)
                if bloom_row && (x & 1) == 0 && (front > 0.60 || wave_glow > 0.34 || spec > 0.50) {
                    let bloom_str = (front * 0.55 + wave_glow * 0.70 + spec * 0.65).clamp(0.0, 1.0);
                    let brx = cell_w * 2.4;
                    let bry = cell_h * 2.4;
                    let bloom_col = lerp_rgba(c_front, c_spec_tint, 0.35);
                    window.paint_quad(
                        fill(
                            Bounds::new(
                                point(px(cx - brx), px(cy - bry)),
                                size(px(brx * 2.0), px(bry * 2.0)),
                            ),
                            with_alpha(bloom_col, (0.07 + bloom_str * 0.13).clamp(0.05, 0.21)),
                        )
                        .corner_radii(px(brx.min(bry))),
                    );
                }

                // At 240×135 (~7px cells), axis-aligned slightly overlapping quads avoid
                // 13k+ rounded-rect SDF shaders on GPU while rendering sharper & 2.5× faster!
                let rad_x = cell_w * (0.56 + edge * 0.08 + wave_glow * 0.08);
                let rad_y = cell_h * (0.56 + edge * 0.08 + wave_glow * 0.08);
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(cx - rad_x), px(cy - rad_y)),
                        size(px(rad_x * 2.0), px(rad_y * 2.0)),
                    ),
                    with_alpha(color, alpha),
                ));
            } else {
                let scale = 0.52 + body * 0.28 + edge * 0.14 + pulse * 0.04 + wave_glow * 0.14;
                let rad_x = cell_w * scale;
                let rad_y = cell_h * scale;
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(cx - rad_x), px(cy - rad_y)),
                            size(px(rad_x * 2.0), px(rad_y * 2.0)),
                        ),
                        with_alpha(color, alpha),
                    )
                    .corner_radii(px(rad_x.min(rad_y))),
                );
            }
        }
    }
}
