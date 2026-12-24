use crate::viz_sims::{FluidSim, ReactionSim, VizQuality};
use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

pub const SAMPLE_RATE: f32 = 44_100.0;
pub const FFT_SIZE: usize = 1024;
/// Power-of-two 1.48-second mono ring buffer so we can delay-read the exact PCM window
/// currently exiting the speakers (compensating for librespot RodioSink's ~480ms queue!).
const RING_CAPACITY: usize = 65_536;
const RING_MASK: usize = RING_CAPACITY - 1;
const DEFAULT_SYNC_DELAY_MS: u32 = 480;

pub const NUM_BANDS: usize = 48;
pub const WAVEFORM_LEN: usize = 64;
pub const WAVEFORM_BINS: usize = 240;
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
}

impl VizMode {
    pub const ALL: [VizMode; 9] = [
        VizMode::Spectrum,
        VizMode::Waveform,
        VizMode::Radial,
        VizMode::Particles,
        VizMode::Plasma,
        VizMode::BlackHole,
        VizMode::Fractal,
        VizMode::Fluid,
        VizMode::Reaction,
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
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            VizMode::Spectrum => "Spectrum",
            VizMode::Waveform => "Wave",
            VizMode::Radial => "Radial",
            VizMode::Particles => "Flow",
            VizMode::Plasma => "Plasma",
            VizMode::BlackHole => "Black Hole",
            VizMode::Fractal => "Fractal",
            VizMode::Fluid => "Fluid",
            VizMode::Reaction => "Reaction",
        }
    }
}

struct RingBuffer {
    samples: Vec<AtomicU32>,
    write_pos: AtomicUsize,
    total_written: AtomicUsize,
    /// Microseconds since `origin` + 1 (`0` means no write yet).
    last_write_us: AtomicU64,
    origin: Instant,
}

impl RingBuffer {
    fn new() -> Self {
        let mut samples = Vec::with_capacity(RING_CAPACITY);
        for _ in 0..RING_CAPACITY {
            samples.push(AtomicU32::new(0));
        }
        Self {
            samples,
            write_pos: AtomicUsize::new(0),
            total_written: AtomicUsize::new(0),
            last_write_us: AtomicU64::new(0),
            origin: Instant::now(),
        }
    }
}

/// Ultra-lightweight passive PCM profiler that runs at ~25 Hz (decimated by PCM sample count)
/// during playback even when the Visualizer is closed, capturing real sample-clock BPM &
/// energy/bass/mid/treble features for Spotiflow's local recommendation engine (<0.1% CPU).
struct PassiveProfiler {
    lp_bass: f32,
    lp_mid: f32,
    prev_bass_rms: f32,
    prev_energy: f32,
    avg_bass: f32,
    avg_energy: f32,
    total_frames: u64,
    last_onset_frame: u64,
    has_onset: bool,
    bpm_intervals: [f32; 16],
    bpm_cursor: usize,
    bpm_count: usize,
    energy_sum: f64,
    bass_sum: f64,
    mid_sum: f64,
    treble_sum: f64,
    sample_count: u32,
}

impl PassiveProfiler {
    fn new() -> Self {
        Self {
            lp_bass: 0.0,
            lp_mid: 0.0,
            prev_bass_rms: 0.0,
            prev_energy: 0.0,
            avg_bass: 0.0,
            avg_energy: 0.0,
            total_frames: 0,
            last_onset_frame: 0,
            has_onset: false,
            bpm_intervals: [0.0; 16],
            bpm_cursor: 0,
            bpm_count: 0,
            energy_sum: 0.0,
            bass_sum: 0.0,
            mid_sum: 0.0,
            treble_sum: 0.0,
            sample_count: 0,
        }
    }

    fn reset(&mut self) {
        self.lp_bass = 0.0;
        self.lp_mid = 0.0;
        self.prev_bass_rms = 0.0;
        self.prev_energy = 0.0;
        self.avg_bass = 0.0;
        self.avg_energy = 0.0;
        self.total_frames = 0;
        self.last_onset_frame = 0;
        self.has_onset = false;
        self.bpm_cursor = 0;
        self.bpm_count = 0;
        self.energy_sum = 0.0;
        self.bass_sum = 0.0;
        self.mid_sum = 0.0;
        self.treble_sum = 0.0;
        self.sample_count = 0;
    }

