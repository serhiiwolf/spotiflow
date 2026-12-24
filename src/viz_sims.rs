use crate::audio_viz::NUM_BANDS;
use std::f32::consts::PI;

pub const FLUID_NORMAL_VIS_W: usize = 96;
pub const FLUID_NORMAL_VIS_H: usize = 54;
pub const FLUID_NORMAL_PAD_X: usize = 12;
pub const FLUID_NORMAL_PAD_Y: usize = 8;

pub const FLUID_EXTRA_VIS_W: usize = 128;
pub const FLUID_EXTRA_VIS_H: usize = 72;
pub const FLUID_EXTRA_PAD_X: usize = 16;
pub const FLUID_EXTRA_PAD_Y: usize = 10;

pub const REACT_NORMAL_W: usize = 160;
pub const REACT_NORMAL_H: usize = 90;
pub const REACT_EXTRA_W: usize = 240;
pub const REACT_EXTRA_H: usize = 135;

pub const PLASMA_NORMAL_W: usize = 40;
pub const PLASMA_NORMAL_H: usize = 22;
pub const PLASMA_EXTRA_W: usize = 192;
pub const PLASMA_EXTRA_H: usize = 108;

pub const FRACTAL_NORMAL_W: usize = 96;
pub const FRACTAL_NORMAL_H: usize = 54;
pub const FRACTAL_EXTRA_W: usize = 144;
pub const FRACTAL_EXTRA_H: usize = 81;

pub const BLACK_HOLE_NORMAL_W: usize = 128;
pub const BLACK_HOLE_NORMAL_H: usize = 72;
pub const BLACK_HOLE_EXTRA_W: usize = 192;
pub const BLACK_HOLE_EXTRA_H: usize = 108;

/// Visual simulation quality preset (`:visualisation normal` vs `:visualisation extra`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VizQuality {
    Normal,
    Extra,
}

impl VizQuality {
    pub fn plasma_dims(self) -> (usize, usize) {
        match self {
            VizQuality::Normal => (PLASMA_NORMAL_W, PLASMA_NORMAL_H),
            VizQuality::Extra => (PLASMA_EXTRA_W, PLASMA_EXTRA_H),
        }
    }

    pub fn fractal_dims(self) -> (usize, usize) {
        match self {
            VizQuality::Normal => (FRACTAL_NORMAL_W, FRACTAL_NORMAL_H),
            VizQuality::Extra => (FRACTAL_EXTRA_W, FRACTAL_EXTRA_H),
        }
    }

    pub fn black_hole_dims(self) -> (usize, usize) {
        match self {
            VizQuality::Normal => (BLACK_HOLE_NORMAL_W, BLACK_HOLE_NORMAL_H),
            VizQuality::Extra => (BLACK_HOLE_EXTRA_W, BLACK_HOLE_EXTRA_H),
        }
    }

    pub fn reaction_dims(self) -> (usize, usize) {
        match self {
            VizQuality::Normal => (REACT_NORMAL_W, REACT_NORMAL_H),
            VizQuality::Extra => (REACT_EXTRA_W, REACT_EXTRA_H),
        }
    }

    /// Returns `(vis_w, vis_h, pad_x, pad_y)` for the Fluid simulation.
    /// Total simulated grid is `(vis_w + 2 * pad_x, vis_h + 2 * pad_y)`.
    pub fn fluid_dims(self) -> (usize, usize, usize, usize) {
        match self {
            VizQuality::Normal => (
                FLUID_NORMAL_VIS_W,
                FLUID_NORMAL_VIS_H,
                FLUID_NORMAL_PAD_X,
                FLUID_NORMAL_PAD_Y,
            ),
            VizQuality::Extra => (
                FLUID_EXTRA_VIS_W,
                FLUID_EXTRA_VIS_H,
                FLUID_EXTRA_PAD_X,
                FLUID_EXTRA_PAD_Y,
            ),
        }
    }
}

pub const NUM_FLUID_TRACERS: usize = 72;

/// Passive luminous tracer particle advected by the live Navier-Stokes velocity field.
#[derive(Clone, Copy)]
pub struct FluidTracer {
    pub x: f32,
    pub y: f32,
    pub px: f32,
    pub py: f32,
    pub speed: f32,
    pub life: f32,
    pub tint: u8,
}

/// Lightweight render snapshot of `FluidSim` containing only the visible crop's dye channels
/// and advected flow tracers.
#[derive(Clone)]
pub struct FluidSnapshot {
    pub vis_w: usize,
    pub vis_h: usize,
    pub dye_r: Vec<f32>,
    pub dye_g: Vec<f32>,
    pub dye_b: Vec<f32>,
    pub tracers: [FluidTracer; NUM_FLUID_TRACERS],
}

impl FluidSnapshot {
    pub fn empty() -> Self {
        Self {
            vis_w: 0,
            vis_h: 0,
            dye_r: Vec::new(),
            dye_g: Vec::new(),
            dye_b: Vec::new(),
            tracers: [FluidTracer {
                x: 0.5,
                y: 0.5,
                px: 0.5,
                py: 0.5,
                speed: 0.0,
                life: 0.5,
                tint: 0,
            }; NUM_FLUID_TRACERS],
        }
    }
}

/// Stam Stable Fluids (2D incompressible Navier-Stokes + dye advection + vorticity confinement)
/// in pure Rust. Uses an off-screen overscan sponge margin so jets flow smoothly past viewport
/// edges without slamming into hard walls. Runs only when `VizMode::Fluid` is active.
#[derive(Clone)]
pub struct FluidSim {
    pub vis_w: usize,
    pub vis_h: usize,
    pub pad_x: usize,
    pub pad_y: usize,
    pub w: usize,
    pub h: usize,
    pub quality: VizQuality,
    vx: Vec<f32>,
    vy: Vec<f32>,
    vx0: Vec<f32>,
    vy0: Vec<f32>,
    curl: Vec<f32>,
    div: Vec<f32>,
    p: Vec<f32>,
    p0: Vec<f32>,
    pub dye_r: Vec<f32>,
    pub dye_g: Vec<f32>,
    pub dye_b: Vec<f32>,
    dye_r0: Vec<f32>,
    dye_g0: Vec<f32>,
    dye_b0: Vec<f32>,
    tracers: [FluidTracer; NUM_FLUID_TRACERS],
    rng_state: u32,
    formula: usize,
    hue_shift: f32,
    vel_decay: f32,
}

impl FluidSim {
    pub fn new() -> Self {
        let quality = VizQuality::Normal;
        let (vis_w, vis_h, pad_x, pad_y) = quality.fluid_dims();
        let w = vis_w + pad_x * 2;
        let h = vis_h + pad_y * 2;
        let len = w * h;
        let mut tracers = [FluidTracer {
            x: 0.5,
            y: 0.5,
            px: 0.5,
            py: 0.5,
            speed: 0.0,
            life: 0.5,
            tint: 0,
        }; NUM_FLUID_TRACERS];
        for (i, tr) in tracers.iter_mut().enumerate() {
            let a = i as f32 * 2.399_963_2; // golden angle distribution
            let r = 0.08 + ((i as f32 + 0.5) / NUM_FLUID_TRACERS as f32).sqrt() * 0.38;
            let x = (0.5 + a.cos() * r).clamp(0.06, 0.94);
            let y = (0.5 + a.sin() * r * 0.85).clamp(0.06, 0.94);
            tr.x = x;
            tr.y = y;
            tr.px = x;
            tr.py = y;
            tr.life = (i as f32 / NUM_FLUID_TRACERS as f32).fract();
            tr.tint = (i % 4) as u8;
        }
        let mut sim = Self {
            vis_w,
            vis_h,
            pad_x,
            pad_y,
            w,
            h,
            quality,
            vx: vec![0.0; len],
            vy: vec![0.0; len],
            vx0: vec![0.0; len],
            vy0: vec![0.0; len],
            curl: vec![0.0; len],
            div: vec![0.0; len],
            p: vec![0.0; len],
            p0: vec![0.0; len],
            dye_r: vec![0.0; len],
            dye_g: vec![0.0; len],
            dye_b: vec![0.0; len],
            dye_r0: vec![0.0; len],
            dye_g0: vec![0.0; len],
            dye_b0: vec![0.0; len],
            tracers,
            rng_state: 0x9E37_79B9,
            formula: 0,
            hue_shift: 0.0,
            vel_decay: 0.975,
        };
        // Seed gentle initial ink swirl so opening Fluid mode looks alive immediately
        sim.splat(0.35, 0.50, 22.0, -12.0, 0.9, 0.7, 0.3, 8.5);
        sim.splat(0.65, 0.50, -22.0, 12.0, 0.3, 0.85, 0.7, 8.5);
        sim
    }

