use crate::viz_sims::{FluidSim, ReactionSim, SpectrogramBuf};
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

pub const SAMPLE_RATE: f32 = 44_100.0;
pub const FFT_SIZE: usize = 1024;
pub const NUM_BANDS: usize = 48;
pub const WAVEFORM_LEN: usize = 64;
pub const NUM_PARTICLES: usize = 56;
pub const TRAIL_LEN: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VizMode {
    Spectrum,
    Waveform,
    Radial,
    Particles,
    Plasma,
    BlackHole,
    Fractal,
    Fluid,
    Reaction,
    Spectrogram,
    Analyzer,
}

impl VizMode {
    pub const ALL: [VizMode; 11] = [
        VizMode::Spectrum,
        VizMode::Waveform,
        VizMode::Radial,
        VizMode::Particles,
        VizMode::Plasma,
        VizMode::BlackHole,
        VizMode::Fractal,
        VizMode::Fluid,
        VizMode::Reaction,
        VizMode::Spectrogram,
        VizMode::Analyzer,
    ];

    pub fn index(self) -> usize {
        match self {
            VizMode::Spectrum => 0,
            VizMode::Waveform => 1,
            VizMode::Radial => 2,
            VizMode::Particles => 3,
            VizMode::Plasma => 4,
            VizMode::BlackHole => 5,
            VizMode::Fractal => 6,
            VizMode::Fluid => 7,
            VizMode::Reaction => 8,
            VizMode::Spectrogram => 9,
            VizMode::Analyzer => 10,
        }
    }

    pub fn from_index(ix: usize) -> Self {
        Self::ALL[ix % Self::ALL.len()]
    }

    pub fn next(self) -> Self {
        Self::from_index((self.index() + 1) % Self::ALL.len())
    }

    pub fn prev(self) -> Self {
        Self::from_index((self.index() + Self::ALL.len() - 1) % Self::ALL.len())
    }

    pub fn key_hint(self) -> &'static str {
        match self {
            VizMode::Spectrum => "1",
            VizMode::Waveform => "2",
            VizMode::Radial => "3",
            VizMode::Particles => "4",
            VizMode::Plasma => "5",
            VizMode::BlackHole => "6",
            VizMode::Fractal => "7",
            VizMode::Fluid => "8",
            VizMode::Reaction => "9",
            VizMode::Spectrogram => "0",
            VizMode::Analyzer => "A",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VizMode::Spectrum => "Spectrum",
            VizMode::Waveform => "Waveform",
            VizMode::Radial => "Radial",
            VizMode::Particles => "Flow",
            VizMode::Plasma => "Plasma",
            VizMode::BlackHole => "Black Hole",
            VizMode::Fractal => "Fractal",
            VizMode::Fluid => "Fluid",
            VizMode::Reaction => "Reaction",
            VizMode::Spectrogram => "Spectrogram",
            VizMode::Analyzer => "Analyzer",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            VizMode::Spectrum => "Spec",
            VizMode::Waveform => "Wave",
            VizMode::Radial => "Radial",
            VizMode::Particles => "Flow",
            VizMode::Plasma => "Plasma",
            VizMode::BlackHole => "Hole",
            VizMode::Fractal => "Fractal",
            VizMode::Fluid => "Fluid",
            VizMode::Reaction => "React",
            VizMode::Spectrogram => "Gram",
            VizMode::Analyzer => "dB",
        }
    }
}

struct RingBuffer {
    samples: [f32; FFT_SIZE],
    write_pos: usize,
}

/// Zero-overhead PCM audio tap shared between `librespot`'s audio sink and the GPUI visualizer.
/// When `enabled` is false (visualizer closed), `push_stereo_f64` returns immediately after a
/// single relaxed atomic load — zero locks, zero allocations, 0% CPU overhead.
pub struct AudioVizTap {
    enabled: AtomicBool,
    write_seq: AtomicU64,
    ring: Mutex<RingBuffer>,
}