    fn ingest_window(&mut self, interleaved: &[f64], elapsed_frames: u32) {
        self.total_frames = self.total_frames.saturating_add(elapsed_frames as u64);

        // 1-pole filters at 44.1 kHz: ~220 Hz lowpass for bass, ~2400 Hz lowpass for mid
        const ALPHA_BASS: f32 = 0.030;
        const ALPHA_MID: f32 = 0.255;

        let mut e_sq = 0.0_f32;
        let mut b_sq = 0.0_f32;
        let mut m_sq = 0.0_f32;
        let mut t_sq = 0.0_f32;
        let mut n = 0_u32;

        for frame in interleaved.chunks_exact(2).take(256) {
            let x = ((frame[0] + frame[1]) * 0.5) as f32;
            self.lp_bass += ALPHA_BASS * (x - self.lp_bass);
            self.lp_mid += ALPHA_MID * (x - self.lp_mid);
            let bass = self.lp_bass;
            let mid = self.lp_mid - self.lp_bass;
            let treble = x - self.lp_mid;

            e_sq += x * x;
            b_sq += bass * bass;
            m_sq += mid * mid;
            t_sq += treble * treble;
            n += 1;
        }
        if n == 0 {
            return;
        }
        let inv = 1.0 / n as f32;
        let rms = (e_sq * inv).sqrt();
        if rms < 0.0005 {
            // Skip pure silence / fade-in frames (low threshold supports quiet playback volume)
            return;
        }
        // Normalize perceptual loudness (~0.0..1.0)
        let energy = (rms * 3.4).clamp(0.0, 1.0);
        let bass = ((b_sq * inv).sqrt() * 4.2).clamp(0.0, 1.0);
        let mid = ((m_sq * inv).sqrt() * 4.2).clamp(0.0, 1.0);
        let treble = ((t_sq * inv).sqrt() * 5.2).clamp(0.0, 1.0);

        if self.sample_count == 0 {
            self.avg_bass = bass;
            self.avg_energy = energy;
        } else {
            self.avg_bass = self.avg_bass * 0.90 + bass * 0.10;
            self.avg_energy = self.avg_energy * 0.90 + energy * 0.10;
        }

        let flux_bass = (bass - self.prev_bass_rms).max(0.0);
        let flux_energy = (energy - self.prev_energy).max(0.0);
        self.prev_bass_rms = bass;
        self.prev_energy = energy;

        // Measure inter-onset interval strictly in PCM sample-clock seconds (immune to RodioSink burstiness!)
        let since_last = if self.has_onset {
            (self.total_frames.saturating_sub(self.last_onset_frame)) as f32 / SAMPLE_RATE
        } else {
            10.0
        };
        // Scale-relative onset thresholds so beat detection works accurately even at low volume
        let is_onset = (flux_bass > self.avg_bass * 0.12
            && bass > self.avg_bass * 1.18
            && bass > 0.004)
            || (flux_energy > self.avg_energy * 0.14
                && energy > self.avg_energy * 1.20
                && energy > 0.005);
        if is_onset && since_last > 0.24 {
            if self.has_onset && since_last < 1.35 {
                self.bpm_intervals[self.bpm_cursor] = since_last;
                self.bpm_cursor = (self.bpm_cursor + 1) % self.bpm_intervals.len();
                self.bpm_count = (self.bpm_count + 1).min(self.bpm_intervals.len());
            }
            self.last_onset_frame = self.total_frames;
            self.has_onset = true;
        }

        self.energy_sum += energy as f64;
        self.bass_sum += bass as f64;
        self.mid_sum += mid as f64;
        self.treble_sum += treble as f64;
        self.sample_count = self.sample_count.saturating_add(1);
    }

    fn estimated_bpm(&self) -> f32 {
        if self.bpm_count < 3 {
            return 0.0;
        }
        let mut sorted = [0.0f32; 16];
        let n = self.bpm_count;
        sorted[..n].copy_from_slice(&self.bpm_intervals[..n]);
        sorted[..n].sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median = sorted[n / 2];
        if median <= 0.05 {
            return 0.0;
        }
        let mut bpm = 60.0 / median;
        while bpm < 72.0 {
            bpm *= 2.0;
        }
        while bpm > 192.0 {
            bpm *= 0.5;
        }
        bpm
    }

    fn summary(&self) -> Option<(f32, f32, f32, f32, f32, u32)> {
        if self.sample_count < 8 {
            return None;
        }
        let n = self.sample_count as f64;
        let bpm = self.estimated_bpm();
        Some((
            bpm,
            (self.energy_sum / n) as f32,
            (self.bass_sum / n) as f32,
            (self.mid_sum / n) as f32,
            (self.treble_sum / n) as f32,
            self.sample_count,
        ))
    }
}

/// Speaker-synchronized PCM audio tap shared between `librespot`'s audio sink and the GPUI visualizer.
/// Compensates for `RodioSink`'s ~480ms pre-buffering queue using a 1.48s delay-line ring buffer
/// so visual kicks land in exact lockstep with the sound exiting the speakers.
/// Also feeds an ultra-lightweight (~8 Hz decimated) passive audio profiler for recommendations.
/// Lightweight progressive waveform recorder storing 240 normalized RMS/peak bins per track.
/// `0` strictly means unmeasured (never fake noise); `1..=255` is real captured amplitude.
struct WaveformCollector {
    track_uri: String,
    duration_ms: u32,
    position_ms: f64,
    bins: [u8; WAVEFORM_BINS],
    bin_hits: [u16; WAVEFORM_BINS],
    dirty: bool,
}

impl WaveformCollector {
    fn new() -> Self {
        Self {
            track_uri: String::new(),
            duration_ms: 0,
            position_ms: 0.0,
            bins: [0; WAVEFORM_BINS],
            bin_hits: [0; WAVEFORM_BINS],
            dirty: false,
        }
    }

    fn reset(&mut self, track_uri: &str, duration_ms: u32, cached: Option<[u8; WAVEFORM_BINS]>) {
        self.track_uri.clear();
        self.track_uri.push_str(track_uri);
        self.duration_ms = duration_ms;
        self.position_ms = 0.0;
        self.bins = cached.unwrap_or([0; WAVEFORM_BINS]);
        self.bin_hits = [0; WAVEFORM_BINS];
        self.dirty = false;
    }

    fn update_position(&mut self, position_ms: u32, duration_ms: u32) {
        self.position_ms = position_ms as f64;
        if duration_ms > 0 {
            self.duration_ms = duration_ms;
        }
    }