    /// Extracts only the visible `vis_w × vis_h` dye channels and tracer particles into `dst`,
    /// reusing existing `Vec` capacity across frames.
    pub fn snapshot_into(&self, dst: &mut FluidSnapshot) {
        let vis_len = self.vis_w * self.vis_h;
        dst.vis_w = self.vis_w;
        dst.vis_h = self.vis_h;
        dst.dye_r.clear();
        dst.dye_g.clear();
        dst.dye_b.clear();
        dst.dye_r.reserve(vis_len.saturating_sub(dst.dye_r.capacity()));
        dst.dye_g.reserve(vis_len.saturating_sub(dst.dye_g.capacity()));
        dst.dye_b.reserve(vis_len.saturating_sub(dst.dye_b.capacity()));
        for y in 0..self.vis_h {
            let row_start = (y + self.pad_y) * self.w + self.pad_x;
            let row_end = row_start + self.vis_w;
            dst.dye_r.extend_from_slice(&self.dye_r[row_start..row_end]);
            dst.dye_g.extend_from_slice(&self.dye_g[row_start..row_end]);
            dst.dye_b.extend_from_slice(&self.dye_b[row_start..row_end]);
        }
        dst.tracers = self.tracers;
    }

    /// Extracts only the visible `vis_w × vis_h` dye channels and tracer particles for rendering.
    #[cfg(test)]
    pub fn snapshot(&self) -> FluidSnapshot {
        let mut out = FluidSnapshot::empty();
        self.snapshot_into(&mut out);
        out
    }

    /// Seamlessly switches between `Normal` (96×54 visible, 120×70 sim) and `Extra` (128×72 visible, 160×92 sim)
    /// using bilinear resampling of velocity and dye fields.
    pub fn set_quality(&mut self, quality: VizQuality) {
        if self.quality == quality {
            return;
        }
        let (new_vis_w, new_vis_h, new_pad_x, new_pad_y) = quality.fluid_dims();
        let new_w = new_vis_w + new_pad_x * 2;
        let new_h = new_vis_h + new_pad_y * 2;
        let new_len = new_w * new_h;

        let vel_scale_x = new_w as f32 / self.w as f32;
        let vel_scale_y = new_h as f32 / self.h as f32;
        let resample = |src: &[f32], scale: f32| -> Vec<f32> {
            let mut dst = vec![0.0_f32; new_len];
            for ny in 0..new_h {
                let sy = (ny as f32 + 0.5) * (self.h as f32 / new_h as f32) - 0.5;
                let y0 = (sy.floor() as isize).clamp(0, (self.h - 1) as isize) as usize;
                let y1 = (y0 + 1).min(self.h - 1);
                let fy = (sy - y0 as f32).clamp(0.0, 1.0);
                for nx in 0..new_w {
                    let sx = (nx as f32 + 0.5) * (self.w as f32 / new_w as f32) - 0.5;
                    let x0 = (sx.floor() as isize).clamp(0, (self.w - 1) as isize) as usize;
                    let x1 = (x0 + 1).min(self.w - 1);
                    let fx = (sx - x0 as f32).clamp(0.0, 1.0);

                    let top = src[y0 * self.w + x0] * (1.0 - fx) + src[y0 * self.w + x1] * fx;
                    let bot = src[y1 * self.w + x0] * (1.0 - fx) + src[y1 * self.w + x1] * fx;
                    dst[ny * new_w + nx] = (top * (1.0 - fy) + bot * fy) * scale;
                }
            }
            dst
        };

        self.vx = resample(&self.vx, vel_scale_x);
        self.vy = resample(&self.vy, vel_scale_y);
        self.dye_r = resample(&self.dye_r, 1.0);
        self.dye_g = resample(&self.dye_g, 1.0);
        self.dye_b = resample(&self.dye_b, 1.0);

        self.vx0 = vec![0.0; new_len];
        self.vy0 = vec![0.0; new_len];
        self.curl = vec![0.0; new_len];
        self.div = vec![0.0; new_len];
        self.p = vec![0.0; new_len];
        self.p0 = vec![0.0; new_len];
        self.dye_r0 = vec![0.0; new_len];
        self.dye_g0 = vec![0.0; new_len];
        self.dye_b0 = vec![0.0; new_len];

        self.vis_w = new_vis_w;
        self.vis_h = new_vis_h;
        self.pad_x = new_pad_x;
        self.pad_y = new_pad_y;
        self.w = new_w;
        self.h = new_h;
        self.quality = quality;
    }

    pub fn apply_track_seed(&mut self, seed: u64) {
        self.formula = ((seed >> 3) % 5) as usize;
        self.hue_shift = ((seed >> 11) & 0xFF) as f32 / 255.0;
        self.vel_decay = 0.962 + (((seed >> 19) & 0x1F) as f32 / 31.0) * 0.024;
        // Softly dim old ink and introduce a fresh signature splash for the new song
        for i in 0..(self.w * self.h) {
            self.dye_r[i] *= 0.45;
            self.dye_g[i] *= 0.45;
            self.dye_b[i] *= 0.45;
        }
        let (cr, cg, cb) = palette_weights(self.hue_shift);
        self.splat(0.35, 0.50, 24.0, -14.0, cr, cg, cb, 8.0);
        let (kr, kg, kb) = palette_weights((self.hue_shift + 0.42).fract());
        self.splat(0.65, 0.50, -24.0, 14.0, kr, kg, kb, 8.0);
    }

