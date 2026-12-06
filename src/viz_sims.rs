use crate::audio_viz::NUM_BANDS;
use std::f32::consts::PI;

pub const FLUID_W: usize = 80;
pub const FLUID_H: usize = 45;
pub const FLUID_LEN: usize = FLUID_W * FLUID_H;

pub const REACT_W: usize = 68;
pub const REACT_H: usize = 38;
pub const REACT_LEN: usize = REACT_W * REACT_H;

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
    formula: usize,
    hue_shift: f32,
    vel_decay: f32,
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
            formula: 0,
            hue_shift: 0.0,
            vel_decay: 0.975,
        };
        // Seed gentle initial ink swirl so opening Fluid mode looks alive immediately
        sim.splat(0.35, 0.50, 22.0, -12.0, 0.9, 0.7, 0.3, 8.5);
        sim.splat(0.65, 0.50, -22.0, 12.0, 0.3, 0.85, 0.7, 8.5);
        sim
    }

    pub fn apply_track_seed(&mut self, seed: u64) {
        self.formula = ((seed >> 3) % 5) as usize;
        self.hue_shift = ((seed >> 11) & 0xFF) as f32 / 255.0;
        self.vel_decay = 0.962 + (((seed >> 19) & 0x1F) as f32 / 31.0) * 0.024;
        // Softly dim old ink and introduce a fresh signature splash for the new song
        for i in 0..FLUID_LEN {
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
                    self.vx[i] = (self.vx[i] + fx * w).clamp(-75.0, 75.0);
                    self.vy[i] = (self.vy[i] + fy * w).clamp(-75.0, 75.0);
                    self.dye_r[i] = (self.dye_r[i] + r * w).min(1.8);
                    self.dye_g[i] = (self.dye_g[i] + g * w).min(1.8);
                    self.dye_b[i] = (self.dye_b[i] + b * w).min(1.8);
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
        treble: f32,
        centroid: f32,
        onset: bool,
        phase: f32,
        dt: f32,
    ) {
        let dt = dt.clamp(0.008, 0.04);

        // 1. Song-adaptive ink emitter formula (5 distinct Navier-Stokes flow dynamics)
        let angle = phase * 0.85;
        let peak_band = bars
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i as f32 / NUM_BANDS as f32)
            .unwrap_or(0.3);
        let spec_angle = peak_band * 2.0 * PI + phase * 0.4;

        let hue = (centroid + self.hue_shift).fract();
        let (cr, cg, cb) = palette_weights(hue);
        let (kr, kg, kb) = palette_weights((hue + 0.38).fract());
        let energy = (bass * 0.65 + mid * 0.35).clamp(0.08, 1.0);
        let dye_amt = 0.40 + energy * 0.95;

        match self.formula % 5 {
            // 0: Orbital Twin Jets (scaled for high-res 80×45 grid)
            0 => {
                let jx1 = 0.5 + angle.cos() * 0.28;
                let jy1 = 0.5 + angle.sin() * 0.24;
                let force = 26.0 + energy * 64.0;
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
            // 1: Offset Tangential Crossfire (sheared jets that spin up a massive central vortex
            // instead of cancelling head-on!)
            1 => {
                let force = 24.0 + energy * 48.0;
                let sway = (phase * 0.75).sin() * 0.08;
                // Left jet fires upper-right, right jet fires lower-left -> continuous Kelvin-Helmholtz swirl!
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
                // Center counter-swirl keeps ink churning vividly in the middle
                let cx_f = (phase * 1.4).cos() * (14.0 + mid * 34.0);
                let cy_f = (phase * 1.4).sin() * (14.0 + mid * 34.0);
                self.splat(0.5, 0.5, cx_f, cy_f, cb * dye_amt * 0.7, cr * dye_amt * 0.7, cg * dye_amt * 0.7, 5.2);
            }
            // 2: Central Starburst Fountain (360° frequency-aimed geyser)
            2 => {
                let force = 32.0 + energy * 68.0;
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
                let force = 28.0 + mid * 58.0 + treble * 30.0;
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
                let f_l = 26.0 + bass * 64.0;
                let f_m = 24.0 + mid * 58.0;
                let f_r = 24.0 + treble * 60.0;
                let swirl = (phase * 1.2).sin() * 18.0;
                self.splat(0.26, 0.84, swirl, -f_l, cr * dye_amt, cg * dye_amt, cb * dye_amt, 6.0);
                self.splat(0.50, 0.86, -sway_sin(phase) * 20.0, -f_m, kr * dye_amt, kg * dye_amt, kb * dye_amt, 6.0);
                self.splat(0.74, 0.84, -swirl, -f_r, cb * dye_amt, cr * dye_amt, cg * dye_amt, 6.0);
            }
        }

        if onset || bass > 0.38 {
            let jx2 = 0.5 + spec_angle.cos() * 0.22;
            let jy2 = 0.5 + spec_angle.sin() * 0.20;
            let burst = 44.0 + bass * 68.0;
            self.splat(
                jx2,
                jy2,
                spec_angle.cos() * burst,
                spec_angle.sin() * burst,
                kr * 1.25,
                kg * 1.25,
                kb * 1.25,
                7.6,
            );
        }

        // 2. Semi-Lagrangian velocity advection + soft wall reflection so ink swirls back in
        let v_decay = self.vel_decay;
        advect_field(&self.vx, &self.vy, &self.vx, &mut self.vx0, dt, v_decay);
        advect_field(&self.vx, &self.vy, &self.vy, &mut self.vy0, dt, v_decay);
        self.vx.copy_from_slice(&self.vx0);
        self.vy.copy_from_slice(&self.vy0);

        for x in 0..FLUID_W {
            self.vy[x] = 0.0;
            self.vy[(FLUID_H - 1) * FLUID_W + x] = 0.0;
        }
        for y in 0..FLUID_H {
            self.vx[y * FLUID_W] = 0.0;
            self.vx[y * FLUID_W + (FLUID_W - 1)] = 0.0;
        }

        // 3. Divergence + Jacobi pressure solver (3 iterations -> fast, silky incompressible curls!)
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
        for _ in 0..3 {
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

        // 4. Advect & decay dye channels (gentle decay so rich ink swirls linger on screen)
        let dye_decay = (-dt * 0.65).exp();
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

/// Gray-Scott Reaction-Diffusion chemical simulation (`U`, `V` fields) in pure Rust.
/// Audio modulates `feed` (bass) & `kill` (treble) and seeds new `V` nuclei on kicks.
#[derive(Clone)]
pub struct ReactionSim {
    u: Vec<f32>,
    pub v: Vec<f32>,
    u_next: Vec<f32>,
    v_next: Vec<f32>,
    formula: usize,
}

impl ReactionSim {
    pub fn new() -> Self {
        let mut sim = Self {
            u: vec![1.0; REACT_LEN],
            v: vec![0.0; REACT_LEN],
            u_next: vec![1.0; REACT_LEN],
            v_next: vec![0.0; REACT_LEN],
            formula: 1, // Coral Labyrinth default
        };
        sim.seed_pattern(1);
        sim
    }

    pub fn apply_track_seed(&mut self, seed: u64) {
        self.formula = ((seed >> 5) % 5) as usize;
        // Gently reset chemistry and seed the song's signature Turing pattern
        self.u.fill(1.0);
        self.v.fill(0.0);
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
        match pattern % 5 {
            // 0: Mitosis — ring of dividing cell nuclei
            0 => {
                for k in 0..6 {
                    let a = (k as f32 / 6.0) * 2.0 * PI;
                    let x = (REACT_W as f32 * (0.5 + a.cos() * 0.24)) as usize;
                    let y = (REACT_H as f32 * (0.5 + a.sin() * 0.24)) as usize;
                    self.seed_circle(x, y, 4);
                }
            }
            // 1: Coral Labyrinth — central cross of colonies
            1 => {
                self.seed_circle(REACT_W / 2, REACT_H / 2, 6);
                self.seed_circle(REACT_W / 3, REACT_H / 2, 4);
                self.seed_circle((REACT_W * 2) / 3, REACT_H / 2, 4);
                self.seed_circle(REACT_W / 2, REACT_H / 3, 4);
                self.seed_circle(REACT_W / 2, (REACT_H * 2) / 3, 4);
            }
            // 2: Pulsing Solitons — diagonal constellation
            2 => {
                for k in 1..=5 {
                    let f = k as f32 / 6.0;
                    self.seed_circle((REACT_W as f32 * f) as usize, (REACT_H as f32 * f) as usize, 4);
                    self.seed_circle((REACT_W as f32 * f) as usize, (REACT_H as f32 * (1.0 - f)) as usize, 3);
                }
            }
            // 3: Maze Worms — twin horizontal bars
            3 => {
                for k in 0..5 {
                    let x = REACT_W / 6 + k * (REACT_W / 6);
                    self.seed_circle(x, REACT_H / 3, 4);
                    self.seed_circle(x, (REACT_H * 2) / 3, 4);
                }
            }
            // 4: Chaos Ripples — dense core + satellite sparks
            _ => {
                self.seed_circle(REACT_W / 2, REACT_H / 2, 7);
                self.seed_circle(REACT_W / 4, REACT_H / 4, 4);
                self.seed_circle((REACT_W * 3) / 4, (REACT_H * 3) / 4, 4);
            }
        }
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
        mid: f32,
        treble: f32,
        onset: bool,
        phase: f32,
    ) {
        // Song-adaptive Gray-Scott chemistry: each song picks one of 5 classic Turing regimes
        // with distinct (feed, kill) response curves to bass, mid, and treble!
        let (feed, kill) = match self.formula % 5 {
            // 0: Mitosis (dividing cells)
            0 => (0.032 + bass * 0.014, 0.062 + treble * 0.004),
            // 1: Coral Labyrinth (branching organic reefs)
            1 => (0.044 + bass * 0.020, 0.059 + treble * 0.006),
            // 2: Pulsing Solitons (bioluminescent drifting spots)
            2 => (0.026 + mid * 0.016, 0.059 + treble * 0.005),
            // 3: Maze Worms (writhing striped labyrinths)
            3 => (0.029 + bass * 0.018, 0.055 + mid * 0.006),
            // 4: Chaos Ripples (fast-moving spiral waves)
            _ => (0.052 + bass * 0.018, 0.058 + treble * 0.005),
        };
        let du = 0.205_f32;
        let dv = 0.102_f32;

        // Seed fresh chemical nuclei on kicks/beats or if total V drops too low
        let v_sum: f32 = self.v.iter().sum();
        if onset || v_sum < 42.0 {
            let peak_ix = bars
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
                .map(|(i, _)| i)
                .unwrap_or(12);
            let angle = (peak_ix as f32 / NUM_BANDS as f32) * 2.0 * PI + phase * 0.7;
            let rx = (REACT_W as f32 * (0.5 + angle.cos() * 0.32)) as usize;
            let ry = (REACT_H as f32 * (0.5 + angle.sin() * 0.30)) as usize;
            self.seed_circle(rx.min(REACT_W - 1), ry.min(REACT_H - 1), 4);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fluid_sim_advects_and_stays_finite() {
        let mut fluid = FluidSim::new();
        let bars = [0.5_f32; NUM_BANDS];
        for i in 0..10 {
            fluid.step(&bars, 0.7, 0.5, 0.4, 0.4, i % 3 == 0, i as f32 * 0.1, 0.016);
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
            fluid.step(&bars, 0.85, 0.65, 0.55, 0.5, i % 6 == 0, i as f32 * 0.08, 0.022);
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
    fn reaction_sim_evolves_chemical_field() {
        let mut react = ReactionSim::new();
        let bars = [0.4_f32; NUM_BANDS];
        for i in 0..10 {
            react.step(&bars, 0.6, 0.4, 0.3, i == 0, i as f32 * 0.1);
        }
        assert!(react.v.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
        assert!(react.v.iter().any(|&v| v > 0.1));
    }
}