    fn ingest_window(
        &mut self,
        interleaved: &[f64],
        elapsed_frames: u32,
        sync_delay_ms: u32,
        mixer_attenuation: f32,
    ) {
        if self.track_uri.is_empty() || self.duration_ms == 0 {
            return;
        }
        // Advance sub-tick position smoothly using sample clock so no bins are skipped between 500ms ticks
        let elapsed_ms = (elapsed_frames as f64) * (1000.0 / SAMPLE_RATE as f64);
        self.position_ms = (self.position_ms + elapsed_ms).min(self.duration_ms as f64);

        // Skip recording when muted / near-zero attenuation so we don't amplify noise or overwrite bins
        if mixer_attenuation < 0.001 {
            return;
        }

        let mut e_sq = 0.0_f32;
        let mut peak = 0.0_f32;
        let mut n = 0_u32;
        for frame in interleaved.chunks_exact(2).take(256) {
            let x = ((frame[0] + frame[1]) * 0.5) as f32;
            let ax = x.abs();
            if ax > peak {
                peak = ax;
            }
            e_sq += x * x;
            n += 1;
        }
        if n == 0 {
            return;
        }
        // Undo librespot's exact soft-mixer attenuation factor (e.g. -60 dB log curve) FIRST
        let inv_att = 1.0 / mixer_attenuation.clamp(0.001, 1.0);
        let full_rms = (e_sq / n as f32).sqrt() * inv_att;
        let full_peak = peak * inv_att;
        if full_rms < 0.002 {
            return;
        }
        let blended = (full_rms * 0.55 + full_peak * 0.45).clamp(0.0, 1.0);
        let synced_ms = (self.position_ms - sync_delay_ms as f64).max(0.0);
        let ratio = (synced_ms / self.duration_ms as f64).clamp(0.0, 0.9999);
        let idx = ((ratio * WAVEFORM_BINS as f64) as usize).min(WAVEFORM_BINS - 1);
        // High-resolution perceptual loudness mapped to 1..=255 (0 reserved for unmeasured)
        let norm = (blended * 1.45).clamp(0.0, 1.0).powf(0.85);
        let q = (1.0 + norm * 254.0).round().clamp(1.0, 255.0) as u8;
        let prev = self.bins[idx];
        let hits = self.bin_hits[idx];
        let next = if prev == 0 || hits == 0 {
            q
        } else {
            // Smoothly blend sustained energy and transients without pinning to historical max
            let blended_bin = (prev as f32 * 0.45 + q as f32 * 0.55).round();
            blended_bin.clamp(1.0, 255.0) as u8
        };
        self.bin_hits[idx] = hits.saturating_add(1);
        if next != prev {
            self.bins[idx] = next;
            self.dirty = true;
        }
    }

    fn finalize_tail(&mut self) {
        if self.track_uri.is_empty() || self.duration_ms == 0 {
            return;
        }
        // If >= 95% of bins are captured, close the final 1-4 tail bins lost to RodioSink delay
        let captured = self.bins.iter().filter(|&&b| b > 0).count();
        if captured < (WAVEFORM_BINS * 95) / 100 {
            return;
        }
        if let Some(last_idx) = self.bins.iter().rposition(|&b| b > 0) {
            let tail_val = self.bins[last_idx];
            if last_idx + 1 < WAVEFORM_BINS {
                for i in (last_idx + 1)..WAVEFORM_BINS {
                    let decay = 1.0 - ((i - last_idx) as f32 / (WAVEFORM_BINS - last_idx + 1) as f32) * 0.45;
                    self.bins[i] = ((tail_val as f32 * decay).round().clamp(1.0, 255.0)) as u8;
                }
                self.dirty = true;
            }
        }
    }
}

pub struct AudioVizTap {
    enabled: AtomicBool,
    waveform_recording: AtomicBool,
    waveform_volume_bits: AtomicU32,
    sync_delay_ms: AtomicU32,
    write_seq: AtomicU64,
    passive_frames: AtomicU32,
    waveform_frames: AtomicU32,
    ring: RingBuffer,
    passive: Mutex<PassiveProfiler>,
    waveform: Mutex<WaveformCollector>,
}

