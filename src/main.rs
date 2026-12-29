#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_output;
mod audio_viz;
mod bridge;
mod cache;
mod config;
mod lyrics;
mod media_controls;
mod models;
mod recommendations;
mod secrets;
mod spotify;
mod tray;
mod ui;
mod viz_sims;

use crate::bridge::CoreBridge;
use crate::config::AppConfig;
use crate::models::UiCommand;
use crate::ui::app::SpotiflowApp;
use crate::ui::assets::SpotiflowAssets;
use gpui::{
    px, size, App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions,
};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tracing_subscriber::EnvFilter;

const MAX_LOG_FILE_BYTES: u64 = 2 * 1024 * 1024;

fn open_log_file(path: &Path) -> Option<Arc<Mutex<File>>> {
    let truncate = std::fs::metadata(path)
        .map(|m| m.len() > MAX_LOG_FILE_BYTES)
        .unwrap_or(false);
    let mut opts = OpenOptions::new();
    opts.create(true).write(true);
    if truncate {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    opts.open(path).ok().map(|f| Arc::new(Mutex::new(f)))
}

fn init_logging(log_path: &Path) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("spotiflow=info,librespot=warn"));

    let log_file = open_log_file(log_path);

    if let Some(panic_file) = log_file.clone() {
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if let Ok(mut f) = panic_file.try_lock() {
                let _ = writeln!(f, "[PANIC] {info}");
                let _ = f.flush();
            }
            prev_hook(info);
        }));
    }

    // In Windows release builds (`windows_subsystem = "windows"`), stderr has no console,
    // so route tracing logs into `%LOCALAPPDATA%\spotiflow\Spotiflow\spotiflow.log`.
    #[cfg(all(windows, not(debug_assertions)))]
    if let Some(file) = log_file {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(move || SharedFileWriter(file.clone()))
            .init();
        return;
    }

    let _ = log_file;
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

#[cfg(all(windows, not(debug_assertions)))]
struct SharedFileWriter(Arc<Mutex<File>>);

#[cfg(all(windows, not(debug_assertions)))]
impl Write for SharedFileWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Ok(mut f) = self.0.lock() {
            f.write(buf)
        } else {
            Ok(buf.len())
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Ok(mut f) = self.0.lock() {
            f.flush()
        } else {
            Ok(())
        }
    }
}

fn main() {
    let _single_instance = match tray::acquire_single_instance() {
        Some(guard) => guard,
        None => return,
    };
    let config = match AppConfig::load() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("Failed to initialize Spotiflow configuration: {err:#}");
            return;
        }
    };
    init_logging(&config.log_path());
    let device_name = config.device_name.clone();
    let ui_prefs_path = config.ui_prefs_path();
    let bridge = CoreBridge::spawn(config);
    let shutdown_bridge = bridge.clone();

    Application::new()
        .with_assets(SpotiflowAssets::new())
        .run(move |cx: &mut App| {
            cx.on_window_closed(move |cx| {
                if cx.windows().is_empty() {
                    shutdown_bridge.send(UiCommand::Shutdown);
                    cx.quit();
                }
            })
            .detach();

            let saved_prefs = crate::ui::theme::load_ui_prefs(&ui_prefs_path);
            let win_w = if saved_prefs.window_width.is_finite() {
                saved_prefs.window_width.clamp(780.0, 3840.0)
            } else {
                1280.0
            };
            let win_h = if saved_prefs.window_height.is_finite() {
                saved_prefs.window_height.clamp(500.0, 2160.0)
            } else {
                800.0
            };
            let bounds = Bounds::centered(None, size(px(win_w), px(win_h)), cx);
            let window_bounds = if saved_prefs.window_maximized {
                WindowBounds::Maximized(bounds)
            } else {
                WindowBounds::Windowed(bounds)
            };
            let options = WindowOptions {
                window_bounds: Some(window_bounds),
                window_min_size: Some(size(px(780.0), px(500.0))),
                is_resizable: true,
                is_movable: true,
                is_minimizable: true,
                titlebar: Some(TitlebarOptions {
                    title: Some("Spotiflow".into()),
                    // Hides system titlebar on Windows while keeping Aero Snap, taskbar title & resize frame!
                    appears_transparent: true,
                    ..Default::default()
                }),
                ..Default::default()
            };

            let ui_bridge = bridge.clone();
            let ui_device_name = device_name.clone();
            let prefs = ui_prefs_path.clone();
            let open_bridge = bridge.clone();
            if let Err(err) = cx.open_window(options, move |window, cx| {
                cx.new(|cx| SpotiflowApp::new(ui_bridge, ui_device_name, prefs, window, cx))
            }) {
                tracing::error!("Failed to open Spotiflow window: {err:#}");
                open_bridge.send(UiCommand::Shutdown);
                cx.quit();
                return;
            }

            cx.activate(true);
        });
}
