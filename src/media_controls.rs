use crate::bridge::CoreBridge;
use crate::models::{PlaybackSnapshot, UiCommand};
use gpui::Window;
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
};
use std::time::{Duration, Instant};
use tracing::{info, warn};

/// Bridges OS global media keys + Windows SMTC (and Linux MPRIS) with `CoreBridge`.
pub struct OsMediaControls {
    controls: MediaControls,
    last_track_uri: Option<String>,
    last_playing: Option<bool>,
    last_position_ms: u32,
    last_sync_at: Instant,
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

        if let Err(e) = controls.attach(move |event: MediaControlEvent| match event {
            MediaControlEvent::Play => {
                bridge.send(UiCommand::Play);
            }
            MediaControlEvent::Pause => {
                bridge.send(UiCommand::Pause);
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
            last_position_ms: 0,
            last_sync_at: Instant::now(),
        })
    }

    pub fn sync(&mut self, snapshot: &PlaybackSnapshot) {
        let cur_uri = snapshot.current_track.as_ref().map(|t| t.uri.clone());
        let track_changed = cur_uri != self.last_track_uri;
        if track_changed {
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
            } else {
                let _ = self.controls.set_metadata(MediaMetadata::default());
            }
            self.last_track_uri = cur_uri;
        }

        let playing_state = snapshot.current_track.as_ref().map(|_| snapshot.is_playing);
        let expected_ms = if self.last_playing == Some(true) {
            self.last_position_ms.saturating_add(
                self.last_sync_at.elapsed().as_millis().min(u32::MAX as u128) as u32,
            )
        } else {
            self.last_position_ms
        };
        let seeked = match playing_state {
            Some(true) => snapshot.position_ms.abs_diff(expected_ms) > 1500,
            Some(false) => snapshot.position_ms.abs_diff(self.last_position_ms) > 250,
            None => false,
        };
        if playing_state != self.last_playing || track_changed || seeked {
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
            self.last_position_ms = snapshot.position_ms;
            self.last_sync_at = Instant::now();
        }
    }
}
