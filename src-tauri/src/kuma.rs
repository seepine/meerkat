//! Uptime Kuma 公开状态页适配：URL 解析、HTTP 抓取、响应校验与状态归一化。

use crate::model::{ApiError, MonitorHistory, MonitorSnapshot, MonitorStatus};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;
use url::Url;

/// 解析后的状态页地址：`base_url` 保留 `/status/<slug>` 前的路径前缀。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedStatusPageUrl {
    pub base_url: String,
    pub slug: String,
}

/// 可识别的错误类别。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KumaError {
    UrlFormat(String),
    Network(String),
    NotFound,
    NotKuma(String),
}

impl KumaError {
    pub fn kind(&self) -> &'static str {
        match self {
            KumaError::UrlFormat(_) => "urlFormat",
            KumaError::Network(_) => "network",
            KumaError::NotFound => "notFound",
            KumaError::NotKuma(_) => "notKuma",
        }
    }

    pub fn message(&self) -> String {
        match self {
            KumaError::UrlFormat(detail) => format!("状态页地址格式错误：{detail}"),
            KumaError::Network(detail) => format!("网络不可达：{detail}"),
            KumaError::NotFound => "状态页不存在（404）".to_string(),
            KumaError::NotKuma(detail) => format!("非 Uptime Kuma 状态页：{detail}"),
        }
    }
}

impl From<KumaError> for ApiError {
    fn from(err: KumaError) -> Self {
        ApiError::new(err.kind(), err.message())
    }
}

/// 严格解析 `/status/<slug>`，并保留该路由前的路径前缀作为 API 基路径。
pub fn parse_status_page_url(input: &str) -> Result<ParsedStatusPageUrl, KumaError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(KumaError::UrlFormat("地址不能为空".to_string()));
    }
    let url =
        Url::parse(trimmed).map_err(|_| KumaError::UrlFormat("不是有效的 URL".to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(KumaError::UrlFormat("仅支持 http/https 地址".to_string()));
    }
    let Some(host) = url.host_str() else {
        return Err(KumaError::UrlFormat("缺少主机名".to_string()));
    };

    let segments: Vec<&str> = url.path().split('/').filter(|s| !s.is_empty()).collect();
    let Some(status_index) = segments.iter().position(|s| *s == "status") else {
        return Err(KumaError::UrlFormat("必须包含 /status/<slug>".to_string()));
    };
    let Some(slug) = segments.get(status_index + 1).copied() else {
        return Err(KumaError::UrlFormat("缺少状态页标识 slug".to_string()));
    };
    if status_index + 2 < segments.len() {
        return Err(KumaError::UrlFormat(
            "/status/<slug> 之后不应包含多余路径".to_string(),
        ));
    }

    let mut base_url = format!("{}://{}", url.scheme(), host);
    if let Some(port) = url.port() {
        base_url.push_str(&format!(":{port}"));
    }
    if status_index > 0 {
        base_url.push('/');
        base_url.push_str(&segments[..status_index].join("/"));
    }

    Ok(ParsedStatusPageUrl {
        base_url,
        slug: slug.to_string(),
    })
}

/// 抓取 JSON 的抽象接口：生产实现走 reqwest，测试注入 fake 响应。
pub type FetchFuture<'a> = Pin<Box<dyn Future<Output = Result<Value, KumaError>> + Send + 'a>>;

pub trait Fetcher: Send + Sync {
    fn fetch_json<'a>(&'a self, url: &'a str) -> FetchFuture<'a>;
}

/// 基于 reqwest 的生产实现。
pub struct ReqwestFetcher {
    client: reqwest::Client,
}

impl ReqwestFetcher {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { client }
    }
}

/// 解析响应文本为 JSON；非 JSON 视为非 Kuma 响应。
pub fn parse_json_body(body: &str) -> Result<Value, KumaError> {
    serde_json::from_str(body).map_err(|_| KumaError::NotKuma("响应不是合法 JSON".to_string()))
}

