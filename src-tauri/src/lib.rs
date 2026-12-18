//! # 应用主入口核心约束
//!
//! 本文件实现以下约束，修改前请确认改动不会破坏其中任何一条：
//!
//! 1. **任何系统下只允许一个应用实例** —— 通过 `tauri_plugin_single_instance` 实现，
//!    第二次启动时由插件回调显示已有实例的设置窗口，第二个进程立即退出。
//! 2. **常驻状态栏，关闭窗口不退出** —— 主窗口与面板窗口的 `CloseRequested` 均只隐藏窗口并
//!    阻止关闭；退出统一通过托盘右键菜单「退出」。macOS 使用 Accessory 激活策略隐藏 Dock 图标。
//! 3. **首次启动引导** —— 首次启动且尚未添加平台时自动显示设置窗口；后续启动默认隐藏。
//!
//! 其他平台（Linux）同样保持托盘常驻，不因关闭窗口而退出。
//!
//! ⚠️  调整上述行为前，请先与维护者确认，并同步更新本注释。

mod commands;
mod events;
mod kuma;
mod model;
mod poller;
mod service;
mod store;
mod updater;
mod windows;

use service::{
    build_view, global_status, restart_platform_task, sync_autostart, tray_icon_bytes, AppRuntime,
};
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::Manager;
use tauri_plugin_log::{Target, TargetKind};
use tauri_plugin_notification::NotificationExt;

/// 显示主窗口（设置页）：show → unminimize → set_focus。
pub(crate) fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 单实例插件必须最先注册：后续启动由插件回调显示已有实例后立即退出。
    // 仅 desktop 支持；mobile 走空 builder，两分支类型一致以支持链式调用。
    #[cfg(desktop)]
    let builder =
        tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            show_main_window(app);
        }));

    #[cfg(not(desktop))]
    let builder = tauri::Builder::default();

    builder
        .manage(updater::PkgBytes::default())
        .manage(updater::MetadataCache::default())
        .manage(windows::PanelState::default())
        // 日志输出到 stdout / LogDir / Webview；失败时降级到 stdout。
        .plugin(
            tauri_plugin_log::Builder::new()
                .targets([
                    Target::new(TargetKind::Stdout),
                    Target::new(TargetKind::LogDir { file_name: None }),
                    Target::new(TargetKind::Webview),
                ])
                .level(if cfg!(debug_assertions) {
                    log::LevelFilter::Debug
                } else {
                    log::LevelFilter::Info
                })
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let state_path = app
                .path()
                .app_data_dir()?
                .join("meerkat")
                .join("state.json");
            let store = Arc::new(store::Store::load(state_path));
            let first_launch = store.read(|state| !state.has_launched);
            let platforms = store.read(|state| state.platforms.clone());
            let autostart = store.read(|state| state.settings.autostart);
            store
                .mutate(|state| {
                    state.has_launched = true;
                })
                .map_err(std::io::Error::other)?;
            app.manage(AppRuntime::new(store.clone()));

            sync_autostart(app.handle(), autostart);

            // 托盘图标与右键菜单
            let settings_item = MenuItem::with_id(app, "settings", "设置", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&settings_item, &quit_item])?;
            let initial_status = store.read(|state| {
                let view = build_view(state, String::new());
                global_status(&view)
            });
            let tray_icon = tauri::image::Image::from_bytes(tray_icon_bytes(initial_status))?;
            TrayIconBuilder::with_id("main")
                .icon(tray_icon)
                .tooltip("Meerkat")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "settings" => show_main_window(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    let app = tray.app_handle();
                    match event {
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            rect,
                            position,
                            ..
                        } => {
                            windows::record_tray(app, rect, position);
                            windows::toggle_panel(app);
                        }
                        TrayIconEvent::Enter { rect, position, .. }
                        | TrayIconEvent::Move { rect, position, .. } => {
                            windows::record_tray(app, rect, position);
                        }
                        _ => {}
                    }
                })
                .build(app)?;

            // 点击系统通知（tap）打开状态栏面板
            let notify_app = app.handle().clone();
            app.notification().on_action(move |action| {
                if action.action_id() == "tap" {
                    windows::show_panel(&notify_app);
                }
            })?;

            // 启动平台独立轮询：冷启动首轮只建立基线
            for platform in platforms {
                app.state::<AppRuntime>()
                    .baseline_pending
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .insert(platform.id.clone());
                restart_platform_task(app.handle(), &platform.id, platform.interval_sec, true);
            }

            if first_launch && store.read(|state| state.platforms.is_empty()) {
                show_main_window(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| match window.label() {
            "main" => {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    let _ = window.hide();
                    api.prevent_close();
                }
            }
            "panel" => match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    let _ = window.hide();
                    api.prevent_close();
                }
                tauri::WindowEvent::Focused(false) => {
                    let _ = window.hide();
                    windows::record_blur_hide(window.app_handle());
                }
                _ => {}
            },
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_state,
            commands::add_platform,
            commands::update_platform,
            commands::delete_platform,
            commands::refresh_platform,
            commands::set_autostart,
            commands::set_theme,
            commands::open_settings,
            commands::hide_panel,
            commands::set_panel_height,
            updater::fetch_update_metadata,
            updater::check_install,
            updater::run_install,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_, _| {});
}
