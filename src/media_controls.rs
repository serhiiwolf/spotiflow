use crate::bridge::CoreBridge;
use crate::models::{PlaybackSnapshot, UiCommand};
use gpui::Window;
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tracing::{info, warn};

/// Bridges OS global media keys + Windows SMTC (and Linux MPRIS) with `CoreBridge`.
pub struct OsMediaControls {
    controls: MediaControls,
    last_track_uri: Option<String>,
    last_playing: Option<bool>,
    playing_flag: Arc<AtomicBool>,
}

impl OsMediaControls {
    pub fn attach(window: &Window, bridge: CoreBridge) -> Option<Self> {
        #[cfg(target_os = "windows")]
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match HasWindowHandle::window_handle(window) {
                Ok(handle) => match handle.as_raw() {
                    RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as *mut std::ffi::c_void),
                    _ => None,
                },
                Err(e) => {
                    warn!("OS media controls: failed to get Win32 HWND: {e}");
                    None
                }
            }
        };

        #[cfg(not(target_os = "windows"))]
        let hwnd: Option<*mut std::ffi::c_void> = {
            let _ = window;
            None
        };

        #[cfg(target_os = "windows")]
        if hwnd.is_none() {
            warn!("OS media controls skipped: no Win32 HWND available");
            return None;
        }

        let config = PlatformConfig {
            dbus_name: "spotiflow",
            display_name: "Spotiflow",
            hwnd,
        };

        let mut controls = match MediaControls::new(config) {
            Ok(c) => c,
            Err(e) => {
                warn!("Failed to initialize OS media controls: {e:?}");
                return None;
            }
        };

        let playing_flag = Arc::new(AtomicBool::new(false));
        let playing_for_cb = playing_flag.clone();
        if let Err(e) = controls.attach(move |event: MediaControlEvent| match event {
            MediaControlEvent::Play => {
                if !playing_for_cb.load(Ordering::Relaxed) {
                    bridge.send(UiCommand::TogglePlayPause);
                }
            }
            MediaControlEvent::Pause => {
                if playing_for_cb.load(Ordering::Relaxed) {
                    bridge.send(UiCommand::TogglePlayPause);
                }
            }
            MediaControlEvent::Toggle => {
                bridge.send(UiCommand::TogglePlayPause);
            }
            MediaControlEvent::Next => {
                bridge.send(UiCommand::NextTrack);
            }
            MediaControlEvent::Previous => {
                bridge.send(UiCommand::PrevTrack);
            }
            MediaControlEvent::SetPosition(MediaPosition(dur)) => {
                bridge.send(UiCommand::SeekMs(dur.as_millis() as u32));
            }
            MediaControlEvent::SetVolume(vol) => {
                bridge.send(UiCommand::SetVolume((vol as f32).clamp(0.0, 1.0)));
            }
            _ => {}
        }) {
            warn!("Failed to attach OS media controls callback: {e:?}");
            return None;
        }

        info!("OS media controls (SMTC / MPRIS) attached");
        Some(Self {
            controls,
            last_track_uri: None,
            last_playing: None,
            playing_flag,
        })
    }

    pub fn sync(&mut self, snapshot: &PlaybackSnapshot) {
        self.playing_flag
            .store(snapshot.is_playing, Ordering::Relaxed);
        let cur_uri = snapshot.current_track.as_ref().map(|t| t.uri.clone());
        if cur_uri != self.last_track_uri {
            if let Some(ref track) = snapshot.current_track {
                let duration = (track.duration_ms > 0)
                    .then(|| Duration::from_millis(track.duration_ms as u64));
                let _ = self.controls.set_metadata(MediaMetadata {
                    title: Some(&track.name),
                    artist: Some(&track.artists),
                    album: (!track.album.is_empty()).then_some(track.album.as_str()),
                    cover_url: track.cover_url.as_deref(),
                    duration,
                });
            }
            self.last_track_uri = cur_uri;
        }

        let playing_state = snapshot.current_track.as_ref().map(|_| snapshot.is_playing);
        if playing_state != self.last_playing {
            let playback = match playing_state {
                Some(true) => MediaPlayback::Playing {
                    progress: Some(MediaPosition(Duration::from_millis(
                        snapshot.position_ms as u64,
                    ))),
                },
                Some(false) => MediaPlayback::Paused {
                    progress: Some(MediaPosition(Duration::from_millis(
                        snapshot.position_ms as u64,
                    ))),
                },
                None => MediaPlayback::Stopped,
            };
            let _ = self.controls.set_playback(playback);
            self.last_playing = playing_state;
        }
    }
}
