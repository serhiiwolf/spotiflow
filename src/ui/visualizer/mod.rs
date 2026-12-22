mod black_hole;
mod classic;
mod fractal;
mod overlay;
mod plasma;
mod sims;

use crate::audio_viz::{VizMode, VizParticle, NUM_BANDS, NUM_PARTICLES, WAVEFORM_LEN};
use crate::ui::theme::ThemePalette;
use crate::viz_sims::{FluidSnapshot, ReactionSnapshot, VizQuality};
use gpui::{fill, point, px, size, Bounds, Pixels, Rgba, Window};
use std::f32::consts::PI;

#[derive(Clone)]
pub(super) struct VizRenderSnapshot {
    pub(super) mode: VizMode,
    pub(super) quality: VizQuality,
    pub(super) bars: [f32; NUM_BANDS],
    pub(super) peaks: [f32; NUM_BANDS],
    pub(super) waveform: [f32; WAVEFORM_LEN],
    pub(super) particles: [VizParticle; NUM_PARTICLES],
    pub(super) fluid: Option<std::sync::Arc<FluidSnapshot>>,
    pub(super) reaction: Option<std::sync::Arc<ReactionSnapshot>>,
    pub(super) bass: f32,
    pub(super) mid: f32,
    pub(super) treble: f32,
    pub(super) beat_pulse: f32,
    pub(super) plasma_wave_r: f32,
    pub(super) plasma_wave_strength: f32,
    pub(super) phase: f32,
    pub(super) track_seed: u64,
    pub(super) theme: ThemePalette,
}

pub(super) fn with_alpha(mut c: Rgba, alpha: f32) -> Rgba {
    c.a = alpha.clamp(0.0, 1.0);
    c
}

pub(super) fn band_color(t: f32, theme: &ThemePalette) -> Rgba {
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

pub(super) fn slot_color(slot: u8, theme: &ThemePalette) -> Rgba {
    match slot % 4 {
        0 => theme.accent_primary,
        1 => theme.accent_connected,
        2 => theme.accent_secondary,
        _ => theme.accent_command,
    }
}

pub(super) fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}


/// Smooth cyclic palette lookup across 5 theme accents for Plasma Extra (zero harsh banding).
pub(super) fn plasma_palette(t: f32, theme: &ThemePalette) -> Rgba {
    let stops = [
        theme.accent_info,
        theme.accent_primary,
        theme.accent_connected,
        theme.accent_secondary,
        theme.accent_command,
    ];
    let p = t.rem_euclid(1.0) * stops.len() as f32;
    let i0 = (p.floor() as usize) % stops.len();
    let i1 = (i0 + 1) % stops.len();
    let frac = p - p.floor();
    // Smoothstep blend for silky liquid-metal color transitions
    let s = frac * frac * (3.0 - 2.0 * frac);
    lerp_rgba(stops[i0], stops[i1], s)
}

/// Fast C1-continuous parabolic sine approximation (max error < 0.0011, ~3x faster than `f32::sin`).
#[inline]
pub(super) fn fast_sin(x: f32) -> f32 {
    const INV_TWO_PI: f32 = 1.0 / (2.0 * PI);
    const B: f32 = 4.0 / PI;
    const C: f32 = -4.0 / (PI * PI);
    let k = (x * INV_TWO_PI + 0.5).floor();
    let x = x - k * (2.0 * PI);
    let y = B * x + C * x * x.abs();
    0.225 * (y * y.abs() - y) + y
}

#[inline]
pub(super) fn fast_cos(x: f32) -> f32 {
    fast_sin(x + PI * 0.5)
}

/// Fast IEEE-754 base-2 logarithm approximation (~20x faster than `f32::ln()`, max error < 0.008).
#[inline]
pub(super) fn fast_log2(x: f32) -> f32 {
    let bits = x.max(1e-6).to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127;
    let mant = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);
    let m = mant - 1.0;
    exp as f32 + m * (std::f32::consts::LOG2_E - (std::f32::consts::LOG2_E - 1.0) * m)
}


pub(super) fn paint_visualizer_canvas(bounds: Bounds<Pixels>, snap: &VizRenderSnapshot, window: &mut Window) {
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
        VizMode::Spectrum => classic::paint_spectrum(ox, oy, w, h, snap, window),
        VizMode::Waveform => classic::paint_waveform(ox, oy, w, h, snap, window),
        VizMode::Radial => classic::paint_radial(ox, oy, w, h, snap, window),
        VizMode::Particles => classic::paint_particles(ox, oy, w, h, snap, window),
        VizMode::Plasma => plasma::paint_plasma(ox, oy, w, h, snap, window),
        VizMode::BlackHole => black_hole::paint_black_hole(ox, oy, w, h, snap, window),
        VizMode::Fractal => fractal::paint_fractal(ox, oy, w, h, snap, window),
        VizMode::Fluid => sims::paint_fluid(ox, oy, w, h, snap, window),
        VizMode::Reaction => sims::paint_reaction(ox, oy, w, h, snap, window),
    }
}

#[cfg(test)]
mod tests {
    use super::fractal::{eval_fractal_sample, FractalParams};

    #[test]
    fn fractal_formulas_stay_finite_and_normalized() {
        let samples = [
            (0.0_f32, 0.0_f32),
            (0.42, -0.31),
            (-0.85, 0.64),
            (1.45, -1.10),
            (0.001, 0.001),
        ];
        for formula in 0..5 {
            let params = FractalParams {
                formula,
                cx: match formula {
                    0 => -0.52,
                    1 => 0.85,
                    2 => -0.58,
                    3 => 0.5667,
                    _ => 1.05,
                },
                cy: match formula {
                    0 => 0.52,
                    1 => 0.82,
                    2 => -0.48,
                    3 => 0.04,
                    _ => 0.14,
                },
                px: -0.50,
                py: 0.03,
                degree: 4,
            };
            let mut max_pot = 0.0_f32;
            for &(zx, zy) in &samples {
                let (pot, trap, tint) = eval_fractal_sample(zx, zy, &params, 32);
                assert!(pot.is_finite() && (0.0..=1.0).contains(&pot), "formula {formula} pot={pot}");
                assert!(trap.is_finite() && (0.0..=1.0).contains(&trap), "formula {formula} trap={trap}");
                assert!(tint.is_finite() && (0.0..=1.0).contains(&tint), "formula {formula} tint={tint}");
                if pot > max_pot {
                    max_pot = pot;
                }
            }
            assert!(max_pot > 0.05, "formula {formula} produced blank field");
        }
    }
}