    pub fn formula_label(&self) -> &'static str {
        match self.formula % 5 {
            0 => "Orbital Jets",
            1 => "Crossfire",
            2 => "Starburst",
            3 => "Figure-8 Ribbon",
            _ => "Thermal Plumes",
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn splat(&mut self, nx: f32, ny: f32, fx: f32, fy: f32, r: f32, g: f32, b: f32, rad: f32) {
        // Map normalized viewport coordinates (0..1) into the centered visible window inside the overscan grid
        let scale = self.vis_w as f32 / 96.0;
        // Slightly tighter emitter nozzles (~20% slimmer) form cleaner ribbons & spiral arms
        let scaled_rad = rad * scale * 0.80;
        let scaled_fx = fx * scale;
        let scaled_fy = fy * scale;
        let max_v = 78.0 * scale;

        let cx = self.pad_x as f32 + nx * (self.vis_w - 1) as f32;
        let cy = self.pad_y as f32 + ny * (self.vis_h - 1) as f32;
        let r2 = scaled_rad * scaled_rad;
        let x0 = ((cx - scaled_rad * 1.6).floor() as isize).max(1) as usize;
        let x1 = ((cx + scaled_rad * 1.6).ceil() as isize).min((self.w - 2) as isize) as usize;
        let y0 = ((cy - scaled_rad * 1.6).floor() as isize).max(1) as usize;
        let y1 = ((cy + scaled_rad * 1.6).ceil() as isize).min((self.h - 2) as isize) as usize;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let d2 = dx * dx + dy * dy;
                let w = (-d2 / r2).exp();
                if w > 0.01 {
                    let i = y * self.w + x;
                    self.vx[i] = (self.vx[i] + scaled_fx * w).clamp(-max_v, max_v);
                    self.vy[i] = (self.vy[i] + scaled_fy * w).clamp(-max_v, max_v);
                    self.dye_r[i] = (self.dye_r[i] + r * w).min(1.8);
                    self.dye_g[i] = (self.dye_g[i] + g * w).min(1.8);
                    self.dye_b[i] = (self.dye_b[i] + b * w).min(1.8);
                }
            }
        }
    }

    /// Radial bass shockwave: pushes existing ink outward in a crisp ring on beat onsets.
    #[allow(clippy::too_many_arguments)]
    fn radial_pulse(
        &mut self,
        nx: f32,
        ny: f32,
        strength: f32,
        r: f32,
        g: f32,
        b: f32,
        rad: f32,
    ) {
        let scale = self.vis_w as f32 / 96.0;
        // Slightly tighter emitter nozzles (~20% slimmer) form cleaner ribbons & spiral arms
        let scaled_rad = rad * scale * 0.80;
        let scaled_str = strength * scale;
        let max_v = 82.0 * scale;

        let cx = self.pad_x as f32 + nx * (self.vis_w - 1) as f32;
        let cy = self.pad_y as f32 + ny * (self.vis_h - 1) as f32;
        let x0 = ((cx - scaled_rad * 1.8).floor() as isize).max(1) as usize;
        let x1 = ((cx + scaled_rad * 1.8).ceil() as isize).min((self.w - 2) as isize) as usize;
        let y0 = ((cy - scaled_rad * 1.8).floor() as isize).max(1) as usize;
        let y1 = ((cy + scaled_rad * 1.8).ceil() as isize).min((self.h - 2) as isize) as usize;
        let inv_r = 1.0 / scaled_rad.max(1.0);

        for y in y0..=y1 {
            let row = y * self.w;
            for x in x0..=x1 {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist < 0.35 || dist > scaled_rad * 1.8 {
                    continue;
                }
                let nr = dist * inv_r;
                // Smooth ring profile peaking near nr ≈ 0.75
                let env = (nr * 1.4).min(1.0) * (-(nr - 0.72).powi(2) * 2.6).exp();
                if env > 0.02 {
                    let i = row + x;
                    let ux = dx / dist;
                    let uy = dy / dist;
                    self.vx[i] = (self.vx[i] + ux * scaled_str * env).clamp(-max_v, max_v);
                    self.vy[i] = (self.vy[i] + uy * scaled_str * env).clamp(-max_v, max_v);
                    let ring_dye = env * 0.62;
                    self.dye_r[i] = (self.dye_r[i] + r * ring_dye).min(1.8);
                    self.dye_g[i] = (self.dye_g[i] + g * ring_dye).min(1.8);
                    self.dye_b[i] = (self.dye_b[i] + b * ring_dye).min(1.8);
                }
            }
        }
    }

    #[inline]
    fn next_rand(&mut self) -> f32 {
        // Fast deterministic xorshift32 in [0, 1)
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng_state = x;
        (x & 0x00FF_FFFF) as f32 / 16_777_216.0
    }

    fn step_tracers(&mut self, dt: f32, treble: f32) {
        let w = self.w;
        let h = self.h;
        let pad_x = self.pad_x as f32;
        let pad_y = self.pad_y as f32;
        let vis_w_f = (self.vis_w - 1).max(1) as f32;
        let vis_h_f = (self.vis_h - 1).max(1) as f32;
        let inv_vis_w = 1.0 / self.vis_w as f32;
        let inv_vis_h = 1.0 / self.vis_h as f32;
        let speed_norm = (36.0 * (self.vis_w as f32 / 96.0)).max(1.0);
        let life_rate = dt * (0.14 + treble * 0.10);

        for idx in 0..NUM_FLUID_TRACERS {
            let mut tr = self.tracers[idx];
            tr.px = tr.x;
            tr.py = tr.y;

            let gx = (pad_x + tr.x * vis_w_f).clamp(1.0, (w - 2) as f32);
            let gy = (pad_y + tr.y * vis_h_f).clamp(1.0, (h - 2) as f32);
            let x0 = gx.floor() as usize;
            let y0 = gy.floor() as usize;
            let fx = gx - x0 as f32;
            let fy = gy - y0 as f32;
            let i00 = y0 * w + x0;
            let i10 = i00 + 1;
            let i01 = i00 + w;
            let i11 = i01 + 1;

            let vx = (self.vx[i00] * (1.0 - fx) + self.vx[i10] * fx) * (1.0 - fy)
                + (self.vx[i01] * (1.0 - fx) + self.vx[i11] * fx) * fy;
            let vy = (self.vy[i00] * (1.0 - fx) + self.vy[i10] * fx) * (1.0 - fy)
                + (self.vy[i01] * (1.0 - fx) + self.vy[i11] * fx) * fy;

            tr.x += vx * inv_vis_w * dt * 1.18;
            tr.y += vy * inv_vis_h * dt * 1.18;
            let spd = ((vx * vx + vy * vy).sqrt() / speed_norm).clamp(0.0, 1.0);
            tr.speed = tr.speed * 0.72 + spd * 0.28;
            tr.life += life_rate;

            if tr.life >= 1.0 || tr.x < -0.04 || tr.x > 1.04 || tr.y < -0.04 || tr.y > 1.04 {
                let rx = 0.14 + self.next_rand() * 0.72;
                let ry = 0.14 + self.next_rand() * 0.72;
                tr.x = rx;
                tr.y = ry;
                tr.px = rx;
                tr.py = ry;
                tr.life = 0.0;
                tr.speed = 0.0;
            }
            self.tracers[idx] = tr;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        bars: &[f32; NUM_BANDS],
        bass: f32,
        mid: f32,
        treble: f32,
        centroid: f32,
        onset: bool,
        phase: f32,
        tempo_scale: f32,
        dt: f32,
    ) {
        let tempo = tempo_scale.clamp(0.6, 1.7);
        let dt = (dt * tempo).clamp(0.006, 0.045);

        // 1. Song-adaptive ink emitter formula (5 distinct Navier-Stokes flow dynamics)
        let angle = phase * 0.85;
        let peak_band = bars
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i as f32 / NUM_BANDS as f32)
            .unwrap_or(0.3);
        let spec_angle = peak_band * 2.0 * PI + phase * 0.4;

        // Gentle phase-based hue drift so successive vortices arrive in neighboring harmonious tints
        let hue = (centroid + self.hue_shift + phase * 0.045).fract();
        let (cr, cg, cb) = palette_weights(hue);
        let (kr, kg, kb) = palette_weights((hue + 0.38).fract());
        let energy = (bass * 0.65 + mid * 0.35).clamp(0.08, 1.0);
        let dye_amt = 0.40 + energy * 0.95;
        let force_mul = 0.78 + 0.20 * tempo;

        match self.formula % 5 {
            // 0: Orbital Twin Jets
            0 => {
                let jx1 = 0.5 + angle.cos() * 0.28;
                let jy1 = 0.5 + angle.sin() * 0.24;
                let force = (26.0 + energy * 62.0) * force_mul;
                self.splat(
                    jx1,
                    jy1,
                    -angle.sin() * force,
                    angle.cos() * force,
                    cr * dye_amt,
                    cg * dye_amt,
                    cb * dye_amt,
                    6.2,
                );
            }
            // 1: Offset Tangential Crossfire (sheared jets that spin up a massive central vortex)
            1 => {
                let force = 24.0 + energy * 48.0;
                let sway = (phase * 0.75).sin() * 0.08;
                self.splat(
                    0.18,
                    0.38 + sway,
                    force,
                    10.0 + bass * 22.0,
                    cr * dye_amt,
                    cg * dye_amt,
                    cb * dye_amt,
                    6.4,
                );
                self.splat(
                    0.82,
                    0.62 - sway,
                    -force,
                    -(10.0 + bass * 22.0),
                    kr * dye_amt,
                    kg * dye_amt,
                    kb * dye_amt,
                    6.4,
                );
                let cx_f = (phase * 1.4).cos() * (14.0 + mid * 34.0);
                let cy_f = (phase * 1.4).sin() * (14.0 + mid * 34.0);
                self.splat(
                    0.5,
                    0.5,
                    cx_f,
                    cy_f,
                    cb * dye_amt * 0.7,
                    cr * dye_amt * 0.7,
                    cg * dye_amt * 0.7,
                    5.2,
                );
            }
            // 2: Central Starburst Fountain (360° frequency-aimed geyser)
            2 => {
                let force = 30.0 + energy * 64.0;
                self.splat(
                    0.5,
                    0.5,
                    spec_angle.cos() * force,
                    spec_angle.sin() * force,
                    cr * (dye_amt * 1.1),
                    cg * (dye_amt * 1.1),
                    cb * (dye_amt * 1.1),
                    6.6,
                );
                self.splat(
                    0.5,
                    0.5,
                    -spec_angle.cos() * force * 0.75,
                    -spec_angle.sin() * force * 0.75,
                    kr * dye_amt,
                    kg * dye_amt,
                    kb * dye_amt,
                    5.6,
                );
            }
            // 3: Figure-8 Lemniscate Ribbon
            3 => {
                let s = angle.sin();
                let c = angle.cos();
                let denom = 1.0 + s * s;
                let lx = 0.5 + (c / denom) * 0.36;
                let ly = 0.5 + ((s * c) / denom) * 0.42;
                let force = 26.0 + mid * 56.0 + treble * 28.0;
                self.splat(
                    lx,
                    ly,
                    -s * force,
                    (c * c - s * s) * force,
                    cr * dye_amt,
                    cg * dye_amt,
                    cb * dye_amt,
                    6.4,
                );
            }
            // 4: Rising Thermal Plumes (bass / mid / treble rising fire & smoke columns)
            _ => {
                let f_l = 26.0 + bass * 60.0;
                let f_m = 24.0 + mid * 54.0;
                let f_r = 24.0 + treble * 56.0;
                let swirl = (phase * 1.2).sin() * 18.0;
                self.splat(0.26, 0.84, swirl, -f_l, cr * dye_amt, cg * dye_amt, cb * dye_amt, 6.0);
                self.splat(
                    0.50,
                    0.86,
                    -sway_sin(phase) * 20.0,
                    -f_m,
                    kr * dye_amt,
                    kg * dye_amt,
                    kb * dye_amt,
                    6.0,
                );
                self.splat(0.74, 0.84, -swirl, -f_r, cb * dye_amt, cr * dye_amt, cg * dye_amt, 6.0);
            }
        }

        // Frequency-separated beat impulse:
        // - `onset` fires a radial bass shockwave that pushes existing ink outward into crisp rings
        // - sustained heavy bass adds a directional secondary jet
        if onset {
            let sx = 0.5 + spec_angle.cos() * 0.20;
            let sy = 0.5 + spec_angle.sin() * 0.18;
            let wave_str = 36.0 + bass * 46.0;
            self.radial_pulse(sx, sy, wave_str, kr * 1.2, kg * 1.2, kb * 1.2, 10.5);
        } else if bass > 0.42 {
            let jx2 = 0.5 + spec_angle.cos() * 0.22;
            let jy2 = 0.5 + spec_angle.sin() * 0.20;
            let burst = 34.0 + bass * 54.0;
            self.splat(
                jx2,
                jy2,
                spec_angle.cos() * burst,
                spec_angle.sin() * burst,
                kr * 1.15,
                kg * 1.15,
                kb * 1.15,
                7.2,
            );
        }

        let w = self.w;
        let h = self.h;

        // 2. Semi-Lagrangian velocity advection
        let v_decay = self.vel_decay;
        advect_field(w, h, &self.vx, &self.vy, &self.vx, &mut self.vx0, dt, v_decay);
        advect_field(w, h, &self.vx, &self.vy, &self.vy, &mut self.vy0, dt, v_decay);
        self.vx.copy_from_slice(&self.vx0);
        self.vy.copy_from_slice(&self.vy0);

        // 2b. Vorticity Confinement: restores fine turbulent curls lost to numerical dissipation,
        //     scaled dynamically by `treble` so hi-hats & highs spin up crisp ink tendrils.
        let scale = self.vis_w as f32 / 96.0;
        let vort_eps = (6.5 + treble * 15.0 + mid * 2.5) * scale;
        let max_v = 82.0 * scale;
        for y in 1..(h - 1) {
            let row = y * w;
            for x in 1..(w - 1) {
                let i = row + x;
                self.curl[i] =
                    0.5 * ((self.vy[i + 1] - self.vy[i - 1]) - (self.vx[i + w] - self.vx[i - w]));
            }
        }
        for y in 2..(h - 2) {
            let row = y * w;
            for x in 2..(w - 2) {
                let i = row + x;
                let omega = self.curl[i];
                if omega.abs() < 1e-4 {
                    continue;
                }
                let dw_dx = self.curl[i + 1].abs() - self.curl[i - 1].abs();
                let dw_dy = self.curl[i + w].abs() - self.curl[i - w].abs();
                let len = (dw_dx * dw_dx + dw_dy * dw_dy).sqrt() + 1e-5;
                let nx = dw_dx / len;
                let ny = dw_dy / len;
                self.vx[i] = (self.vx[i] + ny * omega * vort_eps * dt).clamp(-max_v, max_v);
                self.vy[i] = (self.vy[i] - nx * omega * vort_eps * dt).clamp(-max_v, max_v);
            }
        }

        // Open outer boundary (far outside viewport, behind sponge margin)
        for x in 0..w {
            self.vx[x] = 0.0;
            self.vy[x] = 0.0;
            self.vx[(h - 1) * w + x] = 0.0;
            self.vy[(h - 1) * w + x] = 0.0;
        }
        for y in 0..h {
            self.vx[y * w] = 0.0;
            self.vy[y * w] = 0.0;
            self.vx[y * w + (w - 1)] = 0.0;
            self.vy[y * w + (w - 1)] = 0.0;
        }

        // 3. Divergence + Jacobi pressure solver (4 iters Normal, 7 iters Extra for tighter curls)
        let jacobi_iters = match self.quality {
            VizQuality::Normal => 4,
            VizQuality::Extra => 7,
        };
        for y in 1..(h - 1) {
            let row = y * w;
            for x in 1..(w - 1) {
                let i = row + x;
                self.div[i] =
                    -0.5 * (self.vx[i + 1] - self.vx[i - 1] + self.vy[i + w] - self.vy[i - w]);
                self.p[i] = 0.0;
            }
        }
        for _ in 0..jacobi_iters {
            for y in 1..(h - 1) {
                let row = y * w;
                for x in 1..(w - 1) {
                    let i = row + x;
                    self.p0[i] =
                        (self.div[i] + self.p[i - 1] + self.p[i + 1] + self.p[i - w] + self.p[i + w])
                            * 0.25;
                }
            }
            std::mem::swap(&mut self.p, &mut self.p0);
        }
        for y in 1..(h - 1) {
            let row = y * w;
            for x in 1..(w - 1) {
                let i = row + x;
                self.vx[i] =
                    (self.vx[i] - 0.5 * (self.p[i + 1] - self.p[i - 1])).clamp(-max_v, max_v);
                self.vy[i] =
                    (self.vy[i] - 0.5 * (self.p[i + w] - self.p[i - w])).clamp(-max_v, max_v);
            }
        }

        // 4. Advect & decay dye channels (slightly brisker decay opens clean breathing room
        //    so fresh vortices stand out naturally over translucent older trails)
        let dye_decay = (-dt * 0.92).exp();
        advect_field(w, h, &self.vx, &self.vy, &self.dye_r, &mut self.dye_r0, dt, dye_decay);
        advect_field(w, h, &self.vx, &self.vy, &self.dye_g, &mut self.dye_g0, dt, dye_decay);
        advect_field(w, h, &self.vx, &self.vy, &self.dye_b, &mut self.dye_b0, dt, dye_decay);
        self.dye_r.copy_from_slice(&self.dye_r0);
        self.dye_g.copy_from_slice(&self.dye_g0);
        self.dye_b.copy_from_slice(&self.dye_b0);

        // 5. Off-screen overscan sponge damping: absorb outgoing velocity & dye smoothly
        //    outside the visible viewport so fluid never bounces harshly off the screen edges.
        let pad_x = self.pad_x;
        let pad_y = self.pad_y;
        let vis_x1 = pad_x + self.vis_w;
        let vis_y1 = pad_y + self.vis_h;
        let max_absorb_v = 1.0 - (-dt * 4.5).exp();
        let max_absorb_d = 1.0 - (-dt * 3.8).exp();

        for y in 0..h {
            let dy_out = if y < pad_y {
                (pad_y - y) as f32 / pad_y.max(1) as f32
            } else if y >= vis_y1 {
                (y - vis_y1 + 1) as f32 / pad_y.max(1) as f32
            } else {
                0.0
            };
            let row = y * w;
            for x in 0..w {
                let dx_out = if x < pad_x {
                    (pad_x - x) as f32 / pad_x.max(1) as f32
                } else if x >= vis_x1 {
                    (x - vis_x1 + 1) as f32 / pad_x.max(1) as f32
                } else {
                    0.0
                };
                if dx_out == 0.0 && dy_out == 0.0 {
                    continue;
                }
                let t = dx_out.max(dy_out).clamp(0.0, 1.0);
                let t2 = t * t;
                let v_mul = 1.0 - t2 * max_absorb_v;
                let d_mul = 1.0 - t2 * max_absorb_d;
                let i = row + x;
                self.vx[i] *= v_mul;
                self.vy[i] *= v_mul;
                self.dye_r[i] *= d_mul;
                self.dye_g[i] *= d_mul;
                self.dye_b[i] *= d_mul;
            }
        }

        // 6. Advect passive luminous tracer particles through the live velocity field
        self.step_tracers(dt, treble);
    }
}

