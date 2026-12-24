use crate::audio_viz::AudioVizTap;
use crate::models::AudioOutputDevice;
use cpal::traits::{DeviceTrait, HostTrait};
use librespot::playback::{
    audio_backend::{Sink, SinkError, SinkResult},
    config::AudioFormat,
    convert::Converter,
    decoder::AudioPacket,
    mixer::VolumeGetter,
    NUM_CHANNELS, SAMPLE_RATE,
};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tracing::{info, warn};

const DEFAULT_DEVICE_POLL_INTERVAL: Duration = Duration::from_millis(500);
const REOPEN_RETRY_INTERVAL: Duration = Duration::from_millis(500);
const DRAIN_STALL_TIMEOUT: Duration = Duration::from_millis(450);

/// Shared controller between UI/bridge and the live audio output sink.
///
/// - `desired_device == None` means **System Default** (automatically follows Windows'
///   primary audio output device whenever headphones disconnect or change).
/// - `desired_device == Some(name)` pins playback to a specific WASAPI output device,
///   with automatic fallback to System Default if that device disappears.
pub struct AudioOutputControl {
    desired_device: Mutex<Option<String>>,
    active_device: Mutex<Option<String>>,
    generation: AtomicU64,
}

impl AudioOutputControl {
    pub fn new(initial_device: Option<String>) -> Self {
        let normalized = initial_device
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self {
            desired_device: Mutex::new(normalized),
            active_device: Mutex::new(None),
            generation: AtomicU64::new(1),
        }
    }

    pub fn desired_device(&self) -> Option<String> {
        self.desired_device
            .lock()
            .ok()
            .and_then(|g| g.clone())
    }

    pub fn active_device(&self) -> Option<String> {
        self.active_device
            .lock()
            .ok()
            .and_then(|g| g.clone())
    }

