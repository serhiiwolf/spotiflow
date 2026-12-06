use crate::audio_viz::NUM_BANDS;
use std::f32::consts::PI;

pub const FLUID_W: usize = 32;
pub const FLUID_H: usize = 18;
pub const FLUID_LEN: usize = FLUID_W * FLUID_H;

pub const REACT_W: usize = 42;
pub const REACT_H: usize = 24;
pub const REACT_LEN: usize = REACT_W * REACT_H;

pub const SPEC_COLS: usize = 64;
pub const SPEC_ROWS: usize = 24;

/// Stam Stable Fluids (2D incompressible Navier-Stokes + dye advection) in pure Rust.
/// Runs only when `VizMode::Fluid` is active (< 0.4ms/frame).
#[derive(Clone)]
pub struct FluidSim {
    vx: Vec<f32>,
    vy: Vec<f32>,
    vx0: Vec<f32>,
    vy0: Vec<f32>,
    div: Vec<f32>,
    p: Vec<f32>,
    p0: Vec<f32>,
    pub dye_r: Vec<f32>,
    pub dye_g: Vec<f32>,
    pub dye_b: Vec<f32>,
    dye_r0: Vec<f32>,
    dye_g0: Vec<f32>,
    dye_b0: Vec<f32>,
}

impl FluidSim {
    pub fn new() -> Self {
        let mut sim = Self {
            vx: vec![0.0; FLUID_LEN],
            vy: vec![0.0; FLUID_LEN],
            vx0: vec![0.0; FLUID_LEN],
            vy0: vec![0.0; FLUID_LEN],
            div: vec![0.0; FLUID_LEN],
            p: vec![0.0; FLUID_LEN],
            p0: vec![0.0; FLUID_LEN],
            dye_r: vec![0.0; FLUID_LEN],
            dye_g: vec![0.0; FLUID_LEN],
            dye_b: vec![0.0; FLUID_LEN],
            dye_r0: vec![0.0; FLUID_LEN],
            dye_g0: vec![0.0; FLUID_LEN],
            dye_b0: vec![0.0; FLUID_LEN],
        };
        // Seed gentle initial ink swirl so opening Fluid mode looks alive immediately
        sim.splat(0.35, 0.50, 9.0, -5.0, 0.9, 0.7, 0.3, 4.0);
        sim.splat(0.65, 0.50, -9.0, 5.0, 0.3, 0.85, 0.7, 4.0);
        sim
    }

