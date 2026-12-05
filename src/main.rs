#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod cache;
mod config;
mod models;
mod spotify;
mod ui;

use crate::bridge::CoreBridge;
use crate::config::AppConfig;
use crate::models::UiCommand;
use crate::ui::app::SpotiflowApp;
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
    let bridge = CoreBridge::spawn(config);
    let shutdown_bridge = bridge.clone();

    Application::new().run(move |cx: &mut App| {
        cx.on_window_closed(move |cx| {
            if cx.windows().is_empty() {
                shutdown_bridge.send(UiCommand::Shutdown);
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1160.0), px(740.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(860.0), px(560.0))),
            titlebar: Some(TitlebarOptions {
                title: Some("Spotiflow".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        let ui_bridge = bridge.clone();
        let ui_device_name = device_name.clone();
        cx.open_window(options, move |window, cx| {
            cx.new(|cx| SpotiflowApp::new(ui_bridge, ui_device_name, window, cx))
        })
        .expect("Failed to open Spotiflow window");

        cx.activate(true);
    });
}