impl AudioVizTap {
    pub fn new() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            write_seq: AtomicU64::new(0),
            ring: Mutex::new(RingBuffer {
                samples: [0.0; FFT_SIZE],
                write_pos: 0,
            }),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    /// Called from the `librespot` audio playback thread with interleaved stereo f64 PCM samples.
    #[inline]
    pub fn push_stereo_f64(&self, interleaved: &[f64]) {
        if !self.enabled.load(Ordering::Relaxed) || interleaved.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.ring.try_lock() {
            let mut pos = guard.write_pos;
            for frame in interleaved.chunks_exact(2) {
                let mono = ((frame[0] + frame[1]) * 0.5) as f32;
                guard.samples[pos] = mono;
                pos = (pos + 1) & (FFT_SIZE - 1);
            }
            guard.write_pos = pos;
            self.write_seq.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Copies the latest `FFT_SIZE` chronological mono samples into `out`.
    /// Returns the monotonic sequence number so the UI knows whether fresh audio arrived.
    pub fn snapshot(&self, out: &mut [f32; FFT_SIZE]) -> u64 {
        let seq = self.write_seq.load(Ordering::Relaxed);
        if let Ok(guard) = self.ring.lock() {
            let pos = guard.write_pos;
            let tail = FFT_SIZE - pos;
            out[..tail].copy_from_slice(&guard.samples[pos..]);
            out[tail..].copy_from_slice(&guard.samples[..pos]);
        }
        seq
    }
}

impl Default for AudioVizTap {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct VizParticle {
    pub x: f32,                       // normalized 0.0..1.0
    pub y: f32,                       // normalized 0.0..1.0
    pub vx: f32,                      // normalized units/sec
    pub vy: f32,                      // normalized units/sec
    pub size: f32,                    // base radius px
    pub color_ix: u8,                 // 0..3 theme accent slot
    pub energy: f32,                  // 0.0..1.0
    pub trail: [(f32, f32); TRAIL_LEN], // recent positions for glowing flow-field trails
}

pub struct VizState {
    pub mode: VizMode,
    pub bars: [f32; NUM_BANDS],
    pub peaks: [f32; NUM_BANDS],
    pub raw_db_bars: [f32; NUM_BANDS],
    pub waveform: [f32; WAVEFORM_LEN],
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub centroid: f32,
    pub rms: f32,
    pub beat_pulse: f32,
    pub estimated_bpm: u16,
    pub phase: f32,
    pub particles: [VizParticle; NUM_PARTICLES],
    pub fluid: FluidSim,
    pub reaction: ReactionSim,
    pub spectrogram: SpectrogramBuf,
    // Internal DSP state
    agc_gain: f32,
    prev_bass: f32,
    elapsed_sec: f32,
    last_onset_sec: f32,
    onset_intervals: [f32; 8],
    onset_count: usize,
    onset_cursor: usize,
    last_seq: u64,
    stale_frames: u32,
    hann: [f32; FFT_SIZE],
    band_ranges: [(usize, usize); NUM_BANDS],
    pcm_scratch: [f32; FFT_SIZE],
    fft_re: [f32; FFT_SIZE],
    fft_im: [f32; FFT_SIZE],
}

impl VizState {
    pub fn new() -> Self {
        let mut hann = [0.0_f32; FFT_SIZE];
        for (i, w) in hann.iter_mut().enumerate() {
            *w = 0.5 * (1.0 - (2.0 * PI * i as f32 / (FFT_SIZE - 1) as f32).cos());
        }

        // 48 log-spaced frequency bands from 32 Hz to 16 kHz
        let mut band_ranges = [(1_usize, 2_usize); NUM_BANDS];
        let min_hz = 32.0_f32;
        let max_hz = 16_000.0_f32;
        let bin_hz = SAMPLE_RATE / FFT_SIZE as f32;
        let max_bin = FFT_SIZE / 2 - 1;
        for (b, slot) in band_ranges.iter_mut().enumerate() {
            let f0 = min_hz * (max_hz / min_hz).powf(b as f32 / NUM_BANDS as f32);
            let f1 = min_hz * (max_hz / min_hz).powf((b + 1) as f32 / NUM_BANDS as f32);
            let lo = ((f0 / bin_hz).floor() as usize).clamp(1, max_bin);
            let hi = ((f1 / bin_hz).ceil() as usize).clamp(lo + 1, max_bin + 1);
            *slot = (lo, hi);
        }

        // Deterministic initial particle layout (no RNG dependency needed in render loop)
        let mut particles = [VizParticle {
            x: 0.5,
            y: 0.5,
            vx: 0.0,
            vy: 0.0,
            size: 5.0,
            color_ix: 0,
            energy: 0.4,
            trail: [(0.5, 0.5); TRAIL_LEN],
        }; NUM_PARTICLES];
        for (i, p) in particles.iter_mut().enumerate() {
            let a = (i as f32 / NUM_PARTICLES as f32) * 2.0 * PI;
            let r = 0.08 + ((i * 37) % 100) as f32 * 0.0038;
            p.x = 0.5 + a.cos() * r;
            p.y = 0.5 + a.sin() * r * 0.72;
            p.vx = a.cos() * (0.04 + (i % 5) as f32 * 0.014);
            p.vy = a.sin() * (0.04 + (i % 7) as f32 * 0.011);
            p.size = 3.2 + (i % 5) as f32 * 1.6;
            p.color_ix = (i % 4) as u8;
            p.energy = 0.35;
            p.trail = [(p.x, p.y); TRAIL_LEN];
        }

        Self {
            mode: VizMode::Spectrum,
            bars: [0.0; NUM_BANDS],
            peaks: [0.0; NUM_BANDS],
            raw_db_bars: [0.0; NUM_BANDS],
            waveform: [0.0; WAVEFORM_LEN],
            bass: 0.0,
            mid: 0.0,
            treble: 0.0,
            centroid: 0.35,
            rms: 0.0,
            beat_pulse: 0.0,
            estimated_bpm: 0,
            phase: 0.0,
            particles,
            fluid: FluidSim::new(),
            reaction: ReactionSim::new(),
            spectrogram: SpectrogramBuf::new(),
            agc_gain: 3.5,
            prev_bass: 0.0,
            elapsed_sec: 0.0,
            last_onset_sec: -10.0,
            onset_intervals: [0.0; 8],
            onset_count: 0,
            onset_cursor: 0,
            last_seq: 0,
            stale_frames: 0,
            hann,
            band_ranges,
            pcm_scratch: [0.0; FFT_SIZE],
            fft_re: [0.0; FFT_SIZE],
            fft_im: [0.0; FFT_SIZE],
        }
    }

    pub fn update(&mut self, tap: &AudioVizTap, is_playing: bool, dt: f32) {
        let dt = dt.clamp(0.004, 0.1);
        self.elapsed_sec += dt;
        self.phase += dt * (1.1 + self.bass * 2.2);

        let seq = tap.snapshot(&mut self.pcm_scratch);
        if seq == self.last_seq {
            self.stale_frames = self.stale_frames.saturating_add(1);
        } else {
            self.last_seq = seq;
            self.stale_frames = 0;
        }

        let audio_active = is_playing && self.stale_frames < 18;

        if !audio_active {
            // Smooth decay to zero when paused or silent
            let decay = (-dt * 7.0).exp();
            let peak_decay = (-dt * 2.5).exp();
            for i in 0..NUM_BANDS {
                self.bars[i] *= decay;
                if self.bars[i] < 0.002 {
                    self.bars[i] = 0.0;
                }
                self.raw_db_bars[i] *= decay;
                if self.raw_db_bars[i] < 0.002 {
                    self.raw_db_bars[i] = 0.0;
                }
                self.peaks[i] = (self.peaks[i] * peak_decay).max(self.bars[i]);
                if self.peaks[i] < 0.002 {
                    self.peaks[i] = 0.0;
                }
            }
            for w in &mut self.waveform {
                *w *= decay;
            }
            self.bass *= decay;
            self.mid *= decay;
            self.treble *= decay;
            self.rms *= decay;
            self.beat_pulse *= (-dt * 8.0).exp();
            if self.stale_frames > 90 {
                self.estimated_bpm = 0;
            }
            self.step_active_sim(dt, false);
            return;
        }

        // Compute RMS and update Automatic Gain Control (AGC) so even very quiet playback
        // (e.g. 5–15% logarithmic soft-volume in librespot, where PCM amplitude is ~0.0005)
        // produces a full, lively spectrum while silence stays at zero.
        let mut sum_sq = 0.0_f32;
        for &s in &self.pcm_scratch {
            sum_sq += s * s;
        }
        let raw_rms = (sum_sq / FFT_SIZE as f32).sqrt();
        if raw_rms > 1e-6 {
            let target_gain = (0.26 / raw_rms).clamp(0.5, 2500.0);
            let current_level = raw_rms * self.agc_gain;
            let agc_rate = if target_gain < self.agc_gain {
                (dt * 8.0).min(1.0)
            } else if current_level < 0.04 {
                // Fast lock-on when opening visualizer at low volume
                (dt * 16.0).min(1.0)
            } else {
                (dt * 2.0).min(1.0)
            };
            self.agc_gain += (target_gain - self.agc_gain) * agc_rate;
        }
        let gain = self.agc_gain;
        self.rms = (raw_rms * gain).clamp(0.0, 1.0);

        // Downsample smoothed time-domain waveform (64 points across latest 512 samples)
        let wf_start = FFT_SIZE / 2;
        let stride = (FFT_SIZE / 2) / WAVEFORM_LEN;
        for i in 0..WAVEFORM_LEN {
            let s = (self.pcm_scratch[wf_start + i * stride] * gain * 1.35).clamp(-1.0, 1.0);
            self.waveform[i] = self.waveform[i] * 0.35 + s * 0.65;
        }

        // Apply Hann window and run in-place radix-2 FFT
        for i in 0..FFT_SIZE {
            self.fft_re[i] = self.pcm_scratch[i] * self.hann[i] * gain;
            self.fft_im[i] = 0.0;
        }
        fft_radix2(&mut self.fft_re, &mut self.fft_im);

        // Extract 48 log-spaced perceptual bands
        let norm = 2.0 / FFT_SIZE as f32;
        let attack = 1.0 - (-dt * 28.0).exp();
        let release = 1.0 - (-dt * 10.0).exp();
        let peak_fall = dt * 0.42;

        let mut bass_acc = 0.0_f32;
        let mut mid_acc = 0.0_f32;
        let mut treble_acc = 0.0_f32;
        let mut centroid_num = 0.0_f32;
        let mut centroid_den = 1e-5_f32;

        for b in 0..NUM_BANDS {
            let (lo, hi) = self.band_ranges[b];
            let mut max_mag = 0.0_f32;
            let mut sum_mag = 0.0_f32;
            let count = (hi - lo).max(1) as f32;
            for k in lo..hi {
                let mag = (self.fft_re[k] * self.fft_re[k] + self.fft_im[k] * self.fft_im[k])
                    .sqrt()
                    * norm;
                if mag > max_mag {
                    max_mag = mag;
                }
                sum_mag += mag;
            }
            // Raw un-AGC'd dB bar (-78..0 dB mapped to 0..1) for diagnostic Spectrum Analyzer
            let raw_mag = (max_mag / gain.max(0.5)).max(1e-6);
            let db = 20.0 * raw_mag.log10(); // typically -90..0 dBFS
            let raw_norm = ((db + 78.0) / 72.0).clamp(0.0, 1.0);
            self.raw_db_bars[b] = self.raw_db_bars[b] * 0.45 + raw_norm * 0.55;

            // Blend peak & mean + gentle high-frequency tilt so treble stays lively
            let avg_mag = sum_mag / count;
            let tilt = 1.0 + (b as f32 / NUM_BANDS as f32).powf(1.25) * 2.8;
            let blended = (max_mag * 0.65 + avg_mag * 0.35) * tilt;
            // Log/perceptual compression to 0..1
            let val = ((1.0 + blended * 26.0).ln() / 3.4).clamp(0.0, 1.0);

            let prev = self.bars[b];
            let alpha = if val > prev { attack } else { release };
            let next = prev + (val - prev) * alpha;
            self.bars[b] = next;

            centroid_num += next * (b as f32 / (NUM_BANDS - 1) as f32);
            centroid_den += next;

            if next >= self.peaks[b] {
                self.peaks[b] = next;
            } else {
                self.peaks[b] = (self.peaks[b] - peak_fall).max(next);
            }

            if b < 10 {
                bass_acc += next;
            } else if b < 28 {
                mid_acc += next;
            } else {
                treble_acc += next;
            }
        }

        self.bass = (bass_acc / 10.0).clamp(0.0, 1.0);
        self.mid = (mid_acc / 18.0).clamp(0.0, 1.0);
        self.treble = (treble_acc / 20.0).clamp(0.0, 1.0);
        let target_centroid = (centroid_num / centroid_den).clamp(0.0, 1.0);
        self.centroid = self.centroid * 0.85 + target_centroid * 0.15;

        // Kick/bass onset detection + BPM estimator (70..200 BPM)
        let bass_flux = (self.bass - self.prev_bass).max(0.0);
        self.prev_bass = self.bass;
        let since_last = self.elapsed_sec - self.last_onset_sec;
        let onset_fired = bass_flux > 0.085 && self.bass > 0.32 && since_last > 0.27;
        if onset_fired {
            self.beat_pulse = 1.0;
            if since_last >= 0.30 && since_last <= 1.0 {
                self.onset_intervals[self.onset_cursor] = since_last;
                self.onset_cursor = (self.onset_cursor + 1) % self.onset_intervals.len();
                self.onset_count = (self.onset_count + 1).min(self.onset_intervals.len());
                if self.onset_count >= 3 {
                    let mut sum = 0.0_f32;
                    for i in 0..self.onset_count {
                        sum += self.onset_intervals[i];
                    }
                    let avg_interval = sum / self.onset_count as f32;
                    let mut bpm = 60.0 / avg_interval;
                    while bpm < 75.0 {
                        bpm *= 2.0;
                    }
                    while bpm > 195.0 {
                        bpm *= 0.5;
                    }
                    self.estimated_bpm = bpm.round() as u16;
                }
            }
            self.last_onset_sec = self.elapsed_sec;
        } else {
            self.beat_pulse *= (-dt * 7.5).exp();
        }

        self.step_active_sim(dt, onset_fired);
    }

    /// Runs only the simulation belonging to the currently active mode (0% CPU waste on inactive sims).
    fn step_active_sim(&mut self, dt: f32, onset_fired: bool) {
        match self.mode {
            VizMode::Particles | VizMode::Radial => self.step_particles(dt, onset_fired),
            VizMode::Fluid => self.fluid.step(
                &self.bars,
                self.bass,
                self.mid,
                self.centroid,
                onset_fired,
                self.phase,
                dt,
            ),
            VizMode::Reaction => {
                self.reaction
                    .step(&self.bars, self.bass, self.treble, onset_fired, self.phase);
            }
            VizMode::Spectrogram => {
                self.spectrogram.push_from_bars(&self.bars);
            }
            _ => {}
        }
    }

    fn step_particles(&mut self, dt: f32, onset_fired: bool) {
        // 2D divergence-free curl-noise flow field (inspired by prototype/visuals/particles.js)
        let freq_scale = 4.2 + self.treble * 5.0;
        let turb = 0.08 + self.bass * 0.24 + self.beat_pulse * 0.14;
        let t = self.phase * 0.55;

        for (i, p) in self.particles.iter_mut().enumerate() {
            let band = self.bars[(i * NUM_BANDS) / NUM_PARTICLES];
            // Shift trail history
            for k in (1..TRAIL_LEN).rev() {
                p.trail[k] = p.trail[k - 1];
            }
            p.trail[0] = (p.x, p.y);

            // Analytic 2D stream-function curl: vx = d(psi)/dy, vy = -d(psi)/dx
            let sx = p.x * freq_scale + t;
            let sy = p.y * freq_scale - t * 0.7;
            let curl_x = (sy.cos() * sx.sin() + (sy * 1.7 + t).cos() * 0.5) * turb;
            let curl_y = -(sx.cos() * sy.sin() + (sx * 1.5 - t).sin() * 0.5) * turb;

            p.vx = p.vx * 0.88 + curl_x * 0.24;
            p.vy = p.vy * 0.88 + curl_y * 0.24;

            // Radial kick burst on beat onset
            if onset_fired && i % 3 == 0 {
                let dx = p.x - 0.5;
                let dy = p.y - 0.5;
                let len = (dx * dx + dy * dy).sqrt().max(0.04);
                p.vx += (dx / len) * (0.14 + self.bass * 0.18);
                p.vy += (dy / len) * (0.12 + self.bass * 0.16);
            }

            p.x += p.vx * dt * (1.2 + band * 1.6);
            p.y += p.vy * dt * (1.2 + band * 1.6);
            p.energy =
                (p.energy * 0.80 + (band * 0.85 + self.beat_pulse * 0.35) * 0.20).clamp(0.14, 1.0);

            // Soft respawn near center when leaving screen bounds
            if p.x < 0.02 || p.x > 0.98 || p.y < 0.03 || p.y > 0.97 {
                let a = self.phase * 1.37 + i as f32 * 1.618;
                let r = 0.05 + (i % 9) as f32 * 0.015;
                p.x = 0.5 + a.cos() * r;
                p.y = 0.5 + a.sin() * r * 0.78;
                p.vx = a.cos() * 0.08;
                p.vy = a.sin() * 0.07;
                p.trail = [(p.x, p.y); TRAIL_LEN];
            }
        }
    }
}

impl Default for VizState {
    fn default() -> Self {
        Self::new()
    }
}

/// In-place iterative radix-2 Cooley-Tukey FFT (`re.len() == im.len() == 2^k`).
fn fft_radix2(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && n == im.len());

    // Bit-reversal permutation
    let mut j = 0_usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    // Butterfly stages
    let mut len = 2_usize;
    while len <= n {
        let half = len >> 1;
        let ang = -2.0 * PI / len as f32;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let mut i = 0;
        while i < n {
            let mut w_re = 1.0_f32;
            let mut w_im = 0.0_f32;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
            }
            i += len;
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_disabled_is_noop_and_enabled_captures_pcm() {
        let tap = AudioVizTap::new();
        let stereo: Vec<f64> = (0..FFT_SIZE * 2).map(|_| 0.5).collect();
        tap.push_stereo_f64(&stereo);
        let mut out = [0.0_f32; FFT_SIZE];
        assert_eq!(tap.snapshot(&mut out), 0);
        assert_eq!(out[0], 0.0);

        tap.set_enabled(true);
        tap.push_stereo_f64(&stereo);
        assert_eq!(tap.snapshot(&mut out), 1);
        assert!((out[FFT_SIZE - 1] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn fft_detects_440hz_sine_wave_in_mid_band() {
        let tap = AudioVizTap::new();
        tap.set_enabled(true);
        let mut stereo = Vec::with_capacity(FFT_SIZE * 2);
        for i in 0..FFT_SIZE {
            let s = (2.0 * PI * 440.0 * i as f32 / SAMPLE_RATE).sin() as f64 * 0.4;
            stereo.push(s);
            stereo.push(s);
        }
        tap.push_stereo_f64(&stereo);

        let mut viz = VizState::new();
        for _ in 0..8 {
            tap.push_stereo_f64(&stereo);
            viz.update(&tap, true, 1.0 / 60.0);
        }

        let (peak_band, peak_val) = viz
            .bars
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap();
        assert!(*peak_val > 0.45, "Expected strong 440Hz band, got {peak_val}");
        // 440 Hz in 32..16000 Hz log-48 scale is around band 18..22
        assert!(
            (16..=24).contains(&peak_band),
            "440Hz should peak near band 20, got {peak_band}"
        );
    }

    #[test]
    fn visualizer_decays_to_zero_when_paused() {
        let tap = AudioVizTap::new();
        tap.set_enabled(true);
        let stereo: Vec<f64> = (0..FFT_SIZE * 2)
            .map(|i| (i as f64 * 0.1).sin() * 0.5)
            .collect();
        tap.push_stereo_f64(&stereo);

        let mut viz = VizState::new();
        viz.update(&tap, true, 1.0 / 60.0);
        assert!(viz.rms > 0.05);

        for _ in 0..120 {
            viz.update(&tap, false, 1.0 / 60.0);
        }
        assert!(viz.rms < 0.01);
        assert!(viz.bars.iter().all(|&b| b < 0.01));
    }
}
