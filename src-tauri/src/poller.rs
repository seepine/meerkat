//! 单平台轮询核心：抓取、状态跃迁、持久化；不依赖 Tauri 运行时，便于单元测试。

use crate::events::{apply_snapshot, mark_poll_failed, MonitorEvent};
use crate::kuma::{fetch_snapshot, Fetcher, ParsedStatusPageUrl};
use crate::model::Platform;
use crate::store::Store;
use std::collections::HashSet;
use std::sync::Mutex;

/// 一轮轮询的结果；`events` 为空表示无状态变化或轮询失败。
#[derive(Debug, Clone)]
pub struct PollOutcome {
    pub platform_title: String,
    pub events: Vec<MonitorEvent>,
}

/// 轮询指定平台一次。
///
/// - 平台不存在或同一平台已有轮询在途时返回 `Ok(None)`。
/// - 抓取失败时把快照写为 `unknown`、更新检查时间、不产生事件、不清除未恢复记录。
/// - 抓取成功时按基线/正常状态跃迁规则更新快照与未恢复记录并保存。
pub async fn poll_platform_core(
    store: &Store,
    fetcher: &dyn Fetcher,
    platform_id: &str,
    baseline_pending: &Mutex<HashSet<String>>,
    polling: &Mutex<HashSet<String>>,
    now_ms: i64,
) -> Result<Option<PollOutcome>, String> {
    let Some(platform) = store.read(|state| state.platform(platform_id).cloned()) else {
        return Ok(None);
    };
    {
        let mut in_flight = polling
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !in_flight.insert(platform_id.to_string()) {
            return Ok(None);
        }
    }

    let result = poll_inner(store, fetcher, platform, baseline_pending, now_ms).await;

    {
        let mut in_flight = polling
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        in_flight.remove(platform_id);
    }
    result
}