    #[allow(clippy::too_many_arguments)]
    fn splat(&mut self, nx: f32, ny: f32, fx: f32, fy: f32, r: f32, g: f32, b: f32, rad: f32) {
        let cx = nx * (FLUID_W - 1) as f32;
        let cy = ny * (FLUID_H - 1) as f32;
        let r2 = rad * rad;
        let x0 = ((cx - rad * 1.6).floor() as isize).max(1) as usize;
        let x1 = ((cx + rad * 1.6).ceil() as isize).min((FLUID_W - 2) as isize) as usize;
        let y0 = ((cy - rad * 1.6).floor() as isize).max(1) as usize;
        let y1 = ((cy + rad * 1.6).ceil() as isize).min((FLUID_H - 2) as isize) as usize;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                let d2 = dx * dx + dy * dy;
                let w = (-d2 / r2).exp();
                if w > 0.01 {
                    let i = y * FLUID_W + x;
                    self.vx[i] += fx * w;
                    self.vy[i] += fy * w;
                    self.dye_r[i] = (self.dye_r[i] + r * w).min(1.6);
                    self.dye_g[i] = (self.dye_g[i] + g * w).min(1.6);
                    self.dye_b[i] = (self.dye_b[i] + b * w).min(1.6);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        bars: &[f32; NUM_BANDS],
        bass: f32,
        mid: f32,
        centroid: f32,
        onset: bool,
        phase: f32,
        dt: f32,
    ) {
        let dt = dt.clamp(0.008, 0.04);

        // 1. Audio-driven ink splats (continuous ambient emitters + explosive kick bursts)
        let angle = phase * 0.85;
        let peak_band = bars
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i as f32 / NUM_BANDS as f32)
            .unwrap_or(0.3);
        let spec_angle = peak_band * 2.0 * PI + phase * 0.4;

        // Centroid-shifted RGB palette weights (mapped to theme accents during rendering)
        let (cr, cg, cb) = palette_weights(centroid);
        let energy = (bass * 0.65 + mid * 0.35).clamp(0.05, 1.0);

        // Two orbiting spectral jets
        let jx1 = 0.5 + angle.cos() * 0.28;
        let jy1 = 0.5 + angle.sin() * 0.24;
        let force = 12.0 + energy * 34.0;
        self.splat(
            jx1,
            jy1,
            -angle.sin() * force,
            angle.cos() * force,
            cr * (0.28 + energy * 0.7),
            cg * (0.28 + energy * 0.7),
            cb * (0.28 + energy * 0.7),
            2.8,
        );

        if onset || bass > 0.42 {
            let jx2 = 0.5 + spec_angle.cos() * 0.22;
            let jy2 = 0.5 + spec_angle.sin() * 0.20;
            let burst = 28.0 + bass * 55.0;
            let (kr, kg, kb) = palette_weights((centroid + 0.38).fract());
            self.splat(
                jx2,
                jy2,
                spec_angle.cos() * burst,
                spec_angle.sin() * burst,
                kr * 1.1,
                kg * 1.1,
                kb * 1.1,
                3.6,
            );
        }

        // 2. Semi-Lagrangian velocity advection
        advect_field(&self.vx, &self.vy, &self.vx, &mut self.vx0, dt, 0.975);
        advect_field(&self.vx, &self.vy, &self.vy, &mut self.vy0, dt, 0.975);
        self.vx.copy_from_slice(&self.vx0);
        self.vy.copy_from_slice(&self.vy0);

        // 3. Divergence + Jacobi pressure solver (5 iterations -> incompressible swirling curls!)
        for y in 1..(FLUID_H - 1) {
            for x in 1..(FLUID_W - 1) {
                let i = y * FLUID_W + x;
                self.div[i] = -0.5
                    * (self.vx[i + 1] - self.vx[i - 1]
                        + self.vy[i + FLUID_W]
                        - self.vy[i - FLUID_W]);
                self.p[i] = 0.0;
            }
        }
        for _ in 0..5 {
            for y in 1..(FLUID_H - 1) {
                for x in 1..(FLUID_W - 1) {
                    let i = y * FLUID_W + x;
                    self.p0[i] = (self.div[i]
                        + self.p[i - 1]
                        + self.p[i + 1]
                        + self.p[i - FLUID_W]
                        + self.p[i + FLUID_W])
                        * 0.25;
                }
            }
            std::mem::swap(&mut self.p, &mut self.p0);
        }
        for y in 1..(FLUID_H - 1) {
            for x in 1..(FLUID_W - 1) {
                let i = y * FLUID_W + x;
                self.vx[i] -= 0.5 * (self.p[i + 1] - self.p[i - 1]);
                self.vy[i] -= 0.5 * (self.p[i + FLUID_W] - self.p[i - FLUID_W]);
            }
        }

        // 4. Advect & decay dye channels
        let dye_decay = (-dt * 0.95).exp();
        advect_field(&self.vx, &self.vy, &self.dye_r, &mut self.dye_r0, dt, dye_decay);
        advect_field(&self.vx, &self.vy, &self.dye_g, &mut self.dye_g0, dt, dye_decay);
        advect_field(&self.vx, &self.vy, &self.dye_b, &mut self.dye_b0, dt, dye_decay);
        self.dye_r.copy_from_slice(&self.dye_r0);
        self.dye_g.copy_from_slice(&self.dye_g0);
        self.dye_b.copy_from_slice(&self.dye_b0);
    }
}

