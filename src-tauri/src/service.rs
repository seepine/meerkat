//! 应用运行时：轮询调度、状态广播、托盘图标与通知发送。

use crate::events::{format_notification, MonitorEvent};
use crate::kuma::{Fetcher, ParsedStatusPageUrl, ReqwestFetcher};
use crate::model::{
    aggregate_statuses, platform_status, AddPlatformInput, AppState, AppView, MonitorSnapshot,
    MonitorStatus, Platform, PlatformSnapshot, PlatformView,
};
use crate::poller::{poll_platform_core, PollOutcome};
use crate::store::Store;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

/// Tauri 管理的运行时状态。
pub struct AppRuntime {
    pub store: Arc<Store>,
    pub fetcher: Arc<dyn Fetcher>,
    pub tasks: Mutex<HashMap<String, tauri::async_runtime::JoinHandle<()>>>,
    /// 冷启动后尚未成功建立基线的平台集合。
    pub baseline_pending: Mutex<HashSet<String>>,
    /// 正在轮询中的平台集合，避免定时与手动刷新并发。
    pub polling: Mutex<HashSet<String>>,
}

impl AppRuntime {
    pub fn new(store: Arc<Store>) -> Self {
        Self {
            store,
            fetcher: Arc::new(ReqwestFetcher::new()),
            tasks: Mutex::new(HashMap::new()),
            baseline_pending: Mutex::new(HashSet::new()),
            polling: Mutex::new(HashSet::new()),
        }
    }
}

static PLATFORM_ID_COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// 生成平台 ID：毫秒时间戳 + 进程内自增序号。
pub fn new_platform_id() -> String {
    let counter = PLATFORM_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("p{}-{}", now_ms(), counter)
}

/// 由持久化状态构建前端视图。
pub fn build_view(state: &AppState, version: String) -> AppView {
    let platforms = state
        .platforms
        .iter()
        .map(|platform| {
            let snapshot = state.snapshots.get(&platform.id);
            PlatformView {
                id: platform.id.clone(),
                kind: platform.kind.clone(),
                title: platform.title.clone(),
                status_page_url: platform.status_page_url.clone(),
                interval_sec: platform.interval_sec,
                status: platform_status(snapshot),
                monitors: snapshot
                    .map(|snapshot| snapshot.monitors.clone())
                    .unwrap_or_default(),
                last_checked_at: snapshot.and_then(|snapshot| snapshot.last_checked_at),
                poll_failed: snapshot.is_some_and(|snapshot| snapshot.poll_failed),
            }
        })
        .collect();
    AppView {
        platforms,
        settings: state.settings.clone(),
        version,
    }
}

/// 全局状态聚合：down > unknown > pending/maintenance > 全部正常。
pub fn global_status(view: &AppView) -> MonitorStatus {
    aggregate_statuses(view.platforms.iter().map(|platform| platform.status))
}

pub fn current_view(app: &AppHandle) -> AppView {
    let runtime = app.state::<AppRuntime>();
    let state = runtime.store.read(|state| state.clone());
    build_view(&state, app.package_info().version.to_string())
}

pub(crate) fn tray_icon_bytes(status: MonitorStatus) -> &'static [u8] {
    match status {
        MonitorStatus::Down => include_bytes!("../icons/tray-red.png"),
        MonitorStatus::Unknown => include_bytes!("../icons/tray-gray.png"),
        MonitorStatus::Pending | MonitorStatus::Maintenance => {
            include_bytes!("../icons/tray-yellow.png")
        }
        MonitorStatus::Up => include_bytes!("../icons/tray-green.png"),
    }
}

pub fn update_tray_icon(app: &AppHandle, status: MonitorStatus) {
    let Some(tray) = app.tray_by_id("main") else {
        return;
    };
    match tauri::image::Image::from_bytes(tray_icon_bytes(status)) {
        Ok(image) => {
            if let Err(err) = tray.set_icon(Some(image)) {
                log::warn!("设置托盘图标失败：{err}");
            }
        }
        Err(err) => log::warn!("解析托盘图标失败：{err}"),
    }
}

/// 更新托盘图标并向所有窗口广播最新状态。
pub fn emit_state(app: &AppHandle) {
    let view = current_view(app);
    update_tray_icon(app, global_status(&view));
    if let Err(err) = app.emit("state-updated", &view) {
        log::warn!("广播状态失败：{err}");
    }
}

fn send_notification(app: &AppHandle, platform_title: &str, events: &[MonitorEvent]) {
    let (title, body) = format_notification(platform_title, events);
    if let Err(err) = app.notification().builder().title(title).body(body).show() {
        log::warn!("发送通知失败：{err}");
    }
}