fn advect_field(
    w: usize,
    h: usize,
    vx: &[f32],
    vy: &[f32],
    src: &[f32],
    dst: &mut [f32],
    dt: f32,
    decay: f32,
) {
    let max_x = (w - 2) as f32;
    let max_y = (h - 2) as f32;
    for y in 1..(h - 1) {
        let row = y * w;
        for x in 1..(w - 1) {
            let i = row + x;
            let px = (x as f32 - vx[i] * dt).clamp(1.0, max_x);
            let py = (y as f32 - vy[i] * dt).clamp(1.0, max_y);
            let x0 = px.floor() as usize;
            let y0 = py.floor() as usize;
            let fx = px - x0 as f32;
            let fy = py - y0 as f32;
            let i00 = y0 * w + x0;
            let i10 = i00 + 1;
            let i01 = i00 + w;
            let i11 = i01 + 1;
            let top = src[i00] * (1.0 - fx) + src[i10] * fx;
            let bot = src[i01] * (1.0 - fx) + src[i11] * fx;
            dst[i] = (top * (1.0 - fy) + bot * fy) * decay;
        }
    }
}

fn sway_sin(p: f32) -> f32 {
    (p * 0.95).sin()
}

fn palette_weights(t: f32) -> (f32, f32, f32) {
    let a = t * 2.0 * PI;
    (
        (0.55 + 0.45 * a.cos()).clamp(0.1, 1.0),
        (0.55 + 0.45 * (a + 2.094).cos()).clamp(0.1, 1.0),
        (0.55 + 0.45 * (a + 4.188).cos()).clamp(0.1, 1.0),
    )
}