fn advect_field(
    vx: &[f32],
    vy: &[f32],
    src: &[f32],
    dst: &mut [f32],
    dt: f32,
    decay: f32,
) {
    let max_x = (FLUID_W - 2) as f32;
    let max_y = (FLUID_H - 2) as f32;
    for y in 1..(FLUID_H - 1) {
        for x in 1..(FLUID_W - 1) {
            let i = y * FLUID_W + x;
            let px = (x as f32 - vx[i] * dt).clamp(1.0, max_x);
            let py = (y as f32 - vy[i] * dt).clamp(1.0, max_y);
            let x0 = px.floor() as usize;
            let y0 = py.floor() as usize;
            let fx = px - x0 as f32;
            let fy = py - y0 as f32;
            let i00 = y0 * FLUID_W + x0;
            let i10 = i00 + 1;
            let i01 = i00 + FLUID_W;
            let i11 = i01 + 1;
            let top = src[i00] * (1.0 - fx) + src[i10] * fx;
            let bot = src[i01] * (1.0 - fx) + src[i11] * fx;
            dst[i] = (top * (1.0 - fy) + bot * fy) * decay;
        }
    }
}

fn palette_weights(t: f32) -> (f32, f32, f32) {
    let a = t * 2.0 * PI;
    (
        (0.55 + 0.45 * a.cos()).clamp(0.1, 1.0),
        (0.55 + 0.45 * (a + 2.094).cos()).clamp(0.1, 1.0),
        (0.55 + 0.45 * (a + 4.188).cos()).clamp(0.1, 1.0),
    )
}

/// Gray-Scott Reaction-Diffusion chemical simulation (`U`, `V` fields) in pure Rust.
/// Audio modulates `feed` (bass) & `kill` (treble) and seeds new `V` nuclei on kicks.
#[derive(Clone)]
pub struct ReactionSim {
    u: Vec<f32>,
    pub v: Vec<f32>,
    u_next: Vec<f32>,
    v_next: Vec<f32>,
}

impl ReactionSim {
    pub fn new() -> Self {
        let mut sim = Self {
            u: vec![1.0; REACT_LEN],
            v: vec![0.0; REACT_LEN],
            u_next: vec![1.0; REACT_LEN],
            v_next: vec![0.0; REACT_LEN],
        };
        // Seed initial Turing coral nuclei so the field has living structures immediately
        sim.seed_circle(REACT_W / 2, REACT_H / 2, 4);
        sim.seed_circle(REACT_W / 3, REACT_H / 2, 3);
        sim.seed_circle((REACT_W * 2) / 3, REACT_H / 2, 3);
        sim
    }

    fn seed_circle(&mut self, cx: usize, cy: usize, rad: usize) {
        let r2 = (rad * rad) as isize;
        for dy in -(rad as isize)..=(rad as isize) {
            for dx in -(rad as isize)..=(rad as isize) {
                if dx * dx + dy * dy <= r2 {
                    let x = (cx as isize + dx).rem_euclid(REACT_W as isize) as usize;
                    let y = (cy as isize + dy).rem_euclid(REACT_H as isize) as usize;
                    let i = y * REACT_W + x;
                    self.u[i] = 0.25;
                    self.v[i] = 0.85;
                }
            }
        }
    }

    pub fn step(
        &mut self,
        bars: &[f32; NUM_BANDS],
        bass: f32,
        treble: f32,
        onset: bool,
        phase: f32,
    ) {
        // Modulate Gray-Scott chemistry with music:
        // bass -> feed (growth), treble -> kill (branching/dissolution)
        let feed = 0.030 + bass * 0.026;
        let kill = 0.056 + treble * 0.008;
        let du = 0.205_f32;
        let dv = 0.102_f32;

        // Seed fresh chemical nuclei on kicks/beats or if total V drops too low
        let v_sum: f32 = self.v.iter().sum();
        if onset || v_sum < 18.0 {
            let peak_ix = bars
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(i, _)| i)
                .unwrap_or(12);
            let angle = (peak_ix as f32 / NUM_BANDS as f32) * 2.0 * PI + phase * 0.7;
            let rx = (REACT_W as f32 * (0.5 + angle.cos() * 0.30)) as usize;
            let ry = (REACT_H as f32 * (0.5 + angle.sin() * 0.28)) as usize;
            self.seed_circle(rx.min(REACT_W - 1), ry.min(REACT_H - 1), 3);
        }