/// 轮询指定平台并广播结果；有状态事件时发送系统通知。
pub async fn poll_and_broadcast(app: &AppHandle, platform_id: &str) -> Result<(), String> {
    let runtime = app.state::<AppRuntime>();
    let outcome = poll_platform_core(
        &runtime.store,
        runtime.fetcher.as_ref(),
        platform_id,
        &runtime.baseline_pending,
        &runtime.polling,
        now_ms(),
    )
    .await?;
    if let Some(PollOutcome {
        platform_title,
        events,
    }) = outcome
    {
        emit_state(app);
        if !events.is_empty() {
            send_notification(app, &platform_title, &events);
        }
    }
    Ok(())
}

/// 为平台启动（或重启）独立轮询任务。
pub fn restart_platform_task(
    app: &AppHandle,
    platform_id: &str,
    interval_sec: u64,
    poll_immediately: bool,
) {
    let runtime = app.state::<AppRuntime>();
    if let Some(handle) = runtime
        .tasks
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(platform_id)
    {
        handle.abort();
    }

    let app_handle = app.clone();
    let id = platform_id.to_string();
    let handle = tauri::async_runtime::spawn(async move {
        if poll_immediately {
            if let Err(err) = poll_and_broadcast(&app_handle, &id).await {
                log::warn!("启动轮询失败：{err}");
            }
        }
        loop {
            tokio::time::sleep(Duration::from_secs(interval_sec)).await;
            let exists = {
                let runtime = app_handle.state::<AppRuntime>();
                runtime.store.read(|state| state.platform(&id).is_some())
            };
            if !exists {
                break;
            }
            if let Err(err) = poll_and_broadcast(&app_handle, &id).await {
                log::warn!("定时轮询失败：{err}");
            }
        }
    });

    runtime
        .tasks
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(platform_id.to_string(), handle);
}

pub fn stop_platform_task(app: &AppHandle, platform_id: &str) {
    let runtime = app.state::<AppRuntime>();
    let handle = runtime
        .tasks
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(platform_id);
    if let Some(handle) = handle {
        handle.abort();
    }
}

/// 让操作系统开机自启状态与持久化设置保持一致。
pub fn sync_autostart(app: &AppHandle, desired: bool) {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    match (manager.is_enabled(), desired) {
        (Ok(enabled), true) if !enabled => {
            if let Err(err) = manager.enable() {
                log::warn!("开启开机自启失败：{err}");
            }
        }
        (Ok(enabled), false) if enabled => {
            if let Err(err) = manager.disable() {
                log::warn!("关闭开机自启失败：{err}");
            }
        }
        (Err(err), _) => log::warn!("读取开机自启状态失败：{err}"),
        _ => {}
    }
}

/// 添加平台并写入首轮基线快照（不通知）。
pub fn add_platform_to_state(
    state: &mut AppState,
    platform: Platform,
    monitors: Vec<MonitorSnapshot>,
    now_ms: i64,
) {
    let id = platform.id.clone();
    state.platforms.push(platform);
    state.clear_platform_runtime(&id);
    state.snapshots.insert(
        id,
        PlatformSnapshot {
            monitors,
            last_checked_at: Some(now_ms),
            poll_failed: false,
        },
    );
}

/// 平台编辑参数；`baseline_monitors` 仅在地址变更时提供。
pub struct PlatformEdit {
    pub title: String,
    pub interval_sec: u64,
    pub status_page_url: String,
    pub parsed: ParsedStatusPageUrl,
    pub address_changed: bool,
    pub baseline_monitors: Option<Vec<MonitorSnapshot>>,
}

/// 应用平台编辑：标题/间隔保留快照；地址变更清空快照与事件记录并写入新基线。
pub fn apply_platform_edit(
    state: &mut AppState,
    id: &str,
    edit: PlatformEdit,
    now_ms: i64,
) -> Result<(), String> {
    let Some(platform) = state
        .platforms
        .iter_mut()
        .find(|platform| platform.id == id)
    else {
        return Err("平台不存在".to_string());
    };
    platform.title = edit.title;
    platform.interval_sec = edit.interval_sec;
    platform.status_page_url = edit.status_page_url;
    if edit.address_changed {
        platform.base_url = edit.parsed.base_url;
        platform.slug = edit.parsed.slug;
        state.clear_platform_runtime(id);
        state.snapshots.insert(
            id.to_string(),
            PlatformSnapshot {
                monitors: edit.baseline_monitors.unwrap_or_default(),
                last_checked_at: Some(now_ms),
                poll_failed: false,
            },
        );
    }
    Ok(())
}

