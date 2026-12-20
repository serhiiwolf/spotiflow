use super::{band_color, slot_color, with_alpha, VizRenderSnapshot};
use crate::audio_viz::{NUM_BANDS, TRAIL_LEN, WAVEFORM_LEN};
use gpui::{fill, point, px, size, Bounds, PathBuilder, Window};
use std::f32::consts::PI;

pub(super) fn paint_spectrum(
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

pub(super) fn paint_waveform(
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

pub(super) fn paint_radial(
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

pub(super) fn paint_particles(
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