        // 3 finite-difference PDE substeps per frame for lively organic growth
        for _ in 0..3 {
            for y in 0..REACT_H {
                let ym = if y == 0 { REACT_H - 1 } else { y - 1 };
                let yp = if y + 1 == REACT_H { 0 } else { y + 1 };
                let row = y * REACT_W;
                let row_m = ym * REACT_W;
                let row_p = yp * REACT_W;

                for x in 0..REACT_W {
                    let xm = if x == 0 { REACT_W - 1 } else { x - 1 };
                    let xp = if x + 1 == REACT_W { 0 } else { x + 1 };
                    let i = row + x;

                    let u_c = self.u[i];
                    let v_c = self.v[i];

                    let lap_u = self.u[row + xm] * 0.2
                        + self.u[row + xp] * 0.2
                        + self.u[row_m + x] * 0.2
                        + self.u[row_p + x] * 0.2
                        + self.u[row_m + xm] * 0.05
                        + self.u[row_m + xp] * 0.05
                        + self.u[row_p + xm] * 0.05
                        + self.u[row_p + xp] * 0.05
                        - u_c;

                    let lap_v = self.v[row + xm] * 0.2
                        + self.v[row + xp] * 0.2
                        + self.v[row_m + x] * 0.2
                        + self.v[row_p + x] * 0.2
                        + self.v[row_m + xm] * 0.05
                        + self.v[row_m + xp] * 0.05
                        + self.v[row_p + xm] * 0.05
                        + self.v[row_p + xp] * 0.05
                        - v_c;

                    let uvv = u_c * v_c * v_c;
                    self.u_next[i] = (u_c + du * lap_u - uvv + feed * (1.0 - u_c)).clamp(0.0, 1.0);
                    self.v_next[i] =
                        (v_c + dv * lap_v + uvv - (feed + kill) * v_c).clamp(0.0, 1.0);
                }
            }
            std::mem::swap(&mut self.u, &mut self.u_next);
            std::mem::swap(&mut self.v, &mut self.v_next);
        }
    }
}

/// Scrolling time × frequency spectrogram waterfall ring buffer (`SPEC_COLS × SPEC_ROWS`).
#[derive(Clone)]
pub struct SpectrogramBuf {
    cols: Vec<[f32; SPEC_ROWS]>,
    head: usize,
}

impl SpectrogramBuf {
    pub fn new() -> Self {
        Self {
            cols: vec![[0.0; SPEC_ROWS]; SPEC_COLS],
            head: 0,
        }
    }

    pub fn push_from_bars(&mut self, bars: &[f32; NUM_BANDS]) {
        let mut col = [0.0_f32; SPEC_ROWS];
        for r in 0..SPEC_ROWS {
            let b0 = (r * NUM_BANDS) / SPEC_ROWS;
            let b1 = (((r + 1) * NUM_BANDS) / SPEC_ROWS).max(b0 + 1).min(NUM_BANDS);
            let mut sum = 0.0;
            for b in b0..b1 {
                sum += bars[b];
            }
            col[r] = (sum / (b1 - b0) as f32).clamp(0.0, 1.0);
        }
        self.cols[self.head] = col;
        self.head = (self.head + 1) % SPEC_COLS;
    }

    /// Returns column `0..SPEC_COLS` in chronological left-to-right order (oldest at 0, newest at SPEC_COLS-1).
    #[inline]
    pub fn column(&self, chronological_ix: usize) -> &[f32; SPEC_ROWS] {
        &self.cols[(self.head + chronological_ix) % SPEC_COLS]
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
            fluid.step(&bars, 0.7, 0.5, 0.4, i % 3 == 0, i as f32 * 0.1, 0.016);
        }
        assert!(fluid.dye_r.iter().all(|v| v.is_finite()));
        assert!(fluid.dye_r.iter().any(|&v| v > 0.05));
    }

    #[test]
    fn reaction_sim_evolves_chemical_field() {
        let mut react = ReactionSim::new();
        let bars = [0.4_f32; NUM_BANDS];
        for i in 0..10 {
            react.step(&bars, 0.6, 0.3, i == 0, i as f32 * 0.1);
        }
        assert!(react.v.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
        assert!(react.v.iter().any(|&v| v > 0.1));
    }
}