impl Fetcher for ReqwestFetcher {
    fn fetch_json<'a>(&'a self, url: &'a str) -> FetchFuture<'a> {
        Box::pin(async move {
            let response = self
                .client
                .get(url)
                .send()
                .await
                .map_err(|e| KumaError::Network(e.to_string()))?;
            let status = response.status();
            if status == reqwest::StatusCode::NOT_FOUND {
                return Err(KumaError::NotFound);
            }
            if !status.is_success() {
                return Err(KumaError::Network(format!("HTTP {}", status.as_u16())));
            }
            let text = response
                .text()
                .await
                .map_err(|e| KumaError::Network(e.to_string()))?;
            parse_json_body(&text)
        })
    }
}

#[derive(Debug, Deserialize)]
struct StatusPageResponse {
    #[serde(rename = "publicGroupList")]
    public_group_list: Option<Vec<GroupEntry>>,
    #[serde(rename = "monitorList")]
    direct_monitor_list: Option<Vec<KumaMonitor>>,
}

/// `publicGroupList` 中的条目：带 `monitorList` 时为分组，否则按直接监控项处理。
#[derive(Debug, Deserialize)]
struct GroupEntry {
    name: Option<String>,
    #[serde(rename = "monitorList")]
    monitor_list: Option<Vec<KumaMonitor>>,
    id: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct KumaMonitor {
    id: Option<Value>,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct HeartbeatResponse {
    #[serde(rename = "heartbeatList")]
    heartbeat_list: Option<HashMap<String, Vec<HeartbeatItem>>>,
}

#[derive(Debug, Deserialize)]
struct HeartbeatItem {
    status: Option<i64>,
    time: Option<String>,
}

/// Kuma heartbeat 状态值映射：1 up、0 down、2 pending、3 maintenance。
pub fn map_heartbeat_status(code: i64) -> MonitorStatus {
    match code {
        1 => MonitorStatus::Up,
        0 => MonitorStatus::Down,
        2 => MonitorStatus::Pending,
        3 => MonitorStatus::Maintenance,
        _ => MonitorStatus::Unknown,
    }
}

fn monitor_id_string(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::Number(number) => Some(number.to_string()),
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_string()),
        _ => None,
    }
}

fn clean_time(time: &Option<String>) -> Option<String> {
    time.as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

/// 校验状态页与 heartbeat 响应，并归一化为监控项快照。
pub fn normalize_monitors(
    status_json: &Value,
    heartbeat_json: &Value,
) -> Result<Vec<MonitorSnapshot>, KumaError> {
    let status: StatusPageResponse = serde_json::from_value(status_json.clone())
        .map_err(|e| KumaError::NotKuma(format!("状态页响应结构不合法（{e}）")))?;
    let heartbeat: HeartbeatResponse = serde_json::from_value(heartbeat_json.clone())
        .map_err(|e| KumaError::NotKuma(format!("heartbeat 响应结构不合法（{e}）")))?;
    let Some(heartbeat_list) = heartbeat.heartbeat_list else {
        return Err(KumaError::NotKuma("缺少 heartbeatList".to_string()));
    };
    if status.public_group_list.is_none() && status.direct_monitor_list.is_none() {
        return Err(KumaError::NotKuma("缺少 publicGroupList".to_string()));
    }

    let mut monitors = Vec::new();
    let mut push_monitor = |group: Option<&str>, monitor: &KumaMonitor| -> Result<(), KumaError> {
        let name = monitor
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| KumaError::NotKuma("监控项缺少名称".to_string()))?
            .to_string();
        let group = group
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let id_string = monitor_id_string(monitor.id.as_ref());
        let key = match (&id_string, &group) {
            (Some(id), _) => id.clone(),
            (None, Some(group)) => format!("{group}/{name}"),
            (None, None) => name.clone(),
        };
        let lookup_key = id_string.unwrap_or_else(|| key.clone());
        let beats = heartbeat_list
            .get(&lookup_key)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let history_statuses: Vec<MonitorStatus> = beats
            .iter()
            .map(|item| {
                item.status
                    .map(map_heartbeat_status)
                    .unwrap_or(MonitorStatus::Unknown)
            })
            .collect();
        let status = history_statuses
            .last()
            .copied()
            .unwrap_or(MonitorStatus::Unknown);
        let started_at = beats.first().and_then(|item| clean_time(&item.time));
        let ended_at = beats.last().and_then(|item| clean_time(&item.time));
        monitors.push(MonitorSnapshot {
            key,
            group,
            name,
            status,
            history: MonitorHistory {
                statuses: history_statuses,
                started_at,
                ended_at,
            },
        });
        Ok(())
    };

    for entry in status.public_group_list.unwrap_or_default() {
        match entry.monitor_list {
            Some(list) => {
                for monitor in &list {
                    push_monitor(entry.name.as_deref(), monitor)?;
                }
            }
            None => {
                let monitor = KumaMonitor {
                    id: entry.id,
                    name: entry.name,
                };
                push_monitor(None, &monitor)?;
            }
        }
    }
    for monitor in status.direct_monitor_list.unwrap_or_default() {
        push_monitor(None, &monitor)?;
    }

    Ok(monitors)
}