/// Lightweight render snapshot of `ReactionSim` (avoids cloning `u_next`/`v_next` every frame).
#[derive(Clone)]
pub struct ReactionSnapshot {
    pub w: usize,
    pub h: usize,
    pub quality: VizQuality,
    pub u: Vec<f32>,
    pub v: Vec<f32>,
    pub wave_r: f32,
    pub wave_strength: f32,
}

impl ReactionSnapshot {
    pub fn empty() -> Self {
        Self {
            w: 0,
            h: 0,
            quality: VizQuality::Normal,
            u: Vec::new(),
            v: Vec::new(),
            wave_r: 1.5,
            wave_strength: 0.0,
        }
    }
}

/// Gray-Scott Reaction-Diffusion chemical simulation (`U`, `V` fields) in pure Rust.
/// Combines Turing-ridge `(feed, kill)` chemistry, coverage regulation, divergence-free
/// curl drift (so edges never freeze statically), and full-screen traveling beat waves.
/// Supports dynamic quality switching (`Normal` 160×90 ↔ `Extra` 240×135) with seamless resampling.
#[derive(Clone)]
pub struct ReactionSim {
    pub w: usize,
    pub h: usize,
    pub quality: VizQuality,
    pub u: Vec<f32>,
    pub v: Vec<f32>,
    u_next: Vec<f32>,
    v_next: Vec<f32>,
    sin_x2_tbl: Vec<f32>,
    cos_x2_tbl: Vec<f32>,
    drift_y_tbl: Vec<f32>,
    sin_x5_tbl: Vec<f32>,
    cos_x5_tbl: Vec<f32>,
    nx2_tbl: Vec<f32>,
    formula: usize,
    beat_cooldown: u8,
    beat_counter: u32,
    flow_phase: f32,
    rhythm_drive: f32,
    pub wave_r: f32,
    pub wave_strength: f32,
}

impl ReactionSim {
    pub fn new() -> Self {
        let quality = VizQuality::Normal;
        let (w, h) = quality.reaction_dims();
        let len = w * h;
        let mut sim = Self {
            w,
            h,
            quality,
            u: vec![1.0; len],
            v: vec![0.0; len],
            u_next: vec![1.0; len],
            v_next: vec![0.0; len],
            sin_x2_tbl: vec![0.0; w],
            cos_x2_tbl: vec![0.0; w],
            drift_y_tbl: vec![0.0; w],
            sin_x5_tbl: vec![0.0; w],
            cos_x5_tbl: vec![0.0; w],
            nx2_tbl: vec![0.0; w],
            formula: 1, // Coral Labyrinth default
            beat_cooldown: 0,
            beat_counter: 0,
            flow_phase: 0.0,
            rhythm_drive: 0.25,
            wave_r: 1.5,
            wave_strength: 0.0,
        };
        sim.seed_pattern(1);
        sim
    }

    pub fn snapshot_into(&self, dst: &mut ReactionSnapshot) {
        dst.w = self.w;
        dst.h = self.h;
        dst.quality = self.quality;
        dst.u.clear();
        dst.u.extend_from_slice(&self.u);
        dst.v.clear();
        dst.v.extend_from_slice(&self.v);
        dst.wave_r = self.wave_r;
        dst.wave_strength = self.wave_strength;
    }

    /// Switches Reaction simulation resolution (`Normal` 160×90 ↔ `Extra` 240×135)
    /// while bilinearly resampling the live `(U, V)` fields so the pattern continues seamlessly.
    pub fn set_quality(&mut self, quality: VizQuality) {
        if self.quality == quality {
            return;
        }
        let (new_w, new_h) = quality.reaction_dims();
        let new_len = new_w * new_h;
        let mut new_u = vec![1.0_f32; new_len];
        let mut new_v = vec![0.0_f32; new_len];

        let old_w = self.w;
        let old_h = self.h;
        let sx_scale = old_w as f32 / new_w as f32;
        let sy_scale = old_h as f32 / new_h as f32;

        for y in 0..new_h {
            let sy = (y as f32 + 0.5) * sy_scale - 0.5;
            let sy_w = sy.rem_euclid(old_h as f32);
            let y0 = sy_w.floor() as usize % old_h;
            let y1 = (y0 + 1) % old_h;
            let ty = sy_w - sy_w.floor();

            for x in 0..new_w {
                let sx = (x as f32 + 0.5) * sx_scale - 0.5;
                let sx_w = sx.rem_euclid(old_w as f32);
                let x0 = sx_w.floor() as usize % old_w;
                let x1 = (x0 + 1) % old_w;
                let tx = sx_w - sx_w.floor();

                let i00 = y0 * old_w + x0;
                let i10 = y0 * old_w + x1;
                let i01 = y1 * old_w + x0;
                let i11 = y1 * old_w + x1;

                let u_top = self.u[i00] + (self.u[i10] - self.u[i00]) * tx;
                let u_bot = self.u[i01] + (self.u[i11] - self.u[i01]) * tx;
                new_u[y * new_w + x] = (u_top + (u_bot - u_top) * ty).clamp(0.0, 1.0);

                let v_top = self.v[i00] + (self.v[i10] - self.v[i00]) * tx;
                let v_bot = self.v[i01] + (self.v[i11] - self.v[i01]) * tx;
                new_v[y * new_w + x] = (v_top + (v_bot - v_top) * ty).clamp(0.0, 1.0);
            }
        }

        self.w = new_w;
        self.h = new_h;
        self.quality = quality;
        self.u = new_u;
        self.v = new_v;
        self.u_next = vec![1.0; new_len];
        self.v_next = vec![0.0; new_len];
        self.sin_x2_tbl.resize(new_w, 0.0);
        self.cos_x2_tbl.resize(new_w, 0.0);
        self.drift_y_tbl.resize(new_w, 0.0);
        self.sin_x5_tbl.resize(new_w, 0.0);
        self.cos_x5_tbl.resize(new_w, 0.0);
        self.nx2_tbl.resize(new_w, 0.0);
    }

    pub fn apply_track_seed(&mut self, seed: u64) {
        self.formula = ((seed >> 5) % 5) as usize;
        // Gently reset chemistry and seed the song's signature Turing pattern
        self.u.fill(1.0);
        self.v.fill(0.0);
        self.beat_cooldown = 0;
        self.beat_counter = 0;
        self.wave_r = 1.5;
        self.wave_strength = 0.0;
        self.seed_pattern(self.formula);
    }