    pub fn set_desired_device(&self, device: Option<String>) {
        let normalized = device
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Ok(mut guard) = self.desired_device.lock() {
            *guard = normalized;
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub fn set_active_device(&self, name: Option<String>) {
        if let Ok(mut guard) = self.active_device.lock() {
            *guard = name;
        }
    }
}

/// Queries the current OS default playback device name (live WASAPI `GetDefaultAudioEndpoint`).
pub fn default_output_device_name() -> Option<String> {
    let host = cpal::default_host();
    host.default_output_device()
        .and_then(|d| d.name().ok())
}

/// Enumerates all available audio output devices on the default host (WASAPI on Windows).
/// The current OS default device is placed first and marked with `is_default = true`.
pub fn list_output_devices() -> Vec<AudioOutputDevice> {
    let host = cpal::default_host();
    let default_name = host
        .default_output_device()
        .and_then(|d| d.name().ok());

    let mut seen = HashSet::new();
    let mut devices = Vec::new();

    if let Ok(iter) = host.output_devices() {
        for dev in iter {
            if let Ok(name) = dev.name() {
                if name.trim().is_empty() || !seen.insert(name.clone()) {
                    continue;
                }
                let is_default = default_name.as_deref() == Some(name.as_str());
                devices.push(AudioOutputDevice { name, is_default });
            }
        }
    }

    // Ensure default device is always included even if output_devices() skipped it
    if let Some(ref def) = default_name {
        if !def.trim().is_empty() && seen.insert(def.clone()) {
            devices.push(AudioOutputDevice {
                name: def.clone(),
                is_default: true,
            });
        }
    }

    devices.sort_by(|a, b| {
        b.is_default
            .cmp(&a.is_default)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    devices
}

/// Hot-swappable Rodio/WASAPI audio sink for `librespot`.
///
/// Automatically follows Windows default output device changes (e.g. switching headphones
/// when one pair runs out of battery) and supports instant mid-track device switching from
/// Settings without reconnecting Spotify.
pub struct DynamicRodioSink {
    control: Arc<AudioOutputControl>,
    tap: Arc<AudioVizTap>,
    soft_volume: Arc<Mutex<Box<dyn VolumeGetter + Send>>>,
    format: AudioFormat,
    rodio_sink: Option<rodio::Sink>,
    _stream: Option<rodio::OutputStream>,
    opened_device_name: Option<String>,
    applied_generation: u64,
    stream_broken: Arc<AtomicBool>,
    polled_default: Arc<Mutex<Option<String>>>,
    poll_stop: Arc<(Mutex<bool>, Condvar)>,
    poll_thread: Option<thread::JoinHandle<()>>,
    last_reopen_attempt: Instant,
    playing: bool,
}

impl DynamicRodioSink {
    pub fn new(
        control: Arc<AudioOutputControl>,
        tap: Arc<AudioVizTap>,
        soft_volume: Arc<Mutex<Box<dyn VolumeGetter + Send>>>,
        format: AudioFormat,
    ) -> Self {
        let now = Instant::now();
        let polled_default = Arc::new(Mutex::new(None));
        let poll_stop = Arc::new((Mutex::new(false), Condvar::new()));
        let poll_thread = {
            let polled = polled_default.clone();
            let stop_pair = poll_stop.clone();
            thread::Builder::new()
                .name("spotiflow-audio-watch".to_string())
                .spawn(move || {
                    let (lock, cvar) = &*stop_pair;
                    loop {
                        let live = default_output_device_name();
                        if let Ok(mut guard) = polled.lock() {
                            *guard = live;
                        }
                        let guard = match lock.lock() {
                            Ok(g) => g,
                            Err(e) => e.into_inner(),
                        };
                        if *guard {
                            break;
                        }
                        let (guard, _) = match cvar.wait_timeout(guard, DEFAULT_DEVICE_POLL_INTERVAL)
                        {
                            Ok(res) => res,
                            Err(e) => e.into_inner(),
                        };
                        if *guard {
                            break;
                        }
                    }
                })
                .ok()
        };

        let mut sink = Self {
            control,
            tap,
            soft_volume,
            format,
            rodio_sink: None,
            _stream: None,
            opened_device_name: None,
            applied_generation: 0,
            stream_broken: Arc::new(AtomicBool::new(false)),
            polled_default,
            poll_stop,
            poll_thread,
            last_reopen_attempt: now - REOPEN_RETRY_INTERVAL,
            playing: false,
        };
        sink.ensure_output_ready();
        sink
    }

    fn cached_default_changed(&self) -> Option<String> {
        let live_default = self.polled_default.try_lock().ok()?.clone()?;
        if Some(live_default.as_str()) != self.opened_device_name.as_deref() {
            Some(live_default)
        } else {
            None
        }
    }

    fn resolve_target_device(
        host: &cpal::Host,
        desired: Option<&str>,
    ) -> Option<(cpal::Device, String)> {
        if let Some(target_name) = desired {
            if let Ok(mut devices) = host.output_devices() {
                if let Some(dev) =
                    devices.find(|d| d.name().ok().as_deref() == Some(target_name))
                {
                    let name = dev.name().unwrap_or_else(|_| target_name.to_string());
                    return Some((dev, name));
                }
            }
            warn!(
                "Configured audio output '{}' not available; falling back to system default",
                target_name
            );
        }

        let dev = host.default_output_device()?;
        let name = dev.name().unwrap_or_else(|_| "System Default".to_string());
        Some((dev, name))
    }

    fn open_device_stream(
        device: cpal::Device,
        format: AudioFormat,
        broken_flag: Arc<AtomicBool>,
    ) -> Result<(rodio::Sink, rodio::OutputStream), String> {
        let default_config = device
            .default_output_config()
            .map_err(|e| format!("default_output_config failed: {e}"))?;

        let target_rate = cpal::SampleRate(SAMPLE_RATE);
        let config = device
            .supported_output_configs()
            .ok()
            .and_then(|cfgs| {
                let stereo: Vec<_> = cfgs
                    .filter(|c| c.channels() == NUM_CHANNELS as cpal::ChannelCount)
                    .collect();
                stereo
                    .iter()
                    .find_map(|c| c.try_with_sample_rate(target_rate))
                    .or_else(|| {
                        stereo
                            .iter()
                            .find_map(|c| c.try_with_sample_rate(default_config.sample_rate()))
                    })
            })
            .unwrap_or(default_config);

        let sample_format = match format {
            AudioFormat::F64 => cpal::SampleFormat::F64,
            AudioFormat::F32 => cpal::SampleFormat::F32,
            AudioFormat::S32 => cpal::SampleFormat::I32,
            AudioFormat::S24 | AudioFormat::S24_3 => cpal::SampleFormat::I24,
            AudioFormat::S16 => cpal::SampleFormat::I16,
        };

        let cb_flag = broken_flag.clone();
        let error_cb = move |err: cpal::StreamError| {
            warn!("Audio output stream error (will hot-swap): {err}");
            cb_flag.store(true, Ordering::SeqCst);
        };

        let mut stream = match rodio::OutputStreamBuilder::default()
            .with_device(device.clone())
            .with_config(&config.config())
            .with_sample_format(sample_format)
            .with_error_callback(error_cb.clone())
            .open_stream()
        {
            Ok(exact) => exact,
            Err(e) => {
                warn!("Unable to open exact Rodio stream ({e}), falling back to device default");
                rodio::OutputStreamBuilder::from_device(device)
                    .map_err(|e| format!("from_device failed: {e}"))?
                    .with_error_callback(error_cb)
                    .open_stream_or_fallback()
                    .map_err(|e| format!("open_stream_or_fallback failed: {e}"))?
            }
        };

        stream.log_on_drop(false);
        let sink = rodio::Sink::connect_new(stream.mixer());
        Ok((sink, stream))
    }

    fn drop_current_stream(&mut self) {
        if let Some(sink) = self.rodio_sink.take() {
            // Stop immediately without blocking on a potentially dead WASAPI stream
            sink.stop();
        }
        self._stream = None;
    }

    /// Checks whether the output stream needs to be opened or hot-swapped.
    fn ensure_output_ready(&mut self) {
        let current_gen = self.control.generation();
        let gen_changed = current_gen != self.applied_generation;
        let broken = self.stream_broken.load(Ordering::Acquire);
        let no_sink = self.rodio_sink.is_none();

        let desired = self.control.desired_device();
        let mut default_changed = false;

        if !gen_changed && !broken && !no_sink && desired.is_none() {
            if let Some(live_default) = self.cached_default_changed() {
                info!(
                    "System default audio output changed: {:?} -> {:?}",
                    self.opened_device_name, live_default
                );
                default_changed = true;
            }
        }

        if !gen_changed && !broken && !no_sink && !default_changed {
            return;
        }

        // Throttle retry attempts when no audio device is currently connected
        if !gen_changed
            && !default_changed
            && no_sink
            && self.last_reopen_attempt.elapsed() < REOPEN_RETRY_INTERVAL
        {
            return;
        }
        self.last_reopen_attempt = Instant::now();

        self.drop_current_stream();
        self.applied_generation = current_gen;

        let host = cpal::default_host();
        let Some((device, resolved_name)) = Self::resolve_target_device(&host, desired.as_deref())
        else {
            warn!("No audio output device available right now");
            self.opened_device_name = None;
            self.control.set_active_device(None);
            return;
        };

        let new_broken = Arc::new(AtomicBool::new(false));
        match Self::open_device_stream(device, self.format, new_broken.clone()) {
            Ok((sink, stream)) => {
                if self.playing {
                    sink.play();
                } else {
                    sink.pause();
                }
                info!("Opened audio output device: {}", resolved_name);
                self.rodio_sink = Some(sink);
                self._stream = Some(stream);
                self.opened_device_name = Some(resolved_name.clone());
                self.stream_broken = new_broken;
                self.control.set_active_device(Some(resolved_name));
                self.tap.reset();
            }
            Err(e) => {
                warn!("Failed to open audio output '{}': {e}", resolved_name);
                self.opened_device_name = None;
                self.stream_broken = new_broken;
                self.control.set_active_device(None);
            }
        }
    }
}

impl Drop for DynamicRodioSink {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.poll_stop;
        if let Ok(mut stop) = lock.lock() {
            *stop = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.poll_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Sink for DynamicRodioSink {
    fn start(&mut self) -> SinkResult<()> {
        self.playing = true;
        self.tap.reset();
        self.ensure_output_ready();
        if let Some(ref sink) = self.rodio_sink {
            sink.play();
        }
        Ok(())
    }

    fn stop(&mut self) -> SinkResult<()> {
        self.playing = false;
        self.tap.reset();
        if self.stream_broken.load(Ordering::Acquire) {
            self.drop_current_stream();
        } else if let Some(ref sink) = self.rodio_sink {
            sink.pause();
        }
        Ok(())
    }

    fn write(&mut self, packet: AudioPacket, converter: &mut Converter) -> SinkResult<()> {
        self.ensure_output_ready();

        let Some(ref sink) = self.rodio_sink else {
            // No audio output device available yet — pace slightly and wait for reconnection
            thread::sleep(Duration::from_millis(20));
            return Ok(());
        };

        if let AudioPacket::Samples(ref samples) = packet {
            if let Ok(vg) = self.soft_volume.try_lock() {
                self.tap.set_mixer_attenuation(vg.attenuation_factor() as f32);
            }
            self.tap.push_stereo_f64(samples);
        }

        let samples = packet
            .samples()
            .map_err(|e| SinkError::OnWrite(e.to_string()))?;
        let samples_f32: &[f32] = &converter.f64_to_f32(samples);
        let source = rodio::buffer::SamplesBuffer::new(
            NUM_CHANNELS as cpal::ChannelCount,
            SAMPLE_RATE,
            samples_f32,
        );
        sink.append(source);

        // Keep ~480ms buffer (26 chunks) synced with AudioVizTap delay, while staying
        // responsive to device hot-swap, WASAPI errors, or stalled/disconnected outputs.
        let mut last_len = sink.len();
        let mut last_progress = Instant::now();

        while self.playing && sink.len() > 26 {
            if self.control.generation() != self.applied_generation
                || self.stream_broken.load(Ordering::Acquire)
            {
                break;
            }

            if self.control.desired_device().is_none() {
                if let Some(live_default) = self.cached_default_changed() {
                    info!(
                        "Default audio output changed during playback: {:?} -> {:?}",
                        self.opened_device_name, live_default
                    );
                    self.stream_broken.store(true, Ordering::SeqCst);
                    break;
                }
            }

            let cur_len = sink.len();
            if cur_len < last_len {
                last_len = cur_len;
                last_progress = Instant::now();
            } else if last_progress.elapsed() >= DRAIN_STALL_TIMEOUT {
                warn!("Audio output buffer stalled (device likely disconnected); triggering hot-swap");
                self.stream_broken.store(true, Ordering::SeqCst);
                break;
            }

            thread::sleep(Duration::from_millis(10));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::AudioOutputControl;

    #[test]
    fn audio_output_control_tracks_generation_and_normalizes_empty() {
        let ctrl = AudioOutputControl::new(Some("   ".to_string()));
        assert_eq!(ctrl.desired_device(), None);
        let g0 = ctrl.generation();

        ctrl.set_desired_device(Some("  Headphones (Sony) ".to_string()));
        assert_eq!(ctrl.desired_device().as_deref(), Some("Headphones (Sony)"));
        assert!(ctrl.generation() > g0);

        let g1 = ctrl.generation();
        ctrl.set_desired_device(None);
        assert_eq!(ctrl.desired_device(), None);
        assert!(ctrl.generation() > g1);

        ctrl.set_active_device(Some("Speakers (Realtek)".to_string()));
        assert_eq!(ctrl.active_device().as_deref(), Some("Speakers (Realtek)"));
    }
}
