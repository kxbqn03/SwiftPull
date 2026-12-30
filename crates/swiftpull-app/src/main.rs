#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

extern crate gpui_kit as gpui;

mod app;
mod mini_widget;
mod theme_glass;
mod tray_win;
mod views;

use app::SwiftPullApp;
use app_service::AppController;
use gpui_kit::assets::AllAssets;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use std::sync::Arc;

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let controller = match AppController::new_default() {
        Ok(c) => Arc::new(c),
        Err(e) => {
            eprintln!("SwiftPull failed to initialize: {e}");
            std::process::exit(1);
        }
    };
    let cfg = controller.config();
    let dark_mode = cfg.dark_mode;
    let glass_material = cfg.glass_material;
    let args_hidden = std::env::args().any(|a| {
        a.eq_ignore_ascii_case("--autostart") || a.eq_ignore_ascii_case("--minimized")
    });
    let force_visible_for_test = std::env::var("SWIFTPULL_INITIAL_PAGE").is_ok();
    let start_hidden = !force_visible_for_test && (args_hidden || cfg.start_minimized_to_tray);
    let controller_for_app = controller.clone();

    gpui_kit::application()
        .with_assets(AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let mode = if dark_mode {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            Theme::change(mode, None, cx);

            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
            let window_options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(960.), px(640.))),
                window_background: theme_glass::to_window_background(glass_material),
                titlebar: Some(TitlebarOptions {
                    title: Some("SwiftPull — Rust 多线程下载器".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };

            let tray_rx = tray_win::start_system_tray();
            let ctrl = controller_for_app.clone();
            gpui_kit::open_window(window_options, cx, move |window, cx| {
                let ctrl_close = ctrl.clone();
                window.on_window_should_close(cx, move |_window, _cx| {
                    if tray_win::is_force_quit() {
                        return true;
                    }
                    if ctrl_close.config().minimize_to_tray {
                        tray_win::hide_main_window();
                        false
                    } else {
                        true
                    }
                });
                if start_hidden {
                    cx.spawn(async move |_| {
                        std::thread::sleep(std::time::Duration::from_millis(60));
                        tray_win::hide_main_window();
                    })
                    .detach();
                }
                cx.new(|cx| SwiftPullApp::new(ctrl.clone(), tray_rx, window, cx))
            })
            .detach_and_log_err(cx);
        });

    controller.shutdown();
}
