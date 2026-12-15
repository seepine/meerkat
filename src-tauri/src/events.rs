//! 状态跃迁、未恢复记录生命周期与通知汇总。

use crate::model::{MonitorSnapshot, MonitorStatus, PlatformSnapshot, UnresolvedDown};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorEventKind {
    Down,
    Recovered,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorEvent {
    pub monitor_key: String,
    pub group: Option<String>,
    pub name: String,
    pub kind: MonitorEventKind,
}

/// 应用一轮成功轮询的结果，返回新快照与需要通知的事件。
///
/// - `baseline=true`（冷启动首轮或首次基线）：不通知；已恢复或消失的监控项静默清理未恢复记录，
///   仍处于异常状态的记录保留。
/// - 新出现的监控项只建立基线，不通知也不写入未恢复记录。
/// - 消失的监控项静默清理未恢复记录。
/// - 仅 `down` 与从未恢复记录回到 `up` 触发事件；`pending` / `maintenance` / `unknown`
///   不触发且保留未恢复记录。
pub fn apply_snapshot(
    platform_id: &str,
    previous: Option<&PlatformSnapshot>,
    current_monitors: Vec<MonitorSnapshot>,
    baseline: bool,
    unresolved: &mut Vec<UnresolvedDown>,
    now_ms: i64,
) -> (PlatformSnapshot, Vec<MonitorEvent>) {
    let mut platform_keys: HashSet<String> = unresolved
        .iter()
        .filter(|u| u.platform_id == platform_id)
        .map(|u| u.monitor_key.clone())
        .collect();
    let current_by_key: HashMap<&str, &MonitorSnapshot> = current_monitors
        .iter()
        .map(|m| (m.key.as_str(), m))
        .collect();
    let mut events = Vec::new();

    if baseline {
        // 冷启动首轮 / 首次基线：不通知；
        // down 项静默记入未恢复记录（后续仍 down 不重复、恢复 up 时通知），up 项清理记录，
        // 其他状态保留已有记录，消失项清理。
        for monitor in &current_monitors {
            match monitor.status {
                MonitorStatus::Down => {
                    platform_keys.insert(monitor.key.clone());
                }
                MonitorStatus::Up => {
                    platform_keys.remove(&monitor.key);
                }
                MonitorStatus::Pending | MonitorStatus::Maintenance | MonitorStatus::Unknown => {}
            }
        }
        platform_keys.retain(|key| current_by_key.contains_key(key.as_str()));
    } else {
        let previous_keys: HashSet<&str> = previous
            .map(|p| p.monitors.iter().map(|m| m.key.as_str()).collect())
            .unwrap_or_default();
        platform_keys.retain(|key| current_by_key.contains_key(key.as_str()));

        for monitor in &current_monitors {
            if !previous_keys.contains(monitor.key.as_str()) {
                // 新监控项首轮只建立基线：不通知；若已 down 则静默记录，避免下一轮重复补发
                if monitor.status == MonitorStatus::Down {
                    platform_keys.insert(monitor.key.clone());
                }
                continue;
            }
            match monitor.status {
                MonitorStatus::Down => {
                    if platform_keys.insert(monitor.key.clone()) {
                        events.push(MonitorEvent {
                            monitor_key: monitor.key.clone(),
                            group: monitor.group.clone(),
                            name: monitor.name.clone(),
                            kind: MonitorEventKind::Down,
                        });
                    }
                }
                MonitorStatus::Up => {
                    if platform_keys.remove(&monitor.key) {
                        events.push(MonitorEvent {
                            monitor_key: monitor.key.clone(),
                            group: monitor.group.clone(),
                            name: monitor.name.clone(),
                            kind: MonitorEventKind::Recovered,
                        });
                    }
                }
                MonitorStatus::Pending | MonitorStatus::Maintenance | MonitorStatus::Unknown => {}
            }
        }
    }

    unresolved.retain(|u| u.platform_id != platform_id);
    let mut remaining: Vec<String> = platform_keys.into_iter().collect();
    remaining.sort();
    for monitor_key in remaining {
        unresolved.push(UnresolvedDown {
            platform_id: platform_id.to_string(),
            monitor_key,
        });
    }
    unresolved.sort_by(|a, b| {
        (a.platform_id.as_str(), a.monitor_key.as_str())
            .cmp(&(b.platform_id.as_str(), b.monitor_key.as_str()))
    });

    let snapshot = PlatformSnapshot {
        monitors: current_monitors,
        last_checked_at: Some(now_ms),
        poll_failed: false,
    };
    (snapshot, events)
}

/// 轮询失败：保留监控项名称与分组，状态统一写为 `unknown`，不触发事件。
pub fn mark_poll_failed(previous: Option<&PlatformSnapshot>, now_ms: i64) -> PlatformSnapshot {
    let monitors = previous
        .map(|snapshot| {
            snapshot
                .monitors
                .iter()
                .map(|monitor| MonitorSnapshot {
                    status: MonitorStatus::Unknown,
                    ..monitor.clone()
                })
                .collect()
        })
        .unwrap_or_default();
    PlatformSnapshot {
        monitors,
        last_checked_at: Some(now_ms),
        poll_failed: true,
    }
}

/// 按平台汇总通知标题与正文。
///
/// - 纯异常：`{平台标题} · N 项异常`
/// - 纯恢复：`{平台标题} · N 项已恢复`
/// - 同轮两类并存：`{平台标题} · N 项异常 / M 项已恢复`
/// - 正文逐项列出分组（如有）与“已宕机”或“已恢复”。
pub fn format_notification(platform_title: &str, events: &[MonitorEvent]) -> (String, String) {
    let down_count = events
        .iter()
        .filter(|e| e.kind == MonitorEventKind::Down)
        .count();
    let recovered_count = events
        .iter()
        .filter(|e| e.kind == MonitorEventKind::Recovered)
        .count();
    let title = match (down_count, recovered_count) {
        (down, 0) if down > 0 => format!("{platform_title} · {down} 项异常"),
        (0, recovered) if recovered > 0 => format!("{platform_title} · {recovered} 项已恢复"),
        (down, recovered) => {
            format!("{platform_title} · {down} 项异常 / {recovered} 项已恢复")
        }
    };
    let body = events
        .iter()
        .map(|event| {
            let label = match event.kind {
                MonitorEventKind::Down => "已宕机",
                MonitorEventKind::Recovered => "已恢复",
            };
            match event.group.as_deref().filter(|group| !group.is_empty()) {
                Some(group) => format!("{group} / {} {label}", event.name),
                None => format!("{} {label}", event.name),
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    (title, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(
        key: &str,
        group: Option<&str>,
        name: &str,
        status: MonitorStatus,
    ) -> MonitorSnapshot {
        MonitorSnapshot {
            key: key.to_string(),
            group: group.map(str::to_string),
            name: name.to_string(),
            status,
            history: Default::default(),
        }
    }

    fn snapshot(monitors: Vec<MonitorSnapshot>) -> PlatformSnapshot {
        PlatformSnapshot {
            monitors,
            last_checked_at: Some(1),
            poll_failed: false,
        }
    }

    fn keys(unresolved: &[UnresolvedDown]) -> Vec<String> {
        unresolved
            .iter()
            .map(|u| format!("{}/{}", u.platform_id, u.monitor_key))
            .collect()
    }

    #[test]
    fn down_notifies_once_and_recovers_after_intermediate_states() {
        let mut unresolved = Vec::new();
        let prev = snapshot(vec![monitor("1", Some("核心"), "官网", MonitorStatus::Up)]);

        // up → down：通知一次并记录
        let (snap, events) = apply_snapshot(
            "p1",
            Some(&prev),
            vec![monitor("1", Some("核心"), "官网", MonitorStatus::Down)],
            false,
            &mut unresolved,
            10,
        );
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, MonitorEventKind::Down);
        assert_eq!(keys(&unresolved), vec!["p1/1"]);

        // down → maintenance：不通知、记录保留
        let (snap_maintenance, events) = apply_snapshot(
            "p1",
            Some(&snap),
            vec![monitor(
                "1",
                Some("核心"),
                "官网",
                MonitorStatus::Maintenance,
            )],
            false,
            &mut unresolved,
            20,
        );
        assert!(events.is_empty());
        assert_eq!(keys(&unresolved), vec!["p1/1"]);

        // maintenance → pending：不通知、记录保留
        let (snap_pending, events) = apply_snapshot(
            "p1",
            Some(&snap_maintenance),
            vec![monitor("1", Some("核心"), "官网", MonitorStatus::Pending)],
            false,
            &mut unresolved,
            30,
        );
        assert!(events.is_empty());
        assert_eq!(keys(&unresolved), vec!["p1/1"]);

        // pending → unknown：不通知、记录保留
        let (snap_unknown, events) = apply_snapshot(
            "p1",
            Some(&snap_pending),
            vec![monitor("1", Some("核心"), "官网", MonitorStatus::Unknown)],
            false,
            &mut unresolved,
            40,
        );
        assert!(events.is_empty());
        assert_eq!(keys(&unresolved), vec!["p1/1"]);

        // unknown → down：仍持续异常，不重复通知
        let (snap_down, events) = apply_snapshot(
            "p1",
            Some(&snap_unknown),
            vec![monitor("1", Some("核心"), "官网", MonitorStatus::Down)],
            false,
            &mut unresolved,
            50,
        );
        assert!(events.is_empty());

        // down → up：通知恢复并清除记录
        let (_snap_up, events) = apply_snapshot(
            "p1",
            Some(&snap_down),
            vec![monitor("1", Some("核心"), "官网", MonitorStatus::Up)],
            false,
            &mut unresolved,
            60,
        );
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, MonitorEventKind::Recovered);
        assert!(unresolved.is_empty());
    }

    #[test]
    fn cold_start_baseline_suppresses_notifications_and_cleans_resolved_records() {
        let mut unresolved = vec![
            UnresolvedDown {
                platform_id: "p1".to_string(),
                monitor_key: "1".to_string(),
            },
            UnresolvedDown {
                platform_id: "p1".to_string(),
                monitor_key: "2".to_string(),
            },
            UnresolvedDown {
                platform_id: "p1".to_string(),
                monitor_key: "gone".to_string(),
            },
            UnresolvedDown {
                platform_id: "p2".to_string(),
                monitor_key: "1".to_string(),
            },
        ];
        let prev = snapshot(vec![
            monitor("1", None, "A", MonitorStatus::Down),
            monitor("2", None, "B", MonitorStatus::Down),
        ]);
        let (_, events) = apply_snapshot(
            "p1",
            Some(&prev),
            vec![
                monitor("1", None, "A", MonitorStatus::Down),
                monitor("2", None, "B", MonitorStatus::Up),
            ],
            true,
            &mut unresolved,
            10,
        );
        assert!(events.is_empty());
        // 仍异常的保留，已恢复与消失的清理，其他平台不受影响
        assert_eq!(keys(&unresolved), vec!["p1/1", "p2/1"]);
    }

    #[test]
    fn new_monitor_baselines_without_notifying_and_disappeared_cleans_silently() {
        let mut unresolved = vec![UnresolvedDown {
            platform_id: "p1".to_string(),
            monitor_key: "old".to_string(),
        }];
        let prev = snapshot(vec![monitor("old", None, "旧监控", MonitorStatus::Down)]);
        let (snap, events) = apply_snapshot(
            "p1",
            Some(&prev),
            vec![
                monitor("new", None, "新监控", MonitorStatus::Down),
                monitor("old", None, "旧监控", MonitorStatus::Down),
            ],
            false,
            &mut unresolved,
            10,
        );
        // 旧监控仍在 down 不重复通知；新监控不通知，down 状态静默记录基线
        assert!(events.is_empty());
        assert_eq!(keys(&unresolved), vec!["p1/new", "p1/old"]);

        let (_, events) = apply_snapshot(
            "p1",
            Some(&snap),
            vec![monitor("new", None, "新监控", MonitorStatus::Down)],
            false,
            &mut unresolved,
            20,
        );
        // 旧监控消失：静默清理记录；新监控仍 down 不补发通知
        assert!(events.is_empty());
        assert_eq!(keys(&unresolved), vec!["p1/new"]);
    }

    #[test]
    fn failed_poll_marks_monitors_unknown_without_events() {
        let mut previous_monitor = monitor("1", Some("G"), "A", MonitorStatus::Down);
        previous_monitor.history = crate::model::MonitorHistory {
            statuses: vec![MonitorStatus::Up, MonitorStatus::Down],
            started_at: Some("2026-12-15T09:00:00Z".to_string()),
            ended_at: Some("2026-12-15T09:01:00Z".to_string()),
        };
        let prev = snapshot(vec![previous_monitor]);
        let failed = mark_poll_failed(Some(&prev), 99);
        assert!(failed.poll_failed);
        assert_eq!(failed.last_checked_at, Some(99));
        assert_eq!(failed.monitors[0].status, MonitorStatus::Unknown);
        assert_eq!(failed.monitors[0].name, "A");
        assert_eq!(failed.monitors[0].group.as_deref(), Some("G"));
        // 轮询失败保留历史心跳，供面板继续展示
        assert_eq!(
            failed.monitors[0].history.statuses,
            vec![MonitorStatus::Up, MonitorStatus::Down]
        );
        assert_eq!(
            failed.monitors[0].history.ended_at.as_deref(),
            Some("2026-12-15T09:01:00Z")
        );

        let empty = mark_poll_failed(None, 99);
        assert!(empty.monitors.is_empty());
        assert!(empty.poll_failed);
    }

    #[test]
    fn formats_notification_titles_and_bodies() {
        let down_a = MonitorEvent {
            monitor_key: "1".to_string(),
            group: Some("核心服务".to_string()),
            name: "官网".to_string(),
            kind: MonitorEventKind::Down,
        };
        let down_b = MonitorEvent {
            monitor_key: "2".to_string(),
            group: None,
            name: "API".to_string(),
            kind: MonitorEventKind::Down,
        };
        let recovered = MonitorEvent {
            monitor_key: "3".to_string(),
            group: Some("备用".to_string()),
            name: "数据库".to_string(),
            kind: MonitorEventKind::Recovered,
        };

        let (title, body) = format_notification("示例平台", &[down_a.clone(), down_b.clone()]);
        assert_eq!(title, "示例平台 · 2 项异常");
        assert_eq!(body, "核心服务 / 官网 已宕机\nAPI 已宕机");

        let (title, body) = format_notification("示例平台", std::slice::from_ref(&recovered));
        assert_eq!(title, "示例平台 · 1 项已恢复");
        assert_eq!(body, "备用 / 数据库 已恢复");

        let (title, body) = format_notification("示例平台", &[down_a, recovered, down_b]);
        assert_eq!(title, "示例平台 · 2 项异常 / 1 项已恢复");
        assert_eq!(
            body,
            "核心服务 / 官网 已宕机\n备用 / 数据库 已恢复\nAPI 已宕机"
        );
    }
}
