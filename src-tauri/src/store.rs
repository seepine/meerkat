//! 本地 JSON 状态存储：单文件保存、临时文件 + 原子 rename。

use crate::model::AppState;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// `appDataDir/meerkat/state.json` 的读写封装。
pub struct Store {
    path: PathBuf,
    state: Mutex<AppState>,
}

impl Store {
    pub fn load(path: PathBuf) -> Self {
        let state = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<AppState>(&bytes) {
                Ok(state) => state,
                Err(err) => {
                    log::warn!("state.json 解析失败（{err}），按默认状态处理");
                    AppState::default()
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => AppState::default(),
            Err(err) => {
                log::warn!("读取 state.json 失败（{err}），按默认状态处理");
                AppState::default()
            }
        };
        Self {
            path,
            state: Mutex::new(state),
        }
    }

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn read<R>(&self, f: impl FnOnce(&AppState) -> R) -> R {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&guard)
    }

    /// 修改状态并立即原子保存。
    pub fn mutate<R>(&self, f: impl FnOnce(&mut AppState) -> R) -> Result<R, String> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let result = f(&mut guard);
        write_atomic(&self.path, &guard)?;
        Ok(result)
    }
}

/// 通过同目录临时文件写入后原子 rename，失败时保留原文件并清理临时文件。
pub fn write_atomic(path: &Path, state: &AppState) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| format!("序列化状态失败：{e}"))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建状态目录失败：{e}"))?;
    }
    let tmp_path = path.with_extension("json.tmp");

    let result = (|| -> Result<(), String> {
        let mut file = fs::File::create(&tmp_path).map_err(|e| format!("创建临时文件失败：{e}"))?;
        file.write_all(&bytes)
            .map_err(|e| format!("写入临时文件失败：{e}"))?;
        file.sync_all()
            .map_err(|e| format!("同步临时文件失败：{e}"))?;
        drop(file);
        fs::rename(&tmp_path, path).map_err(|e| format!("替换状态文件失败：{e}"))?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GeneralSettings, Platform, PlatformSnapshot};
    use std::collections::HashMap;

    fn temp_state_path(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("meerkat-store-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("meerkat").join("state.json")
    }

    #[test]
    fn defaults_enable_autostart_and_system_theme() {
        let settings = GeneralSettings::default();
        assert!(settings.autostart);
        assert_eq!(settings.theme, "system");
    }

    #[test]
    fn saves_and_loads_roundtrip_with_atomic_write() {
        let path = temp_state_path("roundtrip");
        let store = Store::load(path.clone());
        store
            .mutate(|state| {
                state.platforms.push(Platform {
                    id: "p1".to_string(),
                    kind: "uptime-kuma".to_string(),
                    title: "示例".to_string(),
                    status_page_url: "https://example.com/status/demo".to_string(),
                    base_url: "https://example.com".to_string(),
                    slug: "demo".to_string(),
                    interval_sec: 30,
                });
                state.snapshots.insert(
                    "p1".to_string(),
                    PlatformSnapshot {
                        monitors: Vec::new(),
                        last_checked_at: Some(1_700_000_000_000),
                        poll_failed: false,
                    },
                );
                state.settings.theme = "dark".to_string();
                state.has_launched = true;
            })
            .unwrap();

        assert!(!path.with_extension("json.tmp").exists());
        assert_eq!(
            path.file_name().and_then(|s| s.to_str()),
            Some("state.json")
        );
        assert_eq!(
            path.parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str()),
            Some("meerkat")
        );

        let reloaded = Store::load(path.clone());
        reloaded.read(|state| {
            assert_eq!(state.platforms.len(), 1);
            assert_eq!(state.snapshots.len(), 1);
            assert_eq!(state.settings.theme, "dark");
            assert!(state.has_launched);
        });

        // 再次保存覆盖旧内容，不残留临时文件
        reloaded
            .mutate(|state| {
                state.settings.theme = "light".to_string();
            })
            .unwrap();
        let again = Store::load(path.clone());
        again.read(|state| assert_eq!(state.settings.theme, "light"));
        assert!(!path.with_extension("json.tmp").exists());
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn missing_or_corrupt_state_falls_back_to_default() {
        let path = temp_state_path("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"{not json").unwrap();
        let store = Store::load(path.clone());
        store.read(|state| {
            assert!(state.platforms.is_empty());
            assert!(state.settings.autostart);
        });
        let _ = fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn serialized_shape_uses_camel_case_fields() {
        let state = AppState {
            platforms: Vec::new(),
            snapshots: HashMap::new(),
            unresolved: Vec::new(),
            settings: GeneralSettings::default(),
            has_launched: false,
        };
        let value = serde_json::to_value(&state).unwrap();
        assert!(value.get("hasLaunched").is_some());
        assert!(value["settings"].get("autostart").is_some());
    }
}
