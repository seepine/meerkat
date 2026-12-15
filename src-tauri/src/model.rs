//! 平台、监控快照、设置与前端视图等共享数据模型。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// v1 仅支持 Uptime Kuma 公开状态页。
pub const PLATFORM_KIND_UPTIME_KUMA: &str = "uptime-kuma";
/// 允许的轮询间隔（秒）。
pub const ALLOWED_INTERVAL_SECS: [u64; 11] = [5, 10, 15, 30, 60, 120, 180, 300, 600, 900, 1800];
/// 允许的主题模式。
pub const THEME_MODES: [&str; 3] = ["light", "dark", "system"];

/// 统一归一化后的监控项状态。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum MonitorStatus {
    Up,
    Pending,
    Maintenance,
    Down,
    #[default]
    Unknown,
}

impl MonitorStatus {
    /// 全局聚合优先级：down > unknown > pending/maintenance > up。
    pub fn severity(self) -> u8 {
        match self {
            MonitorStatus::Down => 4,
            MonitorStatus::Unknown => 3,
            MonitorStatus::Pending | MonitorStatus::Maintenance => 2,
            MonitorStatus::Up => 1,
        }
    }
}

/// 聚合一组状态：取严重程度最高者；空集合视为全部正常。
pub fn aggregate_statuses(statuses: impl IntoIterator<Item = MonitorStatus>) -> MonitorStatus {
    let mut result = MonitorStatus::Up;
    for status in statuses {
        if status.severity() > result.severity() {
            result = status;
        }
    }
    result
}

/// 平台配置。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Platform {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub status_page_url: String,
    /// 状态页 URL 中 `/status/<slug>` 之前的 API 基路径。
    pub base_url: String,
    pub slug: String,
    pub interval_sec: u64,
}

/// 单个监控项最近的心跳历史（旧 → 新），用于状态栏面板的心跳条展示。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MonitorHistory {
    pub statuses: Vec<MonitorStatus>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
}

/// 单个监控项的快照。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MonitorSnapshot {
    /// 优先使用 Kuma monitor ID，缺失时回退 `group/name`（无分组时为 `name`）。
    pub key: String,
    pub group: Option<String>,
    pub name: String,
    pub status: MonitorStatus,
    #[serde(default)]
    pub history: MonitorHistory,
}

/// 平台快照。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PlatformSnapshot {
    pub monitors: Vec<MonitorSnapshot>,
    pub last_checked_at: Option<i64>,
    pub poll_failed: bool,
}

/// 未恢复的宕机记录，以 `{ platformId, monitorKey }` 标识。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UnresolvedDown {
    pub platform_id: String,
    pub monitor_key: String,
}

/// 常规设置。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct GeneralSettings {
    pub autostart: bool,
    pub theme: String,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            autostart: true,
            theme: "system".to_string(),
        }
    }
}

/// 持久化到 `state.json` 的全部状态。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AppState {
    pub platforms: Vec<Platform>,
    pub snapshots: HashMap<String, PlatformSnapshot>,
    pub unresolved: Vec<UnresolvedDown>,
    pub settings: GeneralSettings,
    pub has_launched: bool,
}

impl AppState {
    pub fn platform(&self, id: &str) -> Option<&Platform> {
        self.platforms.iter().find(|p| p.id == id)
    }

    /// 清理指定平台的快照与未恢复事件记录（地址变更时使用）。
    pub fn clear_platform_runtime(&mut self, id: &str) {
        self.snapshots.remove(id);
        self.unresolved.retain(|u| u.platform_id != id);
    }

    /// 删除平台及其快照与未恢复事件记录。
    pub fn remove_platform(&mut self, id: &str) -> bool {
        let before = self.platforms.len();
        self.platforms.retain(|p| p.id != id);
        self.clear_platform_runtime(id);
        self.platforms.len() != before
    }
}

/// 平台级聚合状态。
pub fn platform_status(snapshot: Option<&PlatformSnapshot>) -> MonitorStatus {
    match snapshot {
        None => MonitorStatus::Unknown,
        Some(snapshot) if snapshot.poll_failed => MonitorStatus::Unknown,
        Some(snapshot) => aggregate_statuses(snapshot.monitors.iter().map(|m| m.status)),
    }
}

/// 前端平台视图。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformView {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub status_page_url: String,
    pub interval_sec: u64,
    pub status: MonitorStatus,
    pub monitors: Vec<MonitorSnapshot>,
    pub last_checked_at: Option<i64>,
    pub poll_failed: bool,
}

/// 前端应用状态视图。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppView {
    pub platforms: Vec<PlatformView>,
    pub settings: GeneralSettings,
    pub version: String,
}

/// 添加平台表单输入。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddPlatformInput {
    pub title: String,
    pub status_page_url: String,
    pub interval_sec: u64,
}

/// 编辑平台表单输入。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePlatformInput {
    pub id: String,
    pub title: String,
    pub status_page_url: String,
    pub interval_sec: u64,
}

/// 返回给前端的可识别错误。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub kind: String,
    pub message: String,
}

impl ApiError {
    pub fn new(kind: &str, message: impl Into<String>) -> Self {
        Self {
            kind: kind.to_string(),
            message: message.into(),
        }
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new("invalidInput", message)
    }

    pub fn storage(message: impl Into<String>) -> Self {
        Self::new("storage", message)
    }
}