/// 请求状态页元数据与 heartbeat，校验并归一化为监控项快照。
pub async fn fetch_snapshot(
    fetcher: &dyn Fetcher,
    parsed: &ParsedStatusPageUrl,
) -> Result<Vec<MonitorSnapshot>, KumaError> {
    let status_url = format!("{}/api/status-page/{}", parsed.base_url, parsed.slug);
    let heartbeat_url = format!(
        "{}/api/status-page/heartbeat/{}",
        parsed.base_url, parsed.slug
    );
    let (status_json, heartbeat_json) = tokio::try_join!(
        fetcher.fetch_json(&status_url),
        fetcher.fetch_json(&heartbeat_url)
    )?;
    normalize_monitors(&status_json, &heartbeat_json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct FakeFetcher {
        responses: HashMap<String, Result<Value, KumaError>>,
        requested: std::sync::Mutex<Vec<String>>,
    }

    impl FakeFetcher {
        fn new(responses: HashMap<String, Result<Value, KumaError>>) -> Self {
            Self {
                responses,
                requested: std::sync::Mutex::new(Vec::new()),
            }
        }
    }

    impl Fetcher for FakeFetcher {
        fn fetch_json<'a>(&'a self, url: &'a str) -> FetchFuture<'a> {
            Box::pin(async move {
                self.requested
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push(url.to_string());
                self.responses
                    .get(url)
                    .cloned()
                    .unwrap_or_else(|| Err(KumaError::Network("未配置的地址".to_string())))
            })
        }
    }

    /// fixture 来源：Uptime Kuma 1.23.X 公开接口
    /// `GET /api/status-page/{slug}` 与 `GET /api/status-page/heartbeat/{slug}` 的响应结构，
    /// 并补充无 ID、直接监控项与混合形态覆盖归一化规则。
    fn sample_status_json() -> Value {
        json!({
            "config": { "slug": "demo", "title": "示例状态页" },
            "incident": null,
            "publicGroupList": [
                {
                    "id": 1,
                    "name": "核心服务",
                    "weight": 1,
                    "monitorList": [
                        { "id": 1, "name": "官网" },
                        { "id": 2, "name": "API" }
                    ]
                },
                {
                    "id": 2,
                    "name": "备用",
                    "weight": 2,
                    "monitorList": [
                        { "name": "无 ID 监控" }
                    ]
                },
                {
                    "id": 3,
                    "name": "直接监控"
                }
            ],
            "monitorList": [
                { "id": 9, "name": "顶层直接监控" }
            ]
        })
    }

    fn sample_heartbeat_json() -> Value {
        json!({
            "heartbeatList": {
                "1": [
                    { "status": 1, "time": "2026-12-15T09:00:00.000Z" },
                    { "status": 0, "time": "2026-12-15T09:01:00.000Z" }
                ],
                "2": [{ "status": 2, "time": "2026-12-15T09:01:00.000Z" }],
                "3": [{ "status": 3 }],
                "9": [{ "status": 1 }],
                "备用/无 ID 监控": [{ "status": 1 }],
                "顶层直接监控": [{ "status": 1 }]
            },
            "uptimeList": {}
        })
    }

    #[test]
    fn parses_status_url_with_prefix() {
        let parsed = parse_status_page_url("https://example.com/uptime/status/foo").unwrap();
        assert_eq!(parsed.base_url, "https://example.com/uptime");
        assert_eq!(parsed.slug, "foo");
    }

    #[test]
    fn parses_status_url_without_prefix_and_trailing_slash() {
        let parsed = parse_status_page_url("https://example.com/status/foo/").unwrap();
        assert_eq!(parsed.base_url, "https://example.com");
        assert_eq!(parsed.slug, "foo");
    }

    #[test]
    fn parses_status_url_with_port_and_query() {
        let parsed =
            parse_status_page_url("http://localhost:3001/kuma/status/demo?theme=light#top")
                .unwrap();
        assert_eq!(parsed.base_url, "http://localhost:3001/kuma");
        assert_eq!(parsed.slug, "demo");
    }

    #[test]
    fn rejects_invalid_status_urls() {
        for input in [
            "",
            "not-a-url",
            "ftp://example.com/status/foo",
            "https://example.com/",
            "https://example.com/status",
            "https://example.com/status/",
            "https://example.com/status/foo/extra",
        ] {
            let err = parse_status_page_url(input).unwrap_err();
            assert_eq!(err.kind(), "urlFormat", "输入：{input}");
        }
    }

    #[test]
    fn normalizes_groups_direct_monitors_and_fallback_keys() {
        let monitors = normalize_monitors(&sample_status_json(), &sample_heartbeat_json()).unwrap();
        assert_eq!(monitors.len(), 5);

        assert_eq!(monitors[0].key, "1");
        assert_eq!(monitors[0].group.as_deref(), Some("核心服务"));
        assert_eq!(monitors[0].status, MonitorStatus::Down);
        assert_eq!(
            monitors[0].history.statuses,
            vec![MonitorStatus::Up, MonitorStatus::Down]
        );
        assert_eq!(
            monitors[0].history.started_at.as_deref(),
            Some("2026-12-15T09:00:00.000Z")
        );
        assert_eq!(
            monitors[0].history.ended_at.as_deref(),
            Some("2026-12-15T09:01:00.000Z")
        );

        assert_eq!(monitors[1].key, "2");
        assert_eq!(monitors[1].status, MonitorStatus::Pending);
        assert_eq!(monitors[1].history.statuses, vec![MonitorStatus::Pending]);

        assert_eq!(monitors[2].key, "备用/无 ID 监控");
        assert_eq!(monitors[2].status, MonitorStatus::Up);

        assert_eq!(monitors[3].key, "3");
        assert_eq!(monitors[3].group, None);
        assert_eq!(monitors[3].status, MonitorStatus::Maintenance);
        assert_eq!(
            monitors[3].history.statuses,
            vec![MonitorStatus::Maintenance]
        );
        assert_eq!(monitors[3].history.started_at, None);

        assert_eq!(monitors[4].key, "9");
        assert_eq!(monitors[4].group, None);
        assert_eq!(monitors[4].status, MonitorStatus::Up);
    }

    #[test]
    fn maps_heartbeat_status_codes() {
        assert_eq!(map_heartbeat_status(1), MonitorStatus::Up);
        assert_eq!(map_heartbeat_status(0), MonitorStatus::Down);
        assert_eq!(map_heartbeat_status(2), MonitorStatus::Pending);
        assert_eq!(map_heartbeat_status(3), MonitorStatus::Maintenance);
        assert_eq!(map_heartbeat_status(99), MonitorStatus::Unknown);
    }

    #[test]
    fn missing_heartbeat_or_empty_list_is_unknown() {
        let status = json!({
            "publicGroupList": [
                { "id": 1, "name": "服务", "monitorList": [{ "id": 1, "name": "A" }, { "id": 2, "name": "B" }] }
            ]
        });
        let heartbeat = json!({ "heartbeatList": { "1": [] } });
        let monitors = normalize_monitors(&status, &heartbeat).unwrap();
        assert_eq!(monitors[0].status, MonitorStatus::Unknown);
        assert_eq!(monitors[1].status, MonitorStatus::Unknown);
        assert!(monitors[0].history.statuses.is_empty());
        assert!(monitors[1].history.statuses.is_empty());
        assert!(monitors[1].history.started_at.is_none());
    }

    #[test]
    fn history_keeps_statuses_even_without_time() {
        let status = json!({
            "publicGroupList": [
                { "name": "G", "monitorList": [{ "id": 1, "name": "A" }] }
            ]
        });
        let heartbeat = json!({
            "heartbeatList": {
                "1": [
                    { "status": 1 },
                    { "status": 2, "time": "2026-12-15T09:02:00Z" }
                ]
            }
        });
        let monitors = normalize_monitors(&status, &heartbeat).unwrap();
        assert_eq!(
            monitors[0].history.statuses,
            vec![MonitorStatus::Up, MonitorStatus::Pending]
        );
        assert_eq!(monitors[0].history.started_at, None);
        assert_eq!(
            monitors[0].history.ended_at.as_deref(),
            Some("2026-12-15T09:02:00Z")
        );
        assert_eq!(monitors[0].status, MonitorStatus::Pending);
    }

    #[test]
    fn rejects_non_kuma_responses() {
        let heartbeat = json!({ "heartbeatList": {} });
        let err = normalize_monitors(&json!({ "config": {} }), &heartbeat).unwrap_err();
        assert_eq!(err.kind(), "notKuma");

        let status = json!({ "publicGroupList": [] });
        let err = normalize_monitors(&status, &json!({ "uptimeList": {} })).unwrap_err();
        assert_eq!(err.kind(), "notKuma");

        let err = normalize_monitors(
            &json!({ "publicGroupList": [{ "name": "G", "monitorList": [{}] }] }),
            &heartbeat,
        )
        .unwrap_err();
        assert_eq!(err.kind(), "notKuma");
    }

    #[test]
    fn rejects_non_json_body() {
        let err = parse_json_body("<html>not kuma</html>").unwrap_err();
        assert_eq!(err.kind(), "notKuma");
    }

    #[tokio::test]
    async fn fetch_snapshot_builds_urls_and_normalizes() {
        let mut responses = HashMap::new();
        responses.insert(
            "https://example.com/uptime/api/status-page/foo".to_string(),
            Ok(sample_status_json()),
        );
        responses.insert(
            "https://example.com/uptime/api/status-page/heartbeat/foo".to_string(),
            Ok(sample_heartbeat_json()),
        );
        let fetcher = FakeFetcher::new(responses);
        let parsed = parse_status_page_url("https://example.com/uptime/status/foo").unwrap();
        let monitors = fetch_snapshot(&fetcher, &parsed).await.unwrap();
        assert_eq!(monitors.len(), 5);
        let requested = fetcher
            .requested
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        assert!(requested.contains(&"https://example.com/uptime/api/status-page/foo".to_string()));
        assert!(requested
            .contains(&"https://example.com/uptime/api/status-page/heartbeat/foo".to_string()));
    }

    #[tokio::test]
    async fn fetch_snapshot_classifies_errors() {
        let parsed = parse_status_page_url("https://example.com/status/foo").unwrap();
        let status_url = "https://example.com/api/status-page/foo".to_string();
        let heartbeat_url = "https://example.com/api/status-page/heartbeat/foo".to_string();

        let mut not_found = HashMap::new();
        not_found.insert(status_url.clone(), Err(KumaError::NotFound));
        not_found.insert(heartbeat_url.clone(), Err(KumaError::NotFound));
        let err = fetch_snapshot(&FakeFetcher::new(not_found), &parsed)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), "notFound");

        let mut network = HashMap::new();
        network.insert(
            status_url.clone(),
            Err(KumaError::Network("连接超时".to_string())),
        );
        network.insert(
            heartbeat_url.clone(),
            Err(KumaError::Network("连接超时".to_string())),
        );
        let err = fetch_snapshot(&FakeFetcher::new(network), &parsed)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), "network");

        let mut not_kuma = HashMap::new();
        not_kuma.insert(status_url, Ok(json!({ "hello": "world" })));
        not_kuma.insert(heartbeat_url, Ok(sample_heartbeat_json()));
        let err = fetch_snapshot(&FakeFetcher::new(not_kuma), &parsed)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), "notKuma");
    }
}
