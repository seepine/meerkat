//! 暴露给前端的 Tauri 命令。

use crate::kuma::{fetch_snapshot, parse_status_page_url, Fetcher};
use crate::model::{
    AddPlatformInput, ApiError, AppView, UpdatePlatformInput, ALLOWED_INTERVAL_SECS, THEME_MODES,
};
use crate::service::{
    add_platform_to_state, apply_platform_edit, build_platform, current_view, emit_state, now_ms,
    poll_and_broadcast, restart_platform_task, stop_platform_task, AppRuntime, PlatformEdit,
};
use crate::store::Store;
use crate::windows;
use std::sync::Arc;
use tauri::{AppHandle, Manager};

fn validate_title(title: &str) -> Result<String, ApiError> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err(ApiError::invalid_input("标题不能为空"));
    }
    Ok(trimmed.to_string())
}

fn validate_interval(interval_sec: u64) -> Result<(), ApiError> {
    if !ALLOWED_INTERVAL_SECS.contains(&interval_sec) {
        return Err(ApiError::invalid_input("轮询间隔不受支持"));
    }
    Ok(())
}

fn runtime_parts(app: &AppHandle) -> (Arc<Store>, Arc<dyn Fetcher>) {
    let runtime = app.state::<AppRuntime>();
    (runtime.store.clone(), runtime.fetcher.clone())
}

#[tauri::command]
pub fn get_app_state(app: AppHandle) -> AppView {
    current_view(&app)
}

#[tauri::command]
pub async fn add_platform(app: AppHandle, input: AddPlatformInput) -> Result<AppView, ApiError> {
    let title = validate_title(&input.title)?;
    validate_interval(input.interval_sec)?;
    let parsed = parse_status_page_url(&input.status_page_url)?;
    let (store, fetcher) = runtime_parts(&app);
    let monitors = fetch_snapshot(fetcher.as_ref(), &parsed)
        .await
        .map_err(ApiError::from)?;
    let now = now_ms();
    let platform = build_platform(input, title, parsed);
    let platform_id = platform.id.clone();
    let interval_sec = platform.interval_sec;
    store
        .mutate(|state| add_platform_to_state(state, platform, monitors, now))
        .map_err(ApiError::storage)?;
    restart_platform_task(&app, &platform_id, interval_sec, false);
    emit_state(&app);
    Ok(current_view(&app))
}

#[tauri::command]
pub async fn update_platform(
    app: AppHandle,
    input: UpdatePlatformInput,
) -> Result<AppView, ApiError> {
    let title = validate_title(&input.title)?;
    validate_interval(input.interval_sec)?;
    let (store, fetcher) = runtime_parts(&app);
    let existing = store
        .read(|state| state.platform(&input.id).cloned())
        .ok_or_else(|| ApiError::invalid_input("平台不存在"))?;
    let parsed = parse_status_page_url(&input.status_page_url)?;
    let address_changed = parsed.base_url != existing.base_url || parsed.slug != existing.slug;
    let baseline_monitors = if address_changed {
        Some(
            fetch_snapshot(fetcher.as_ref(), &parsed)
                .await
                .map_err(ApiError::from)?,
        )
    } else {
        None
    };
    let interval_changed = existing.interval_sec != input.interval_sec;
    let edit = PlatformEdit {
        title,
        interval_sec: input.interval_sec,
        status_page_url: input.status_page_url.trim().to_string(),
        parsed,
        address_changed,
        baseline_monitors,
    };
    let now = now_ms();
    store
        .mutate(|state| apply_platform_edit(state, &input.id, edit, now))
        .map_err(ApiError::storage)?
        .map_err(ApiError::invalid_input)?;
    if address_changed {
        app.state::<AppRuntime>()
            .baseline_pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&input.id);
    }
    if address_changed || interval_changed {
        restart_platform_task(&app, &input.id, input.interval_sec, false);
    }
    emit_state(&app);
    Ok(current_view(&app))
}

#[tauri::command]
pub fn delete_platform(app: AppHandle, id: String) -> Result<AppView, ApiError> {
    stop_platform_task(&app, &id);
    let runtime = app.state::<AppRuntime>();
    runtime
        .baseline_pending
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&id);
    let removed = runtime
        .store
        .mutate(|state| state.remove_platform(&id))
        .map_err(ApiError::storage)?;
    if !removed {
        return Err(ApiError::invalid_input("平台不存在"));
    }
    emit_state(&app);
    Ok(current_view(&app))
}

#[tauri::command]
pub async fn refresh_platform(app: AppHandle, id: String) -> Result<AppView, ApiError> {
    poll_and_broadcast(&app, &id)
        .await
        .map_err(ApiError::storage)?;
    Ok(current_view(&app))
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<AppView, ApiError> {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    result.map_err(|err| ApiError::new("autostart", format!("设置开机自启失败：{err}")))?;
    let runtime = app.state::<AppRuntime>();
    runtime
        .store
        .mutate(|state| {
            state.settings.autostart = enabled;
        })
        .map_err(ApiError::storage)?;
    emit_state(&app);
    Ok(current_view(&app))
}

#[tauri::command]
pub fn set_theme(app: AppHandle, theme: String) -> Result<AppView, ApiError> {
    if !THEME_MODES.contains(&theme.as_str()) {
        return Err(ApiError::invalid_input("不支持的主题模式"));
    }
    let runtime = app.state::<AppRuntime>();
    runtime
        .store
        .mutate(|state| {
            state.settings.theme = theme;
        })
        .map_err(ApiError::storage)?;
    emit_state(&app);
    Ok(current_view(&app))
}

#[tauri::command]
pub fn open_settings(app: AppHandle) {
    crate::show_main_window(&app);
    windows::hide_panel(&app);
}

#[tauri::command]
pub fn hide_panel(app: AppHandle) {
    windows::hide_panel(&app);
}

#[tauri::command]
pub fn set_panel_height(app: AppHandle, height: f64) {
    windows::set_panel_height(&app, height);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kuma::ParsedStatusPageUrl;

    #[test]
    fn validates_title_and_interval() {
        assert!(validate_title("  ").is_err());
        assert_eq!(validate_title("  示例平台 ").unwrap(), "示例平台");
        for interval in ALLOWED_INTERVAL_SECS {
            assert!(validate_interval(interval).is_ok());
        }
        for interval in [0, 1, 7, 31, 3600] {
            assert!(validate_interval(interval).is_err());
        }
    }

    #[test]
    fn builds_uptime_kuma_platform_with_trimmed_url() {
        let platform = build_platform(
            AddPlatformInput {
                title: "示例".to_string(),
                status_page_url: " https://example.com/uptime/status/foo ".to_string(),
                interval_sec: 30,
            },
            "示例".to_string(),
            ParsedStatusPageUrl {
                base_url: "https://example.com/uptime".to_string(),
                slug: "foo".to_string(),
            },
        );
        assert_eq!(platform.kind, "uptime-kuma");
        assert_eq!(
            platform.status_page_url,
            "https://example.com/uptime/status/foo"
        );
        assert_eq!(platform.base_url, "https://example.com/uptime");
        assert_eq!(platform.slug, "foo");
        assert_eq!(platform.interval_sec, 30);
    }
}