async fn poll_inner(
    store: &Store,
    fetcher: &dyn Fetcher,
    platform: Platform,
    baseline_pending: &Mutex<HashSet<String>>,
    now_ms: i64,
) -> Result<Option<PollOutcome>, String> {
    let parsed = ParsedStatusPageUrl {
        base_url: platform.base_url.clone(),
        slug: platform.slug.clone(),
    };

    match fetch_snapshot(fetcher, &parsed).await {
        Ok(monitors) => {
            let baseline_flag = baseline_pending
                .lock()
                .map(|set| set.contains(&platform.id))
                .unwrap_or(false);
            let outcome = store.mutate(|state| {
                let current_platform = state.platform(&platform.id).cloned()?;
                // 抓取期间平台地址被修改或删除时丢弃本次结果
                if current_platform.base_url != platform.base_url
                    || current_platform.slug != platform.slug
                {
                    return None;
                }
                let baseline = baseline_flag || !state.snapshots.contains_key(&platform.id);
                if baseline {
                    if let Ok(mut set) = baseline_pending.lock() {
                        set.remove(&platform.id);
                    }
                }
                let previous = state.snapshots.get(&platform.id).cloned();
                let (snapshot, events) = apply_snapshot(
                    &platform.id,
                    previous.as_ref(),
                    monitors,
                    baseline,
                    &mut state.unresolved,
                    now_ms,
                );
                state.snapshots.insert(platform.id.clone(), snapshot);
                Some(PollOutcome {
                    platform_title: current_platform.title,
                    events,
                })
            })?;
            Ok(outcome)
        }
        Err(err) => {
            log::warn!("平台 {} 轮询失败：{}", platform.title, err.message());
            let applied = store.mutate(|state| {
                if state.platform(&platform.id).is_none() {
                    return false;
                }
                let previous = state.snapshots.get(&platform.id).cloned();
                let snapshot = mark_poll_failed(previous.as_ref(), now_ms);
                state.snapshots.insert(platform.id.clone(), snapshot);
                true
            })?;
            if applied {
                Ok(Some(PollOutcome {
                    platform_title: platform.title,
                    events: Vec::new(),
                }))
            } else {
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kuma::{FetchFuture, KumaError};
    use crate::model::{
        MonitorSnapshot, MonitorStatus, Platform, PlatformSnapshot, UnresolvedDown,
    };
    use serde_json::{json, Value};
    use std::fs;
    use std::path::PathBuf;

    struct StubFetcher {
        response: Mutex<Result<(Value, Value), KumaError>>,
    }

    impl StubFetcher {
        fn with_monitors(monitors: &[(&str, Option<&str>, MonitorStatus)]) -> Self {
            Self {
                response: Mutex::new(Ok(build_payload(monitors))),
            }
        }

        fn set_monitors(&self, monitors: &[(&str, Option<&str>, MonitorStatus)]) {
            *self.response.lock().unwrap_or_else(|p| p.into_inner()) = Ok(build_payload(monitors));
        }

        fn set_error(&self, err: KumaError) {
            *self.response.lock().unwrap_or_else(|p| p.into_inner()) = Err(err);
        }
    }

    impl Fetcher for StubFetcher {
        fn fetch_json<'a>(&'a self, url: &'a str) -> FetchFuture<'a> {
            let response = self
                .response
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            Box::pin(async move {
                match response {
                    Ok((status, heartbeat)) => {
                        if url.contains("/heartbeat/") {
                            Ok(heartbeat)
                        } else {
                            Ok(status)
                        }
                    }
                    Err(err) => Err(err),
                }
            })
        }
    }

    fn status_code(status: MonitorStatus) -> i64 {
        match status {
            MonitorStatus::Up => 1,
            MonitorStatus::Down => 0,
            MonitorStatus::Pending => 2,
            MonitorStatus::Maintenance => 3,
            MonitorStatus::Unknown => 99,
        }
    }

    fn build_payload(monitors: &[(&str, Option<&str>, MonitorStatus)]) -> (Value, Value) {
        let mut group_entries: Vec<Value> = Vec::new();
        let mut heartbeat_list = serde_json::Map::new();
        for (name, group, status) in monitors {
            let monitor_json = json!({ "name": name });
            match group {
                Some(group_name) => {
                    let existing = group_entries.iter_mut().find(|entry| {
                        entry.get("name").and_then(|v| v.as_str()) == Some(group_name)
                            && entry.get("monitorList").is_some()
                    });
                    if let Some(entry) = existing {
                        if let Some(list) =
                            entry.get_mut("monitorList").and_then(|v| v.as_array_mut())
                        {
                            list.push(monitor_json);
                        }
                    } else {
                        group_entries.push(json!({
                            "name": group_name,
                            "monitorList": [monitor_json]
                        }));
                    }
                    let key = format!("{group_name}/{name}");
                    heartbeat_list.insert(
                        key,
                        json!([{ "status": status_code(*status), "time": "2026-12-15T09:00:00Z" }]),
                    );
                }
                None => {
                    group_entries.push(monitor_json);
                    heartbeat_list.insert(
                        (*name).to_string(),
                        json!([{ "status": status_code(*status), "time": "2026-12-15T09:00:00Z" }]),
                    );
                }
            }
        }
        let status = json!({ "publicGroupList": group_entries });
        let heartbeat = json!({ "heartbeatList": heartbeat_list });
        (status, heartbeat)
    }

    fn temp_store(name: &str) -> Store {
        let dir =
            std::env::temp_dir().join(format!("meerkat-poller-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Store::load(dir.join("state.json"))
    }

    fn add_platform(store: &Store, id: &str) {
        store
            .mutate(|state| {
                state.platforms.push(Platform {
                    id: id.to_string(),
                    kind: "uptime-kuma".to_string(),
                    title: "示例平台".to_string(),
                    status_page_url: "https://example.com/status/demo".to_string(),
                    base_url: "https://example.com".to_string(),
                    slug: "demo".to_string(),
                    interval_sec: 30,
                });
            })
            .unwrap();
    }

    fn cleanup(store: &Store) {
        let path: PathBuf = store.path().to_path_buf();
        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }

    fn baseline_set(id: &str) -> Mutex<HashSet<String>> {
        let mut set = HashSet::new();
        set.insert(id.to_string());
        Mutex::new(set)
    }

    #[tokio::test]
    async fn cold_start_first_poll_establishes_baseline_without_notifications() {
        let store = temp_store("baseline");
        add_platform(&store, "p1");
        // 模拟持久化过的旧快照与未恢复记录
        store
            .mutate(|state| {
                state.snapshots.insert(
                    "p1".to_string(),
                    PlatformSnapshot {
                        monitors: vec![MonitorSnapshot {
                            key: "官网".to_string(),
                            group: None,
                            name: "官网".to_string(),
                            status: MonitorStatus::Down,
                            history: Default::default(),
                        }],
                        last_checked_at: Some(1),
                        poll_failed: false,
                    },
                );
                state.unresolved.push(UnresolvedDown {
                    platform_id: "p1".to_string(),
                    monitor_key: "官网".to_string(),
                });
            })
            .unwrap();
        let fetcher = StubFetcher::with_monitors(&[("官网", None, MonitorStatus::Down)]);
        let baseline = baseline_set("p1");
        let polling = Mutex::new(HashSet::new());

        let outcome = poll_platform_core(&store, &fetcher, "p1", &baseline, &polling, 100)
            .await
            .unwrap()
            .unwrap();
        assert!(outcome.events.is_empty());
        store.read(|state| {
            assert_eq!(
                state.snapshots["p1"].monitors[0].status,
                MonitorStatus::Down
            );
            assert_eq!(state.snapshots["p1"].last_checked_at, Some(100));
            // 仍异常的记录保留，后续恢复时可通知
            assert_eq!(state.unresolved.len(), 1);
        });
        assert!(!baseline
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains("p1"));
        cleanup(&store);
    }

    #[tokio::test]
    async fn normal_poll_detects_down_failure_and_recovery() {
        let store = temp_store("transition");
        add_platform(&store, "p1");
        let fetcher = StubFetcher::with_monitors(&[("官网", Some("核心"), MonitorStatus::Up)]);
        let baseline = Mutex::new(HashSet::new());
        let polling = Mutex::new(HashSet::new());

        // 首次无快照：建立基线，不通知
        let first = poll_platform_core(&store, &fetcher, "p1", &baseline, &polling, 100)
            .await
            .unwrap()
            .unwrap();
        assert!(first.events.is_empty());
        store.read(|state| {
            assert_eq!(state.snapshots["p1"].monitors.len(), 1);
            assert_eq!(state.snapshots["p1"].monitors[0].status, MonitorStatus::Up);
            assert_eq!(
                state.snapshots["p1"].monitors[0].history.statuses,
                vec![MonitorStatus::Up]
            );
            assert_eq!(
                state.snapshots["p1"].monitors[0]
                    .history
                    .started_at
                    .as_deref(),
                Some("2026-12-15T09:00:00Z")
            );
        });

        // up → down：通知一次
        fetcher.set_monitors(&[("官网", Some("核心"), MonitorStatus::Down)]);
        let second = poll_platform_core(&store, &fetcher, "p1", &baseline, &polling, 200)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(second.events.len(), 1);
        assert_eq!(second.events[0].kind, crate::events::MonitorEventKind::Down);

        // 持续 down：不重复通知
        let third = poll_platform_core(&store, &fetcher, "p1", &baseline, &polling, 300)
            .await
            .unwrap()
            .unwrap();
        assert!(third.events.is_empty());

        // 轮询失败：unknown、无通知、更新检查时间、保留未恢复记录
        fetcher.set_error(KumaError::Network("断网".to_string()));
        let failed = poll_platform_core(&store, &fetcher, "p1", &baseline, &polling, 400)
            .await
            .unwrap()
            .unwrap();
        assert!(failed.events.is_empty());
        store.read(|state| {
            let snapshot = &state.snapshots["p1"];
            assert!(snapshot.poll_failed);
            assert_eq!(snapshot.last_checked_at, Some(400));
            assert_eq!(snapshot.monitors[0].status, MonitorStatus::Unknown);
            assert_eq!(snapshot.monitors[0].name, "官网");
            assert_eq!(state.unresolved.len(), 1);
        });

        // 恢复连接且监控项恢复 up：通知恢复并清除记录
        fetcher.set_monitors(&[("官网", Some("核心"), MonitorStatus::Up)]);
        let recovered = poll_platform_core(&store, &fetcher, "p1", &baseline, &polling, 500)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recovered.events.len(), 1);
        assert_eq!(
            recovered.events[0].kind,
            crate::events::MonitorEventKind::Recovered
        );
        store.read(|state| {
            assert!(state.unresolved.is_empty());
            assert!(!state.snapshots["p1"].poll_failed);
            assert_eq!(state.snapshots["p1"].last_checked_at, Some(500));
        });
        cleanup(&store);
    }

    #[tokio::test]
    async fn failure_before_baseline_keeps_baseline_pending() {
        let store = temp_store("failure-baseline");
        add_platform(&store, "p1");
        let fetcher = StubFetcher::with_monitors(&[]);
        fetcher.set_error(KumaError::Network("断网".to_string()));
        let baseline = baseline_set("p1");
        let polling = Mutex::new(HashSet::new());

        poll_platform_core(&store, &fetcher, "p1", &baseline, &polling, 100)
            .await
            .unwrap()
            .unwrap();
        assert!(baseline
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .contains("p1"));

        // 首次成功轮询仍按基线处理：即使监控项为 down 也不通知，但静默记入未恢复记录
        fetcher.set_monitors(&[("官网", None, MonitorStatus::Down)]);
        let outcome = poll_platform_core(&store, &fetcher, "p1", &baseline, &polling, 200)
            .await
            .unwrap()
            .unwrap();
        assert!(outcome.events.is_empty());
        store.read(|state| {
            assert_eq!(
                state.snapshots["p1"].monitors[0].status,
                MonitorStatus::Down
            );
            assert_eq!(state.unresolved.len(), 1);
        });
        cleanup(&store);
    }

    #[tokio::test]
    async fn missing_platform_and_concurrent_poll_return_none() {
        let store = temp_store("missing");
        let fetcher = StubFetcher::with_monitors(&[]);
        let baseline = Mutex::new(HashSet::new());
        let polling = Mutex::new(HashSet::new());
        assert!(
            poll_platform_core(&store, &fetcher, "missing", &baseline, &polling, 1)
                .await
                .unwrap()
                .is_none()
        );

        add_platform(&store, "p1");
        polling
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert("p1".to_string());
        assert!(
            poll_platform_core(&store, &fetcher, "p1", &baseline, &polling, 1)
                .await
                .unwrap()
                .is_none()
        );
        cleanup(&store);
    }
}