impl AudioVizTap {
    pub fn new() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            waveform_recording: AtomicBool::new(true),
            waveform_volume_bits: AtomicU32::new(1.0_f32.to_bits()),
            sync_delay_ms: AtomicU32::new(DEFAULT_SYNC_DELAY_MS),
            write_seq: AtomicU64::new(0),
            passive_frames: AtomicU32::new(0),
            waveform_frames: AtomicU32::new(0),
            ring: RingBuffer::new(),
            passive: Mutex::new(PassiveProfiler::new()),
            waveform: Mutex::new(WaveformCollector::new()),
        }
    }

    pub fn set_waveform_recording(&self, enabled: bool) {
        self.waveform_recording.store(enabled, Ordering::Relaxed);
        if !enabled {
            self.waveform_frames.store(0, Ordering::Relaxed);
        }
    }

    pub fn set_mixer_attenuation(&self, factor: f32) {
        self.waveform_volume_bits
            .store(factor.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn finalize_waveform_tail(&self) {
        if let Ok(mut wf) = self.waveform.lock() {
            wf.finalize_tail();
        }
    }

    pub fn reset_waveform(
        &self,
        track_uri: &str,
        duration_ms: u32,
        cached: Option<[u8; WAVEFORM_BINS]>,
    ) {
        self.waveform_frames.store(0, Ordering::Relaxed);
        if let Ok(mut wf) = self.waveform.lock() {
            wf.reset(track_uri, duration_ms, cached);
        }
    }

    pub fn update_waveform_position(&self, position_ms: u32, duration_ms: u32) {
        if let Ok(mut wf) = self.waveform.try_lock() {
            wf.update_position(position_ms, duration_ms);
        }
    }

    /// Returns `(track_uri, duration_ms, bins)` and clears the dirty flag if modified since last flush.
    pub fn take_dirty_waveform(&self) -> Option<(String, u32, [u8; WAVEFORM_BINS])> {
        let mut wf = self.waveform.lock().ok()?;
        if !wf.dirty || wf.track_uri.is_empty() || wf.duration_ms == 0 {
            return None;
        }
        wf.dirty = false;
        Some((wf.track_uri.clone(), wf.duration_ms, wf.bins))
    }

    pub fn peek_waveform(&self) -> Option<(String, [u8; WAVEFORM_BINS])> {
        let wf = self.waveform.try_lock().ok()?;
        if wf.track_uri.is_empty() {
            return None;
        }
        Some((wf.track_uri.clone(), wf.bins))
    }

    pub fn reset_passive_profile(&self) {
        self.passive_frames.store(0, Ordering::Relaxed);
        if let Ok(mut guard) = self.passive.lock() {
            guard.reset();
        }
    }

    /// Returns `(bpm, energy, bass, mid, treble, sample_count)` if enough frames were observed.
    pub fn take_passive_profile(&self) -> Option<(f32, f32, f32, f32, f32, u32)> {
        if let Ok(mut guard) = self.passive.lock() {
            let out = guard.summary();
            guard.reset();
            out
        } else {
            None
        }
    }

    /// Non-destructive live snapshot `(bpm, energy)` for UI badges.
    pub fn current_passive_snapshot(&self) -> Option<(u16, f32)> {
        let guard = self.passive.try_lock().ok()?;
        let (bpm, energy, _, _, _, _) = guard.summary()?;
        Some((bpm.round() as u16, energy))
    }

    /// Non-destructive full passive profile `(bpm, energy, bass, mid, treble, sample_count)`
    /// for periodic mid-song persistence to SQLite.
    pub fn peek_passive_profile(&self) -> Option<(f32, f32, f32, f32, f32, u32)> {
        let guard = self.passive.try_lock().ok()?;
        guard.summary()
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        if !enabled {
            self.reset();
        }
    }

    pub fn set_sync_delay_ms(&self, ms: u32) {
        self.sync_delay_ms.store(ms.min(1200), Ordering::Relaxed);
    }

    pub fn sync_delay_ms(&self) -> u32 {
        self.sync_delay_ms.load(Ordering::Relaxed)
    }

    pub fn reset(&self) {
        self.ring.total_written.store(0, Ordering::Release);
        self.ring.last_write_us.store(0, Ordering::Relaxed);
    }

    /// Called from the `librespot` audio playback thread with interleaved stereo f64 PCM samples.
    #[inline]
    pub fn push_stereo_f64(&self, interleaved: &[f64]) {
        if interleaved.is_empty() {
            return;
        }
        // Decimated passive profiler & waveform collector (~25 Hz / ~1764 stereo frames at 44.1 kHz)
        // with independent frame counters so lock contention on one never drops frames for the other.
        let frames = (interleaved.len() / 2) as u32;
        let p_acc = self.passive_frames.fetch_add(frames, Ordering::Relaxed) + frames;
        if p_acc >= 1_764 {
            if let Ok(mut prof) = self.passive.try_lock() {
                prof.ingest_window(interleaved, p_acc);
                self.passive_frames.store(0, Ordering::Relaxed);
            }
        }
        if self.waveform_recording.load(Ordering::Relaxed) {
            let w_acc = self.waveform_frames.fetch_add(frames, Ordering::Relaxed) + frames;
            if w_acc >= 1_764 {
                let delay = self.sync_delay_ms.load(Ordering::Relaxed);
                let vol = f32::from_bits(self.waveform_volume_bits.load(Ordering::Relaxed));
                if let Ok(mut wf) = self.waveform.try_lock() {
                    wf.ingest_window(interleaved, w_acc, delay, vol);
                    self.waveform_frames.store(0, Ordering::Relaxed);
                }
            }
        }

        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let mut pos = self.ring.write_pos.load(Ordering::Relaxed);
        let mut count = 0_usize;
        for frame in interleaved.chunks_exact(2) {
            let mono = ((frame[0] + frame[1]) * 0.5) as f32;
            self.ring.samples[pos].store(mono.to_bits(), Ordering::Relaxed);
            pos = (pos + 1) & RING_MASK;
            count += 1;
        }
        let prev_total = self.ring.total_written.load(Ordering::Relaxed);
        let next_total = prev_total.saturating_add(count).min(RING_CAPACITY);
        let now_us = (self.ring.origin.elapsed().as_micros() as u64).saturating_add(1);
        self.ring.write_pos.store(pos, Ordering::Release);
        self.ring.total_written.store(next_total, Ordering::Release);
        self.ring.last_write_us.store(now_us, Ordering::Relaxed);
        self.write_seq.fetch_add(1, Ordering::Release);
    }

    /// Copies the `FFT_SIZE` mono samples currently exiting the speakers (reading `sync_delay_ms`
    /// behind `write_pos`, smoothly interpolated by wall-clock time since the last write).
    /// Lock-free: never blocks the UI thread and never causes the audio thread to drop frames.
    pub fn snapshot(&self, out: &mut [f32; FFT_SIZE]) -> u64 {
        let delay_ms = self.sync_delay_ms.load(Ordering::Relaxed);
        let seq = self.write_seq.load(Ordering::Acquire);
        let total_written = self.ring.total_written.load(Ordering::Acquire);
        let write_pos = self.ring.write_pos.load(Ordering::Acquire);
        if total_written < FFT_SIZE {
            out.fill(0.0);
            return seq;
        }
        let target_delay_samples = ((delay_ms as f32 / 1000.0) * SAMPLE_RATE) as usize;
        let last_write_us = self.ring.last_write_us.load(Ordering::Relaxed);
        let elapsed_samples = if last_write_us > 0 {
            let now_us = (self.ring.origin.elapsed().as_micros() as u64).saturating_add(1);
            let dt_us = now_us.saturating_sub(last_write_us);
            ((dt_us as f32 * 1e-6) * SAMPLE_RATE) as usize
        } else {
            0
        }
        .min(target_delay_samples);
        let effective_delay = target_delay_samples
            .saturating_sub(elapsed_samples)
            .min(total_written.saturating_sub(FFT_SIZE));

        // Read window ends at `write_pos - effective_delay`
        let end_pos = write_pos.wrapping_sub(effective_delay) & RING_MASK;
        let start_pos = end_pos.wrapping_sub(FFT_SIZE) & RING_MASK;
        for (i, dst) in out.iter_mut().enumerate() {
            let idx = (start_pos + i) & RING_MASK;
            *dst = f32::from_bits(self.ring.samples[idx].load(Ordering::Relaxed));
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
    pub quality: VizQuality,
    pub bars: [f32; NUM_BANDS],
    pub peaks: [f32; NUM_BANDS],
    pub waveform: [f32; WAVEFORM_LEN],
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub centroid: f32,
    pub rms: f32,
    pub beat_pulse: f32,
    pub plasma_wave_r: f32,
    pub plasma_wave_strength: f32,
    pub estimated_bpm: u16,
    pub tempo_scale: f32,
    pub phase: f32,
    pub track_seed: u64,
    track_uri: String,
    pub particles: [VizParticle; NUM_PARTICLES],
    pub fluid: FluidSim,
    pub reaction: ReactionSim,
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
            quality: VizQuality::Normal,
            bars: [0.0; NUM_BANDS],
            peaks: [0.0; NUM_BANDS],
            waveform: [0.0; WAVEFORM_LEN],
            bass: 0.0,
            mid: 0.0,
            treble: 0.0,
            centroid: 0.35,
            rms: 0.0,
            beat_pulse: 0.0,
            plasma_wave_r: 0.0,
            plasma_wave_strength: 0.0,
            estimated_bpm: 0,
            tempo_scale: 1.0,
            phase: 0.0,
            track_seed: 0x517C_C1B7_2722_0A95,
            track_uri: String::new(),
            particles,
            fluid: FluidSim::new(),
            reaction: ReactionSim::new(),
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

    /// Sets the visual quality preset across Plasma, Fluid, and Reaction.
    pub fn set_quality(&mut self, quality: VizQuality) {
        self.quality = quality;
        self.fluid.set_quality(quality);
        self.reaction.set_quality(quality);
    }

    /// Updates per-song visual DNA when the playing track changes so Plasma, Fluid, and Reaction
    /// each adapt their mathematical formula & chemistry to the current song.
    pub fn set_track(&mut self, uri: Option<&str>) {
        let next = uri.unwrap_or("");
        if next.is_empty() || next == self.track_uri {
            return;
        }
        self.track_uri = next.to_string();
        let seed = fnv1a_64(next.as_bytes());
        self.track_seed = seed;
        self.fluid.apply_track_seed(seed);
        self.reaction.apply_track_seed(seed);
    }

    /// Short human-readable label for the current song's formula in Plasma / Fractal / Fluid / Reaction.
    pub fn active_formula_label(&self) -> Option<&'static str> {
        match self.mode {
            VizMode::Plasma => Some(match (self.track_seed % 5) as usize {
                0 => "Wave Rings",
                1 => "Spiral Vortex",
                2 => "Diamond Grid",
                3 => "Twin Ripples",
                _ => "Hyperbolic Warp",
            }),
            VizMode::BlackHole => Some(match (self.track_seed % 5) as usize {
                0 => "Gargantua",
                1 => "Quasar Jet",
                2 => "Kerr Spin",
                3 => "Tidal Surge",
                _ => "Void Corona",
            }),
            VizMode::Fractal => Some(match (self.track_seed % 5) as usize {
                0 => "Electric Julia",
                1 => "Kaliset Fold",
                2 => "Burning Ship",
                3 => "Phoenix Spiral",
                _ => "Newton Prism",
            }),
            VizMode::Fluid => Some(self.fluid.formula_label()),
            VizMode::Reaction => Some(self.reaction.formula_label()),
            _ => None,
        }
    }

    pub fn update(&mut self, tap: &AudioVizTap, is_playing: bool, dt: f32) {
        let dt = dt.clamp(0.004, 0.1);
        self.elapsed_sec += dt;
        // Smoothly track estimated BPM relative to 120 BPM (0.62x at 75 BPM .. 1.65x at 195 BPM)
        let target_tempo = if self.estimated_bpm > 0 {
            (self.estimated_bpm as f32 / 120.0).clamp(0.62, 1.65)
        } else {
            1.0
        };
        self.tempo_scale += (target_tempo - self.tempo_scale) * (dt * 2.5).min(1.0);
        self.phase += dt * self.tempo_scale * (1.1 + self.bass * 3.8 + self.beat_pulse * 2.4);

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
            self.plasma_wave_strength *= (-dt * 3.5).exp();
            if self.stale_frames > 90 {
                self.estimated_bpm = 0;
            }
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

        // Extract 48 log-spaced perceptual bands with Hann coherent-gain compensation (0.5x)
        let norm = 4.0 / FFT_SIZE as f32;
        let bin_hz = SAMPLE_RATE / FFT_SIZE as f32;
        let min_hz = 32.0_f32;
        let max_hz = 16_000.0_f32;
        let max_bin = FFT_SIZE / 2 - 1;
        let attack = 1.0 - (-dt * 72.0).exp(); // instant snap on kicks & snares
        let release = 1.0 - (-dt * 20.0).exp(); // fast recovery so every beat punches cleanly
        let peak_fall = dt * 0.55;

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
            if hi - lo <= 1 {
                // Sub-bin linear interpolation so low bands (32-140 Hz) stay distinct
                let f_mid = min_hz * (max_hz / min_hz).powf((b as f32 + 0.5) / NUM_BANDS as f32);
                let exact = (f_mid / bin_hz).clamp(1.0, (max_bin - 1) as f32);
                let k0 = exact.floor() as usize;
                let frac = exact - k0 as f32;
                let m0 = (self.fft_re[k0] * self.fft_re[k0] + self.fft_im[k0] * self.fft_im[k0])
                    .sqrt()
                    * norm;
                let m1 = (self.fft_re[k0 + 1] * self.fft_re[k0 + 1]
                    + self.fft_im[k0 + 1] * self.fft_im[k0 + 1])
                    .sqrt()
                    * norm;
                let mag = m0 + (m1 - m0) * frac;
                max_mag = mag;
                sum_mag = mag;
            } else {
                for k in lo..hi {
                    let mag = (self.fft_re[k] * self.fft_re[k] + self.fft_im[k] * self.fft_im[k])
                        .sqrt()
                        * norm;
                    if mag > max_mag {
                        max_mag = mag;
                    }
                    sum_mag += mag;
                }
            }
            // Blend peak & mean + gentle high-frequency tilt + punchy contrast curve
            let avg_mag = sum_mag / count;
            let tilt = 1.0 + (b as f32 / NUM_BANDS as f32).powf(1.20) * 3.2;
            let blended = (max_mag * 0.72 + avg_mag * 0.28) * tilt;
            let log_val = ((1.0 + blended * 34.0).ln() / 3.15).clamp(0.0, 1.0);
            let val = (log_val.powf(1.12) * 1.15).clamp(0.0, 1.0);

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

        self.bass = ((bass_acc / 10.0) * 1.32).clamp(0.0, 1.0);
        self.mid = ((mid_acc / 18.0) * 1.28).clamp(0.0, 1.0);
        self.treble = ((treble_acc / 20.0) * 1.32).clamp(0.0, 1.0);
        let target_centroid = (centroid_num / centroid_den).clamp(0.0, 1.0);
        self.centroid = self.centroid * 0.72 + target_centroid * 0.28;

        // Aggressive kick/bass onset detection + BPM estimator (70..200 BPM)
        let bass_flux = (self.bass - self.prev_bass).max(0.0);
        self.prev_bass = self.bass;
        let since_last = self.elapsed_sec - self.last_onset_sec;
        let onset_fired = bass_flux > 0.042 && self.bass > 0.18 && since_last > 0.18;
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
            self.beat_pulse *= (-dt * (10.5 * self.tempo_scale)).exp();
        }

        // Traveling physical beat shockwave for Plasma Extra, Black Hole & Fractal
        if onset_fired
            && ((self.mode == VizMode::Plasma && self.quality == VizQuality::Extra)
                || self.mode == VizMode::BlackHole
                || self.mode == VizMode::Fractal)
            && (self.plasma_wave_strength < 0.42 || self.plasma_wave_r > 0.38)
        {
            self.plasma_wave_r = 0.03;
            self.plasma_wave_strength = (0.72 + self.bass * 0.28).clamp(0.0, 1.0);
        } else if self.plasma_wave_strength > 0.005 {
            self.plasma_wave_r += dt * (0.72 + self.tempo_scale * 0.42);
            self.plasma_wave_strength *= (-dt * 1.85).exp();
            if self.plasma_wave_r > 1.15 {
                self.plasma_wave_strength = 0.0;
            }
        }

        self.step_active_sim(dt, onset_fired);
    }

    /// Runs only the simulation belonging to the currently active mode (0% CPU waste on inactive sims).
    fn step_active_sim(&mut self, dt: f32, onset_fired: bool) {
        let tempo = self.tempo_scale;
        match self.mode {
            VizMode::Particles | VizMode::Radial => self.step_particles(dt, onset_fired),
            VizMode::Fluid => self.fluid.step(
                &self.bars,
                self.bass,
                self.mid,
                self.treble,
                self.centroid,
                onset_fired,
                self.phase,
                tempo,
                dt,
            ),
            VizMode::Reaction => {
                self.reaction.step(
                    &self.bars,
                    self.bass,
                    self.mid,
                    self.treble,
                    onset_fired,
                    self.phase,
                    tempo,
                );
            }
            _ => {}
        }
    }

    fn step_particles(&mut self, dt: f32, onset_fired: bool) {
        // Flow particles stream along morphing geometric attractor shapes
        // (Torus Knot -> Infinity Lemniscate -> 5-Petal Rose -> Heart -> Twin Galaxy Spiral)
        // while reacting to bass, frequency bands, and beat onsets.
        let t = self.phase;
        let shape_period = 9.0_f32;
        let shape_clock = self.elapsed_sec / shape_period;
        let shape_a = (shape_clock.floor() as usize) % 5;
        let shape_b = (shape_a + 1) % 5;
        let raw_blend = shape_clock.fract();
        // Hold each shape cleanly for ~72% of its cycle, then smoothly morph over the last ~28%
        let morph = if raw_blend < 0.72 {
            0.0
        } else {
            let x = ((raw_blend - 0.72) / 0.28).clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };

        let pulse_scale = 1.0 + self.bass * 0.32 + self.beat_pulse * 0.24;
        let rot = t * 0.22;
        let (sin_r, cos_r) = rot.sin_cos();
        let turb = 0.035 + self.treble * 0.085;
        let spring = (6.2 + self.mid * 4.0) * (0.82 + 0.20 * self.tempo_scale);
        let damping = (-dt * (5.6 * self.tempo_scale)).exp();

        for (i, p) in self.particles.iter_mut().enumerate() {
            let band = self.bars[(i * NUM_BANDS) / NUM_PARTICLES];
            // Shift trail history
            for k in (1..TRAIL_LEN).rev() {
                p.trail[k] = p.trail[k - 1];
            }
            p.trail[0] = (p.x, p.y);

            // Parameter `u` flows continuously along the shape so streams trace the contour
            let frac = i as f32 / NUM_PARTICLES as f32;
            let u = frac * 2.0 * PI + t * (0.48 + (i % 3) as f32 * 0.07);
            let (ax, ay) = flow_shape_point(shape_a, u, i);
            let (bx, by) = if morph > 0.001 {
                flow_shape_point(shape_b, u, i)
            } else {
                (ax, ay)
            };
            let mut sx = ax + (bx - ax) * morph;
            let mut sy = ay + (by - ay) * morph;

            // Gentle band-driven radial breathing + slow rotation
            let band_boost = pulse_scale * (1.0 + band * 0.22);
            sx *= band_boost;
            sy *= band_boost;
            let rx = sx * cos_r - sy * sin_r;
            let ry = sx * sin_r + sy * cos_r;

            // Aspect-balanced target in normalized [0..1] screen space
            let target_x = (0.5 + rx * 0.34).clamp(0.06, 0.94);
            let target_y = (0.5 + ry * 0.40).clamp(0.08, 0.92);

            // Subtle organic curl shimmer so the streams feel fluid, not rigid
            let curl_x = ((p.y * 7.0 + t * 0.9).sin() + (p.x * 5.0 - t).cos()) * turb;
            let curl_y = ((p.x * 7.0 - t * 0.8).cos() - (p.y * 5.0 + t).sin()) * turb;

            let ax_f = (target_x - p.x) * spring + curl_x;
            let ay_f = (target_y - p.y) * spring + curl_y;

            p.vx = (p.vx + ax_f * dt) * damping;
            p.vy = (p.vy + ay_f * dt) * damping;

            // Punchy outward kick shockwave on beats (springs right back into the figure!)
            if onset_fired {
                let dx = p.x - 0.5;
                let dy = p.y - 0.5;
                let len = (dx * dx + dy * dy).sqrt().max(0.04);
                let kick = 0.28 + self.bass * 0.38;
                p.vx += (dx / len) * kick;
                p.vy += (dy / len) * kick;
            }

            p.x = (p.x + p.vx * dt * (1.6 + band * 1.1)).clamp(0.02, 0.98);
            p.y = (p.y + p.vy * dt * (1.6 + band * 1.1)).clamp(0.03, 0.97);
            p.energy =
                (p.energy * 0.78 + (band * 0.85 + self.beat_pulse * 0.35) * 0.22).clamp(0.18, 1.0);
        }
    }
}

/// Evaluates a normalized (-1..1) target point on one of 5 morphing Flow figures.
fn flow_shape_point(shape: usize, u: f32, idx: usize) -> (f32, f32) {
    let layer = if idx % 3 == 0 { 0.82 } else { 1.0 };
    match shape % 5 {
        // 0: 3-loop Torus Knot / Spirograph Vortex
        0 => {
            let r = (0.64 + 0.34 * (3.0 * u).cos()) * layer;
            (r * (2.0 * u).cos(), r * (2.0 * u).sin())
        }
        // 1: Infinity Lemniscate (Bernoulli figure-8)
        1 => {
            let s = u.sin();
            let c = u.cos();
            let denom = 1.0 + s * s;
            let scale = 1.12 * layer;
            ((c / denom) * scale, ((s * c) / denom) * scale * 1.35)
        }
        // 2: 5-Petal Rose Mandala
        2 => {
            let r = (0.34 + 0.66 * (2.5 * u).cos().abs()) * layer;
            (r * u.cos(), r * u.sin())
        }
        // 3: Parametric Heart
        3 => {
            let s = u.sin();
            let hx = 16.0 * s * s * s;
            let hy = -(13.0 * u.cos()
                - 5.0 * (2.0 * u).cos()
                - 2.0 * (3.0 * u).cos()
                - (4.0 * u).cos());
            ((hx / 17.5) * layer, ((hy - 1.5) / 17.5) * layer)
        }
        // 4: Twin Galaxy Spiral + Outer Ring
        _ => {
            if idx % 4 == 0 {
                (u.cos() * 0.92, u.sin() * 0.92)
            } else {
                let arm = if idx % 2 == 0 { 0.0 } else { PI };
                let s = ((u * 0.5).sin() * 0.5 + 0.5).clamp(0.08, 1.0);
                let theta = s * 3.8 * PI + arm;
                let r = s * 0.95 * layer;
                (r * theta.cos(), r * theta.sin())
            }
        }
    }
}

impl Default for VizState {
    fn default() -> Self {
        Self::new()
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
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

    #[test]
    fn passive_profiler_detects_120bpm_pulse() {
        let tap = AudioVizTap::new();
        // Synthesize 6 seconds of 120 BPM kick pulses (every 0.5s = 22050 frames) pushed in burst chunks
        let total_frames = (SAMPLE_RATE as usize) * 6;
        let beat_period = (SAMPLE_RATE as usize) / 2;
        let chunk_frames = 1024;
        let mut f = 0usize;
        while f < total_frames {
            let mut stereo = Vec::with_capacity(chunk_frames * 2);
            for i in 0..chunk_frames {
                let idx = f + i;
                let phase_in_beat = idx % beat_period;
                let env = if phase_in_beat < 2200 {
                    1.0 - (phase_in_beat as f32 / 2200.0)
                } else {
                    0.06
                };
                let s = ((2.0 * PI * 80.0 * idx as f32 / SAMPLE_RATE).sin() * env * 0.65) as f64;
                stereo.push(s);
                stereo.push(s);
            }
            tap.push_stereo_f64(&stereo);
            f += chunk_frames;
        }

        let (bpm, energy, _, _, _, _) = tap
            .take_passive_profile()
            .expect("Expected passive profile summary");
        assert!(
            (112.0..=128.0).contains(&bpm),
            "Expected ~120 BPM from sample-clock passive profiler, got {bpm}"
        );
        assert!(energy > 0.1);
    }

    #[test]
    fn black_hole_regimes_and_quality_dims_are_valid() {
        assert_eq!(VizQuality::Normal.black_hole_dims(), (128, 72));
        assert_eq!(VizQuality::Extra.black_hole_dims(), (192, 108));

        let mut viz = VizState::new();
        viz.mode = VizMode::BlackHole;
        let expected = [
            "Gargantua",
            "Quasar Jet",
            "Kerr Spin",
            "Tidal Surge",
            "Void Corona",
        ];
        for (i, label) in expected.iter().enumerate() {
            viz.track_seed = i as u64;
            assert_eq!(viz.active_formula_label(), Some(*label));
        }
    }

    #[test]
    fn waveform_collector_captures_peaks_and_leaves_unvisited_zero() {
        let tap = AudioVizTap::new();
        tap.set_waveform_recording(true);
        tap.reset_waveform("spotify:track:wf1", 120_000, None);
        // Position at 60s + 480ms sync delay => ~bin 60
        tap.update_waveform_position(60_480, 120_000);
        let samples: Vec<f64> = (0..3_528).map(|_| 0.25).collect();
        tap.push_stereo_f64(&samples);

        let (uri, dur, bins) = tap.take_dirty_waveform().expect("Expected dirty waveform");
        assert_eq!(uri, "spotify:track:wf1");
        assert_eq!(dur, 120_000);
        assert!(bins[120] > 50, "Expected recorded peak at bin 120, got {}", bins[120]);
        assert_eq!(bins[0], 0, "Unvisited bin must stay honest zero");
        assert!(tap.take_dirty_waveform().is_none(), "Dirty flag should clear after take");

        // Continuous playback for 5s fills consecutive bins smoothly without barcode gaps
        tap.reset_waveform("spotify:track:wf2", 120_000, None);
        tap.update_waveform_position(480, 120_000);
        // 5 seconds at 44.1 kHz = 220,500 stereo frames = 125 chunks of 1,764 frames
        for _ in 0..125 {
            tap.push_stereo_f64(&samples);
        }
        let (_, _, dense) = tap.take_dirty_waveform().expect("Expected dense waveform");
        for i in 0..10 {
            assert!(dense[i] > 0, "Expected continuous bin {i} to be captured without gap");
        }

        // Volume independence: 10% log attenuation (0.005) and 100% (1.0) produce identical bins
        let loud: Vec<f64> = (0..3_528).map(|_| 0.30).collect();
        let quiet: Vec<f64> = (0..3_528).map(|_| 0.30 * 0.005).collect();
        tap.reset_waveform("spotify:track:vol1", 120_000, None);
        tap.set_mixer_attenuation(1.0);
        tap.update_waveform_position(30_480, 120_000);
        tap.push_stereo_f64(&loud);
        let (_, _, b_loud) = tap.take_dirty_waveform().unwrap();

        tap.reset_waveform("spotify:track:vol2", 120_000, None);
        tap.set_mixer_attenuation(0.005);
        tap.update_waveform_position(30_480, 120_000);
        tap.push_stereo_f64(&quiet);
        let (_, _, b_quiet) = tap.take_dirty_waveform().unwrap();
        assert_eq!(
            b_loud[60], b_quiet[60],
            "Exact SoftMixer attenuation compensation must produce identical bin values at any volume"
        );

        // When recording is off, nothing is captured
        tap.set_waveform_recording(false);
        tap.update_waveform_position(10_480, 120_000);
        tap.push_stereo_f64(&samples);
        assert!(tap.take_dirty_waveform().is_none());
    }

    #[test]
    fn waveform_collector_does_not_pin_peak_monotonically() {
        let tap = AudioVizTap::new();
        tap.set_waveform_recording(true);
        tap.set_mixer_attenuation(1.0);
        tap.reset_waveform("spotify:track:decay", 120_000, None);

        let loud: Vec<f64> = (0..3_528).map(|_| 0.80).collect();
        tap.update_waveform_position(30_480, 120_000);
        tap.push_stereo_f64(&loud);
        let (_, _, first) = tap.take_dirty_waveform().unwrap();

        let quiet: Vec<f64> = (0..3_528).map(|_| 0.10).collect();
        tap.update_waveform_position(30_480, 120_000);
        tap.push_stereo_f64(&quiet);
        let (_, _, second) = tap.take_dirty_waveform().unwrap();

        assert!(
            second[60] < first[60],
            "Quieter revisit should decrease bin instead of pinning peak ({} -> {})",
            first[60],
            second[60]
        );
    }

    #[test]
    fn stale_frames_do_not_step_simulations() {
        let tap = AudioVizTap::new();
        tap.set_enabled(true);
        let mut viz = VizState::new();
        viz.mode = VizMode::Reaction;
        // Advance until stale_frames reaches 18
        for _ in 0..18 {
            viz.update(&tap, true, 1.0 / 60.0);
        }
        assert_eq!(viz.stale_frames, 18);
        let wave_r_at_stale = viz.reaction.wave_r;
        for _ in 0..10 {
            viz.update(&tap, true, 1.0 / 60.0);
        }
        assert!(viz.stale_frames >= 28);
        assert_eq!(
            viz.reaction.wave_r, wave_r_at_stale,
            "ReactionSim must not step when stale_frames >= 18"
        );
    }

    #[test]
    fn passive_and_waveform_frame_counters_are_independent() {
        let tap = AudioVizTap::new();
        tap.set_waveform_recording(true);
        tap.reset_waveform("spotify:track:indep", 120_000, None);
        tap.update_waveform_position(30_480, 120_000);

        // Hold passive mutex so passive.try_lock() fails
        let _passive_guard = tap.passive.lock().unwrap();
        let samples: Vec<f64> = (0..3_528).map(|_| 0.25).collect();
        tap.push_stereo_f64(&samples);

        assert!(
            tap.passive_frames.load(Ordering::Relaxed) >= 1_764,
            "passive_frames must remain accumulated while passive lock is contended"
        );
        assert_eq!(
            tap.waveform_frames.load(Ordering::Relaxed),
            0,
            "waveform_frames must reset independently when waveform ingests"
        );
        assert!(
            tap.take_dirty_waveform().is_some(),
            "waveform must still capture even while passive lock is contended"
        );
    }
}