    pub fn formula_label(&self) -> &'static str {
        match self.formula % 5 {
            0 => "Mitosis Cells",
            1 => "Coral Labyrinth",
            2 => "Pulsing Solitons",
            3 => "Maze Worms",
            _ => "Chaos Ripples",
        }
    }

    fn seed_pattern(&mut self, pattern: usize) {
        let w = self.w;
        let h = self.h;
        let s = w as f32 / REACT_NORMAL_W as f32;
        let r_sm = (4.0 * s).round() as usize;
        let r_md = (5.0 * s).round() as usize;
        let r_lg = (7.0 * s).round() as usize;
        match pattern % 5 {
            // 0: Mitosis — ring of dividing cell nuclei
            0 => {
                for k in 0..12 {
                    let a = (k as f32 / 12.0) * 2.0 * PI;
                    let x = (w as f32 * (0.5 + a.cos() * 0.27)) as usize;
                    let y = (h as f32 * (0.5 + a.sin() * 0.27)) as usize;
                    self.seed_circle(x, y, r_md, 0.52);
                }
            }
            // 1: Coral Labyrinth — central cross + colonies
            1 => {
                self.seed_circle(w / 2, h / 2, r_lg, 0.52);
                self.seed_circle(w / 3, h / 2, r_md, 0.50);
                self.seed_circle((w * 2) / 3, h / 2, r_md, 0.50);
                self.seed_circle(w / 2, h / 3, r_md, 0.50);
                self.seed_circle(w / 2, (h * 2) / 3, r_md, 0.50);
            }
            // 2: Pulsing Solitons — diagonal constellation
            2 => {
                for k in 1..=5 {
                    let f = k as f32 / 6.0;
                    self.seed_circle((w as f32 * f) as usize, (h as f32 * f) as usize, r_md, 0.50);
                    self.seed_circle(
                        (w as f32 * f) as usize,
                        (h as f32 * (1.0 - f)) as usize,
                        r_sm,
                        0.48,
                    );
                }
            }
            // 3: Maze Worms — twin horizontal bars
            3 => {
                for k in 0..5 {
                    let x = w / 6 + k * (w / 6);
                    self.seed_circle(x, h / 3, r_md, 0.50);
                    self.seed_circle(x, (h * 2) / 3, r_md, 0.50);
                }
            }
            // 4: Chaos Ripples — core + satellite sparks
            _ => {
                self.seed_circle(w / 2, h / 2, r_lg, 0.52);
                self.seed_circle(w / 4, h / 4, r_md, 0.48);
                self.seed_circle((w * 3) / 4, (h * 3) / 4, r_md, 0.48);
                self.seed_circle((w * 3) / 4, h / 4, r_sm, 0.48);
                self.seed_circle(w / 4, (h * 3) / 4, r_sm, 0.48);
            }
        }
    }

    fn seed_circle(&mut self, cx: usize, cy: usize, rad: usize, peak_v: f32) {
        let w = self.w;
        let h = self.h;
        let r = rad as f32;
        let r2 = (rad * rad) as isize;
        for dy in -(rad as isize)..=(rad as isize) {
            for dx in -(rad as isize)..=(rad as isize) {
                let d2 = dx * dx + dy * dy;
                if d2 <= r2 {
                    let falloff = (1.0 - (d2 as f32).sqrt() / (r + 0.75)).clamp(0.0, 1.0);
                    let x = (cx as isize + dx).rem_euclid(w as isize) as usize;
                    let y = (cy as isize + dy).rem_euclid(h as isize) as usize;
                    let i = y * w + x;
                    let target_v = peak_v * (0.55 + 0.45 * falloff);
                    self.v[i] = self.v[i].max(target_v);
                    self.u[i] = self.u[i].min((1.0 - target_v * 0.95).clamp(0.30, 1.0));
                }
            }
        }
    }

    /// Carves a soft negative pocket (`U -> 1, V -> 0`) so dense Turing patterns
    /// send fresh tendrils regrowing into the void instead of flashing white explosions.
    fn carve_circle(&mut self, cx: usize, cy: usize, rad: usize) {
        let w = self.w;
        let h = self.h;
        let r = rad as f32;
        let r2 = (rad * rad) as isize;
        for dy in -(rad as isize)..=(rad as isize) {
            for dx in -(rad as isize)..=(rad as isize) {
                let d2 = dx * dx + dy * dy;
                if d2 <= r2 {
                    let falloff = (1.0 - (d2 as f32).sqrt() / (r + 0.5)).clamp(0.0, 1.0);
                    let x = (cx as isize + dx).rem_euclid(w as isize) as usize;
                    let y = (cy as isize + dy).rem_euclid(h as isize) as usize;
                    let i = y * w + x;
                    self.v[i] *= (1.0 - falloff * 0.92).clamp(0.0, 1.0);
                    self.u[i] = (self.u[i] + (1.0 - self.u[i]) * falloff * 0.85).clamp(0.0, 1.0);
                }
            }
        }
    }

    /// Divergence-free toroidal curl advection of `(U, V)`: keeps every region of the
    /// canvas—including outer edges and corners—continuously alive, stretching and
    /// splitting Turing patterns in response to rhythm intensity without freezing.
    /// Precomputes 1D trig tables so advection stays ultra-fast even at `240×135`.
    fn advect_curl(&mut self, speed: f32) {
        if speed < 0.005 {
            return;
        }
        let w = self.w;
        let h = self.h;
        let w_f = w as f32;
        let h_f = h as f32;
        let tau_x = 2.0 * PI / w_f;
        let tau_y = 2.0 * PI / h_f;
        let p1 = self.flow_phase;
        let p2 = -self.flow_phase * 0.73;

        let is_extra = self.quality == VizQuality::Extra;
        let sin_x2_tbl = &mut self.sin_x2_tbl;
        let cos_x2_tbl = &mut self.cos_x2_tbl;
        let drift_y_tbl = &mut self.drift_y_tbl;
        let sin_x5_tbl = &mut self.sin_x5_tbl;
        let cos_x5_tbl = &mut self.cos_x5_tbl;
        if sin_x2_tbl.len() < w {
            sin_x2_tbl.resize(w, 0.0);
            cos_x2_tbl.resize(w, 0.0);
            drift_y_tbl.resize(w, 0.0);
            sin_x5_tbl.resize(w, 0.0);
            cos_x5_tbl.resize(w, 0.0);
        }
        for x in 0..w {
            let fx = x as f32 * tau_x;
            let (s, c) = (fx * 2.0 + p1).sin_cos();
            sin_x2_tbl[x] = s;
            cos_x2_tbl[x] = c;
            drift_y_tbl[x] = 0.35 * (fx - p2 * 0.5).sin();
            if is_extra {
                let (s5, c5) = (fx * 5.0 - p2 * 1.3).sin_cos();
                sin_x5_tbl[x] = s5;
                cos_x5_tbl[x] = c5;
            }
        }

        let u = &self.u;
        let v = &self.v;
        let u_next = &mut self.u_next;
        let v_next = &mut self.v_next;
        assert!(u.len() == w * h && v.len() == w * h && u_next.len() == w * h && v_next.len() == w * h);

        for y in 0..h {
            let fy = y as f32 * tau_y;
            let (sin_y2, cos_y2) = (fy * 2.0 + p2).sin_cos();
            let (sin_y5, cos_y5) = if is_extra {
                (fy * 5.0 + p1 * 1.3).sin_cos()
            } else {
                (0.0, 0.0)
            };
            let drift_x = 0.35 * (fy + p1 * 0.5).cos();
            let row = y * w;
            let yf = y as f32;

            for x in 0..w {
                // Streamfunction psi = sin(2x + p1) * sin(2y + p2) (+ fine 5x harmonic in Extra)
                // Divergence-free curl velocity: vx = d(psi)/dy, vy = -d(psi)/dx
                let mut vx = sin_x2_tbl[x] * cos_y2 + drift_x;
                let mut vy = -cos_x2_tbl[x] * sin_y2 + drift_y_tbl[x];
                if is_extra {
                    vx += 0.26 * sin_x5_tbl[x] * cos_y5;
                    vy -= 0.26 * cos_x5_tbl[x] * sin_y5;
                }
                vx *= speed;
                vy *= speed;

                // Branchless-friendly toroidal wrap (|vx|, |vy| < 1.5 << w, h) — zero rem_euclid/div!
                let mut sx = x as f32 - vx;
                if sx < 0.0 {
                    sx += w_f;
                } else if sx >= w_f {
                    sx -= w_f;
                }
                let mut sy = yf - vy;
                if sy < 0.0 {
                    sy += h_f;
                } else if sy >= h_f {
                    sy -= h_f;
                }

                let x0 = (sx as usize).min(w - 1);
                let y0 = (sy as usize).min(h - 1);
                let x1 = if x0 + 1 == w { 0 } else { x0 + 1 };
                let y1 = if y0 + 1 == h { 0 } else { y0 + 1 };
                let tx = sx - x0 as f32;
                let ty = sy - y0 as f32;

                let r0 = y0 * w;
                let r1 = y1 * w;
                let i00 = r0 + x0;
                let i10 = r0 + x1;
                let i01 = r1 + x0;
                let i11 = r1 + x1;

                let u_top = u[i00] + (u[i10] - u[i00]) * tx;
                let u_bot = u[i01] + (u[i11] - u[i01]) * tx;
                u_next[row + x] = (u_top + (u_bot - u_top) * ty).clamp(0.0, 1.0);

                let v_top = v[i00] + (v[i10] - v[i00]) * tx;
                let v_bot = v[i01] + (v[i11] - v[i01]) * tx;
                v_next[row + x] = (v_top + (v_bot - v_top) * ty).clamp(0.0, 1.0);
            }
        }
        std::mem::swap(&mut self.u, &mut self.u_next);
        std::mem::swap(&mut self.v, &mut self.v_next);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        bars: &[f32; NUM_BANDS],
        bass: f32,
        mid: f32,
        treble: f32,
        onset: bool,
        phase: f32,
        tempo_scale: f32,
    ) {
        let w = self.w;
        let h = self.h;
        let len = w * h;
        let grid_scale = w as f32 / REACT_NORMAL_W as f32;
        let tempo = tempo_scale.clamp(0.6, 1.7);
        if self.beat_cooldown > 0 {
            self.beat_cooldown -= 1;
        }

        // Fast-reacting rhythm intensity tracker: surges quickly on drops/beats,
        // relaxes smoothly on quiet verses so rhythm changes feel immediate.
        let instant_energy = (bass * 0.55 + mid * 0.30 + treble * 0.15 + if onset { 0.45 } else { 0.0 })
            .clamp(0.0, 1.2);
        let rate = if instant_energy > self.rhythm_drive { 0.28 } else { 0.06 };
        self.rhythm_drive += (instant_energy - self.rhythm_drive) * rate;

        // Advance traveling radial beat shockwave from center (0.0) all the way to corners (~1.2)
        if onset && self.wave_r > 0.35 {
            self.wave_r = 0.02;
            self.wave_strength = (0.55 + bass * 0.45).clamp(0.45, 1.0);
        } else {
            self.wave_r += 0.024 + 0.022 * tempo + self.rhythm_drive * 0.015;
            self.wave_strength *= 0.94;
            if self.wave_r > 1.45 {
                self.wave_strength = 0.0;
            }
        }

        // Gentle divergence-free curl advection across the entire canvas:
        // keeps outer edges and corners continuously flowing, stretching, and splitting!
        self.flow_phase += (0.012 + self.rhythm_drive * 0.028) * tempo;
        let curl_speed = (0.06 + self.rhythm_drive * 0.34 + if onset { 0.12 } else { 0.0 })
            * tempo
            * (0.85 + 0.15 * grid_scale);
        self.advect_curl(curl_speed.clamp(0.05, 0.58));

        // Measure current active coverage so chemistry stays in the sweet spot (18%..44%)
        // and never floods the canvas into a flat sheet.
        let active_count = self.v.iter().filter(|&&v| v > 0.14).count();
        let active_frac = active_count as f32 / len as f32;

        // 5 classic Gray-Scott Turing regimes, modulated *along* the pattern ridge
        // (paired feed + kill delta) so loud music morphs patterns without flooding.
        let (base_f, base_k) = match self.formula % 5 {
            0 => (0.029_f32, 0.0605_f32), // Mitosis Cells
            1 => (0.037_f32, 0.0600_f32), // Coral Labyrinth
            2 => (0.026_f32, 0.0595_f32), // Pulsing Solitons
            3 => (0.029_f32, 0.0570_f32), // Maze Worms
            _ => (0.030_f32, 0.0560_f32), // Chaos Ripples
        };

        let drive = (self.rhythm_drive - 0.35).clamp(-0.35, 0.80);
        let mut base_feed = base_f + drive * 0.0055;
        let mut base_kill = base_k + drive * 0.0026 + (treble - 0.35) * 0.0028;

        // Coverage feedback regulator: gently prune if too dense, nourish if too sparse
        if active_frac > 0.42 {
            let excess = active_frac - 0.42;
            base_kill += (excess * 0.024).min(0.009);
            base_feed -= (excess * 0.010).min(0.004);
        } else if active_frac < 0.18 {
            let deficit = 0.18 - active_frac;
            base_kill -= (deficit * 0.026).min(0.008);
            base_feed += (deficit * 0.018).min(0.006);
        }
        let base_feed = base_feed.clamp(0.018, 0.058);
        let base_kill = base_kill.clamp(0.050, 0.070);

        let du = 0.20_f32;
        let dv = 0.10_f32;

        // Full-screen beat sculpting (covers center, mid-field, AND outer edges/corners!):
        // Uses golden-angle + quasirandom radial sweep so perturbations never cluster only at center.
        if active_frac < 0.10 {
            let a = phase * 0.6;
            let rx1 = (w as f32 * (0.5 + a.cos() * 0.34)) as usize;
            let ry1 = (h as f32 * (0.5 + a.sin() * 0.34)) as usize;
            let rx2 = (w as f32 * (0.5 - a.cos() * 0.34)) as usize;
            let ry2 = (h as f32 * (0.5 - a.sin() * 0.34)) as usize;
            let r_seed = (5.0 * grid_scale).round() as usize;
            self.seed_circle(rx1.min(w - 1), ry1.min(h - 1), r_seed, 0.50);
            self.seed_circle(rx2.min(w - 1), ry2.min(h - 1), r_seed, 0.50);
        } else if onset && self.beat_cooldown == 0 {
            self.beat_counter = self.beat_counter.wrapping_add(1);
            let peak_ix = bars
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(i, _)| i)
                .unwrap_or(12);
            // Golden-angle spiral + alternating inner/mid/edge zones so outer areas stay active
            let golden = self.beat_counter as f32 * 2.399_963_2;
            let angle = golden + (peak_ix as f32 / NUM_BANDS as f32) * 1.2;
            let zone = match self.beat_counter % 3 {
                0 => 0.42_f32, // outer edge / corner zone
                1 => 0.29_f32, // mid-field zone
                _ => 0.15_f32, // inner zone
            };
            let rx = (w as f32 * (0.5 + angle.cos() * zone)).clamp(4.0, (w - 5) as f32) as usize;
            let ry = (h as f32 * (0.5 + angle.sin() * zone)).clamp(4.0, (h - 5) as f32) as usize;
            if active_frac > 0.32 {
                let base_r = if bass > 0.65 { 11.0 } else { 8.0 };
                self.carve_circle(rx, ry, (base_r * grid_scale).round() as usize);
            } else {
                self.seed_circle(rx, ry, (4.0 * grid_scale).round() as usize, 0.48);
            }
            self.beat_cooldown = (6.0 / tempo).round().clamp(3.0, 10.0) as u8;
        }

        // Dynamic PDE substeps scaled by BPM tempo + live rhythm drive:
        // In Extra (240×135), use a slightly larger stable timestep (`dt_pde = 1.15`) so
        // 3..6 substeps achieve the same fast growth as 4..8 while cutting PDE CPU by ~35%.
        let is_extra = self.quality == VizQuality::Extra;
        let dt_pde = if is_extra { 1.15_f32 } else { 1.0_f32 };
        let du_dt = du * dt_pde;
        let dv_dt = dv * dt_pde;
        let raw_steps = (2.0 + self.rhythm_drive * 2.8 + if onset { 1.2 } else { 0.0 }) * tempo;
        let substeps = if is_extra {
            (raw_steps.round() as usize).clamp(3, 6)
        } else {
            (raw_steps.round() as usize).clamp(2, 7)
        };

        let wave_r = self.wave_r;
        let wave_str = self.wave_strength;
        let wave_active = wave_str > 0.04;
        let wave_min_r = (wave_r - 0.14).max(0.0);
        let wave_max_r = wave_r + 0.14;
        let wave_min_r2 = wave_min_r * wave_min_r;
        let wave_max_r2 = wave_max_r * wave_max_r;
        let inv_hw = 2.0 / w as f32;
        let inv_hh = 2.0 / h as f32;

        if self.nx2_tbl.len() < w {
            self.nx2_tbl.resize(w, 0.0);
        }
        let nx2_tbl = &mut self.nx2_tbl;
        if wave_active {
            for x in 0..w {
                let nx = (x as f32 + 0.5) * inv_hw - 1.0;
                nx2_tbl[x] = nx * nx;
            }
        }

        let base_fk = base_feed + base_kill;

        for _ in 0..substeps {
            let u = &self.u;
            let v = &self.v;
            let u_next = &mut self.u_next;
            let v_next = &mut self.v_next;
            assert!(w >= 3 && u.len() == len && v.len() == len && u_next.len() == len && v_next.len() == len);

            for y in 0..h {
                let ym = if y == 0 { h - 1 } else { y - 1 };
                let yp = if y + 1 == h { 0 } else { y + 1 };
                let row = y * w;
                let row_m = ym * w;
                let row_p = yp * w;

                let u_m = &u[row_m..row_m + w];
                let u_r = &u[row..row + w];
                let u_p = &u[row_p..row_p + w];
                let v_m = &v[row_m..row_m + w];
                let v_r = &v[row..row + w];
                let v_p = &v[row_p..row_p + w];
                let un_r = &mut u_next[row..row + w];
                let vn_r = &mut v_next[row..row + w];

                let ny = (y as f32 + 0.5) * inv_hh - 1.0;
                let ny2 = ny * ny;
                let row_in_wave = wave_active && ny2 <= wave_max_r2;

                // Interior fast-path (x in 1..w-1): zero wrap branches, slice-based for LLVM optimization!
                if !row_in_wave {
                    for x in 1..(w - 1) {
                        let xm = x - 1;
                        let xp = x + 1;
                        let u_c = u_r[x];
                        let v_c = v_r[x];

                        let lap_u = (u_r[xm] + u_r[xp] + u_m[x] + u_p[x]) * 0.2
                            + (u_m[xm] + u_m[xp] + u_p[xm] + u_p[xp]) * 0.05
                            - u_c;
                        let lap_v = (v_r[xm] + v_r[xp] + v_m[x] + v_p[x]) * 0.2
                            + (v_m[xm] + v_m[xp] + v_p[xm] + v_p[xp]) * 0.05
                            - v_c;

                        let uvv = u_c * v_c * v_c;
                        un_r[x] = (u_c + du_dt * lap_u + (-uvv + base_feed * (1.0 - u_c)) * dt_pde)
                            .clamp(0.0, 1.0);
                        vn_r[x] = (v_c + dv_dt * lap_v + (uvv - base_fk * v_c) * dt_pde)
                            .clamp(0.0, 1.0);
                    }
                } else {
                    for x in 1..(w - 1) {
                        let xm = x - 1;
                        let xp = x + 1;
                        let dist2 = nx2_tbl[x] + ny2;
                        let (feed, fk) = if dist2 >= wave_min_r2 && dist2 <= wave_max_r2 {
                            let band =
                                (1.0 - ((dist2.sqrt() - wave_r).abs() / 0.14)).clamp(0.0, 1.0);
                            let w_mod = band * band * wave_str;
                            let f = (base_feed + w_mod * 0.0045).clamp(0.018, 0.062);
                            let k = (base_kill - w_mod * 0.0025).clamp(0.048, 0.070);
                            (f, f + k)
                        } else {
                            (base_feed, base_fk)
                        };

                        let u_c = u_r[x];
                        let v_c = v_r[x];

                        let lap_u = (u_r[xm] + u_r[xp] + u_m[x] + u_p[x]) * 0.2
                            + (u_m[xm] + u_m[xp] + u_p[xm] + u_p[xp]) * 0.05
                            - u_c;
                        let lap_v = (v_r[xm] + v_r[xp] + v_m[x] + v_p[x]) * 0.2
                            + (v_m[xm] + v_m[xp] + v_p[xm] + v_p[xp]) * 0.05
                            - v_c;

                        let uvv = u_c * v_c * v_c;
                        un_r[x] = (u_c + du_dt * lap_u + (-uvv + feed * (1.0 - u_c)) * dt_pde)
                            .clamp(0.0, 1.0);
                        vn_r[x] = (v_c + dv_dt * lap_v + (uvv - fk * v_c) * dt_pde)
                            .clamp(0.0, 1.0);
                    }
                }

                // Toroidal wrap columns (x = 0 and x = w - 1)
                for &(x, xm, xp) in &[(0_usize, w - 1, 1_usize), (w - 1, w - 2, 0_usize)] {
                    let u_c = u_r[x];
                    let v_c = v_r[x];
                    let lap_u = (u_r[xm] + u_r[xp] + u_m[x] + u_p[x]) * 0.2
                        + (u_m[xm] + u_m[xp] + u_p[xm] + u_p[xp]) * 0.05
                        - u_c;
                    let lap_v = (v_r[xm] + v_r[xp] + v_m[x] + v_p[x]) * 0.2
                        + (v_m[xm] + v_m[xp] + v_p[xm] + v_p[xp]) * 0.05
                        - v_c;
                    let uvv = u_c * v_c * v_c;
                    un_r[x] = (u_c + du_dt * lap_u + (-uvv + base_feed * (1.0 - u_c)) * dt_pde)
                        .clamp(0.0, 1.0);
                    vn_r[x] = (v_c + dv_dt * lap_v + (uvv - base_fk * v_c) * dt_pde)
                        .clamp(0.0, 1.0);
                }
            }
            std::mem::swap(&mut self.u, &mut self.u_next);
            std::mem::swap(&mut self.v, &mut self.v_next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fluid_sim_advects_and_stays_finite() {
        let mut fluid = FluidSim::new();
        let bars = [0.5_f32; NUM_BANDS];
        for i in 0..10 {
            fluid.step(&bars, 0.7, 0.5, 0.4, 0.4, i % 3 == 0, i as f32 * 0.1, 1.0, 0.016);
        }
        assert!(fluid.dye_r.iter().all(|v| v.is_finite()));
        assert!(fluid.dye_r.iter().any(|&v| v > 0.05));
    }

    #[test]
    fn fluid_crossfire_stays_alive_and_does_not_cancel_out() {
        let mut fluid = FluidSim::new();
        fluid.apply_track_seed(1 << 3); // selects formula 1 = Crossfire
        assert_eq!(fluid.formula_label(), "Crossfire");
        let bars = [0.75_f32; NUM_BANDS];
        for i in 0..120 {
            fluid.step(&bars, 0.85, 0.65, 0.55, 0.5, i % 6 == 0, i as f32 * 0.08, 1.15, 0.022);
        }
        assert!(fluid.dye_r.iter().all(|v| v.is_finite()));
        let active_cells = fluid
            .dye_r
            .iter()
            .zip(fluid.dye_g.iter())
            .zip(fluid.dye_b.iter())
            .filter(|((&r, &g), &b)| (r + g + b) * 0.46 > 0.045)
            .count();
        assert!(active_cells > 200, "Crossfire should keep >200 active ink cells, got {active_cells}");
    }

    #[test]
    fn fluid_sim_switches_normal_and_extra_quality_seamlessly() {
        let mut fluid = FluidSim::new();
        assert_eq!((fluid.vis_w, fluid.vis_h), (FLUID_NORMAL_VIS_W, FLUID_NORMAL_VIS_H));
        let bars = [0.6_f32; NUM_BANDS];
        for i in 0..15 {
            fluid.step(&bars, 0.7, 0.5, 0.4, 0.4, i % 4 == 0, i as f32 * 0.1, 1.0, 0.016);
        }
        let snap_normal = fluid.snapshot();
        assert_eq!(snap_normal.dye_r.len(), FLUID_NORMAL_VIS_W * FLUID_NORMAL_VIS_H);
        assert!(snap_normal.dye_r.iter().any(|&v| v > 0.05));

        fluid.set_quality(VizQuality::Extra);
        assert_eq!((fluid.vis_w, fluid.vis_h), (FLUID_EXTRA_VIS_W, FLUID_EXTRA_VIS_H));
        fluid.step(&bars, 0.7, 0.5, 0.4, 0.4, true, 1.8, 1.1, 0.016);
        let snap_extra = fluid.snapshot();
        assert_eq!(snap_extra.dye_r.len(), FLUID_EXTRA_VIS_W * FLUID_EXTRA_VIS_H);
        assert!(snap_extra.dye_r.iter().all(|v| v.is_finite()));
        assert!(snap_extra.dye_r.iter().any(|&v| v > 0.05));
        assert!(snap_extra
            .tracers
            .iter()
            .all(|t| t.x.is_finite() && t.y.is_finite() && t.speed.is_finite()));
        assert!(snap_extra.tracers.iter().any(|t| t.speed > 0.01));

        fluid.set_quality(VizQuality::Normal);
        assert_eq!((fluid.vis_w, fluid.vis_h), (FLUID_NORMAL_VIS_W, FLUID_NORMAL_VIS_H));
        assert!(fluid.dye_r.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn reaction_sim_evolves_chemical_field() {
        let mut react = ReactionSim::new();
        let bars = [0.4_f32; NUM_BANDS];
        for i in 0..10 {
            react.step(&bars, 0.6, 0.4, 0.3, i == 0, i as f32 * 0.1, 1.0);
        }
        assert!(react.v.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
        assert!(react.v.iter().any(|&v| v > 0.1));
    }

    #[test]
    fn reaction_sim_stays_in_turing_band_under_loud_audio() {
        let bars = [0.85_f32; NUM_BANDS];
        for formula_ix in 0..5_u64 {
            for tempo_scale in [0.70_f32, 1.45_f32] {
                let mut react = ReactionSim::new();
                react.apply_track_seed(formula_ix << 5);
                for i in 0..180 {
                    react.step(&bars, 0.90, 0.75, 0.65, i % 8 == 0, i as f32 * 0.07, tempo_scale);
                }
                let active =
                    react.v.iter().filter(|&&v| v > 0.14).count() as f32 / (react.w * react.h) as f32;
                assert!(
                    active > 0.05 && active < 0.75,
                    "Formula {} (tempo {:.2}x) coverage out of Turing band: {:.2}%",
                    react.formula_label(),
                    tempo_scale,
                    active * 100.0
                );
            }
        }
    }

    #[test]
    fn reaction_sim_switches_normal_and_extra_quality_seamlessly() {
        let mut react = ReactionSim::new();
        assert_eq!((react.w, react.h), (REACT_NORMAL_W, REACT_NORMAL_H));
        let bars = [0.6_f32; NUM_BANDS];
        for i in 0..20 {
            react.step(&bars, 0.7, 0.5, 0.4, i % 5 == 0, i as f32 * 0.1, 1.0);
        }
        react.set_quality(VizQuality::Extra);
        assert_eq!((react.w, react.h), (REACT_EXTRA_W, REACT_EXTRA_H));
        assert!(react.v.iter().any(|&v| v > 0.15));
        react.step(&bars, 0.7, 0.5, 0.4, true, 2.5, 1.1);
        assert!(react.v.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
        react.set_quality(VizQuality::Normal);
        assert_eq!((react.w, react.h), (REACT_NORMAL_W, REACT_NORMAL_H));
        assert!(react.v.iter().any(|&v| v > 0.15));
    }
}