/// 由表单输入构建平台配置（校验与抓取由调用方完成）。
pub fn build_platform(
    input: AddPlatformInput,
    title: String,
    parsed: ParsedStatusPageUrl,
) -> Platform {
    Platform {
        id: new_platform_id(),
        kind: crate::model::PLATFORM_KIND_UPTIME_KUMA.to_string(),
        title,
        status_page_url: input.status_page_url.trim().to_string(),
        base_url: parsed.base_url,
        slug: parsed.slug,
        interval_sec: input.interval_sec,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GeneralSettings, UnresolvedDown};
    use crate::store::Store;
    use std::fs;

    fn platform(id: &str, title: &str) -> Platform {
        Platform {
            id: id.to_string(),
            kind: "uptime-kuma".to_string(),
            title: title.to_string(),
            status_page_url: "https://example.com/status/demo".to_string(),
            base_url: "https://example.com".to_string(),
            slug: "demo".to_string(),
            interval_sec: 30,
        }
    }

    fn monitor(key: &str, status: MonitorStatus) -> MonitorSnapshot {
        MonitorSnapshot {
            key: key.to_string(),
            group: None,
            name: key.to_string(),
            status,
            history: Default::default(),
        }
    }

    fn parsed() -> ParsedStatusPageUrl {
        ParsedStatusPageUrl {
            base_url: "https://example.com".to_string(),
            slug: "demo".to_string(),
        }
    }

    fn state_with_two_platforms() -> AppState {
        let mut state = AppState {
            settings: GeneralSettings::default(),
            ..AppState::default()
        };
        state.platforms.push(platform("p1", "平台一"));
        state.platforms.push(platform("p2", "平台二"));
        state.snapshots.insert(
            "p1".to_string(),
            PlatformSnapshot {
                monitors: vec![monitor("1", MonitorStatus::Down)],
                last_checked_at: Some(1),
                poll_failed: false,
            },
        );
        state.snapshots.insert(
            "p2".to_string(),
            PlatformSnapshot {
                monitors: vec![monitor("2", MonitorStatus::Up)],
                last_checked_at: Some(2),
                poll_failed: false,
            },
        );
        state.unresolved.push(UnresolvedDown {
            platform_id: "p1".to_string(),
            monitor_key: "1".to_string(),
        });
        state.unresolved.push(UnresolvedDown {
            platform_id: "p2".to_string(),
            monitor_key: "9".to_string(),
        });
        state
    }

    #[test]
    fn edit_title_and_interval_keeps_snapshot_and_unresolved() {
        let mut state = state_with_two_platforms();
        apply_platform_edit(
            &mut state,
            "p1",
            PlatformEdit {
                title: "新标题".to_string(),
                interval_sec: 60,
                status_page_url: "https://example.com/status/demo".to_string(),
                parsed: parsed(),
                address_changed: false,
                baseline_monitors: None,
            },
            100,
        )
        .unwrap();
        assert_eq!(state.platform("p1").unwrap().title, "新标题");
        assert_eq!(state.platform("p1").unwrap().interval_sec, 60);
        assert_eq!(
            state.snapshots["p1"].monitors[0].status,
            MonitorStatus::Down
        );
        assert_eq!(state.snapshots["p1"].last_checked_at, Some(1));
        assert_eq!(state.unresolved.len(), 2);
        assert_eq!(state.snapshots["p2"].last_checked_at, Some(2));
    }

    #[test]
    fn address_change_clears_platform_snapshot_and_unresolved_and_rebuilds_baseline() {
        let mut state = state_with_two_platforms();
        let new_parsed = ParsedStatusPageUrl {
            base_url: "https://new.example.com".to_string(),
            slug: "new".to_string(),
        };
        apply_platform_edit(
            &mut state,
            "p1",
            PlatformEdit {
                title: "平台一".to_string(),
                interval_sec: 30,
                status_page_url: "https://new.example.com/status/new".to_string(),
                parsed: new_parsed,
                address_changed: true,
                baseline_monitors: Some(vec![monitor("new-1", MonitorStatus::Up)]),
            },
            200,
        )
        .unwrap();

        assert_eq!(
            state.platform("p1").unwrap().base_url,
            "https://new.example.com"
        );
        assert_eq!(state.platform("p1").unwrap().slug, "new");
        let snapshot = &state.snapshots["p1"];
        assert_eq!(snapshot.monitors.len(), 1);
        assert_eq!(snapshot.monitors[0].key, "new-1");
        assert_eq!(snapshot.last_checked_at, Some(200));
        // 仅清理 p1 的未恢复记录，p2 保留
        assert_eq!(state.unresolved.len(), 1);
        assert_eq!(state.unresolved[0].platform_id, "p2");
        // p2 数据不受影响
        assert_eq!(state.snapshots["p2"].monitors[0].key, "2");
        assert_eq!(state.snapshots["p2"].last_checked_at, Some(2));
    }

    #[test]
    fn delete_platform_removes_only_its_data() {
        let mut state = state_with_two_platforms();
        assert!(state.remove_platform("p1"));
        assert!(!state.remove_platform("p1"));
        assert_eq!(state.platforms.len(), 1);
        assert!(!state.snapshots.contains_key("p1"));
        assert!(state.snapshots.contains_key("p2"));
        assert_eq!(state.unresolved.len(), 1);
        assert_eq!(state.unresolved[0].platform_id, "p2");
    }

    #[test]
    fn add_platform_creates_baseline_snapshot() {
        let mut state = AppState::default();
        add_platform_to_state(
            &mut state,
            platform("p1", "平台一"),
            vec![monitor("1", MonitorStatus::Down)],
            300,
        );
        assert_eq!(state.platforms.len(), 1);
        let snapshot = &state.snapshots["p1"];
        assert_eq!(snapshot.monitors.len(), 1);
        assert_eq!(snapshot.last_checked_at, Some(300));
        assert!(!snapshot.poll_failed);
        assert!(state.unresolved.is_empty());
    }

    #[test]
    fn builds_view_and_aggregates_global_status() {
        let mut state = AppState::default();
        state.platforms.push(platform("p1", "平台一"));
        state.platforms.push(platform("p2", "平台二"));
        state.snapshots.insert(
            "p1".to_string(),
            PlatformSnapshot {
                monitors: vec![
                    monitor("1", MonitorStatus::Up),
                    monitor("2", MonitorStatus::Pending),
                ],
                last_checked_at: Some(10),
                poll_failed: false,
            },
        );
        state.snapshots.insert(
            "p2".to_string(),
            PlatformSnapshot {
                monitors: vec![monitor("3", MonitorStatus::Maintenance)],
                last_checked_at: Some(20),
                poll_failed: false,
            },
        );

        let view = build_view(&state, "0.1.0".to_string());
        assert_eq!(view.version, "0.1.0");
        assert_eq!(view.platforms[0].status, MonitorStatus::Pending);
        assert_eq!(view.platforms[1].status, MonitorStatus::Maintenance);
        assert_eq!(global_status(&view), MonitorStatus::Pending);

        state.snapshots.insert(
            "p2".to_string(),
            PlatformSnapshot {
                monitors: vec![monitor("3", MonitorStatus::Unknown)],
                last_checked_at: Some(20),
                poll_failed: false,
            },
        );
        let view = build_view(&state, "0.1.0".to_string());
        assert_eq!(global_status(&view), MonitorStatus::Unknown);

        state.snapshots.insert(
            "p2".to_string(),
            PlatformSnapshot {
                monitors: vec![monitor("3", MonitorStatus::Down)],
                last_checked_at: Some(20),
                poll_failed: false,
            },
        );
        let view = build_view(&state, "0.1.0".to_string());
        assert_eq!(global_status(&view), MonitorStatus::Down);

        // 全部正常 / 空平台列表均为 Up
        let empty = build_view(&AppState::default(), "0.1.0".to_string());
        assert_eq!(global_status(&empty), MonitorStatus::Up);
    }

    #[test]
    fn poll_failed_platform_shows_unknown() {
        let mut state = AppState::default();
        state.platforms.push(platform("p1", "平台一"));
        state.snapshots.insert(
            "p1".to_string(),
            PlatformSnapshot {
                monitors: vec![monitor("1", MonitorStatus::Unknown)],
                last_checked_at: Some(1),
                poll_failed: true,
            },
        );
        let view = build_view(&state, "0.1.0".to_string());
        assert_eq!(view.platforms[0].status, MonitorStatus::Unknown);
        assert!(view.platforms[0].poll_failed);
    }

    #[test]
    fn new_platform_ids_are_unique() {
        let a = new_platform_id();
        let b = new_platform_id();
        assert_ne!(a, b);
    }

    #[test]
    fn store_cleanup_after_edit_roundtrip() {
        let dir =
            std::env::temp_dir().join(format!("meerkat-service-test-{}-edit", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = Store::load(dir.join("state.json"));
        store
            .mutate(|state| {
                *state = state_with_two_platforms();
            })
            .unwrap();
        store
            .mutate(|state| {
                state.remove_platform("p1");
            })
            .unwrap();
        let reloaded = Store::load(dir.join("state.json"));
        reloaded.read(|state| {
            assert_eq!(state.platforms.len(), 1);
            assert_eq!(state.platforms[0].id, "p2");
            assert_eq!(state.unresolved.len(), 1);
        });
        let _ = fs::remove_dir_all(&dir);
    }
}
