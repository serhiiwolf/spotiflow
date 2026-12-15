#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_output;
mod audio_viz;
mod bridge;
mod cache;
mod config;
mod models;
mod recommendations;
mod spotify;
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
use tracing_subscriber::EnvFilter;

fn main() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("spotiflow=info,librespot=warn"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let config = AppConfig::load().expect("Failed to initialize Spotiflow configuration");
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

            let bounds = Bounds::centered(None, size(px(1260.0), px(780.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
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
            cx.open_window(options, move |window, cx| {
                cx.new(|cx| SpotiflowApp::new(ui_bridge, ui_device_name, prefs, window, cx))
            })
            .expect("Failed to open Spotiflow window");

            cx.activate(true);
        });
}
