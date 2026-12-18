//! 状态栏面板窗口的显示、定位与尺寸控制。

use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, Monitor, PhysicalPosition, Position, Rect, Size, WebviewWindow};

/// 最近一次托盘交互的锚点：图标矩形与点击位置（物理像素）。
#[derive(Clone, Copy)]
struct TrayAnchor {
    rect: Rect,
    cursor: PhysicalPosition<f64>,
}

/// 面板窗口相关运行时状态：最近一次托盘锚点与失焦隐藏时间。
#[derive(Default)]
pub struct PanelState {
    last_anchor: Mutex<Option<TrayAnchor>>,
    last_blur_hide: Mutex<Option<Instant>>,
}

pub fn record_tray(app: &AppHandle, rect: Rect, cursor: PhysicalPosition<f64>) {
    let state = app.state::<PanelState>();
    *state
        .last_anchor
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(TrayAnchor { rect, cursor });
}

pub fn record_blur_hide(app: &AppHandle) {
    let state = app.state::<PanelState>();
    *state
        .last_blur_hide
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Instant::now());
}

fn rect_physical(rect: Rect, scale: f64) -> (f64, f64, f64, f64) {
    let (x, y) = match rect.position {
        Position::Physical(position) => (position.x as f64, position.y as f64),
        Position::Logical(position) => (position.x * scale, position.y * scale),
    };
    let (width, height) = match rect.size {
        Size::Physical(size) => (size.width as f64, size.height as f64),
        Size::Logical(size) => (size.width * scale, size.height * scale),
    };
    (x, y, width, height)
}

/// 返回包含指定物理坐标的显示器。
fn monitor_at(panel: &WebviewWindow, point: PhysicalPosition<f64>) -> Option<Monitor> {
    let monitors = panel.available_monitors().ok()?;
    monitors.into_iter().find(|monitor| {
        let origin = monitor.position();
        let size = monitor.size();
        let (left, top) = (origin.x as f64, origin.y as f64);
        point.x >= left
            && point.x < left + size.width as f64
            && point.y >= top
            && point.y < top + size.height as f64
    })
}

/// 显示状态栏面板并定位到托盘图标附近。
pub fn show_panel(app: &AppHandle) {
    let Some(panel) = app.get_webview_window("panel") else {
        return;
    };
    let anchor = *app
        .state::<PanelState>()
        .last_anchor
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // 以鼠标所在屏幕为准（托盘点击与通知点击都发生在光标处）；
    // 面板隐藏时其 current_monitor 仍是上次停留的屏幕，多屏下会把坐标夹到错误的屏幕。
    let point = panel
        .cursor_position()
        .ok()
        .or_else(|| anchor.map(|anchor| anchor.cursor));
    let monitor = point
        .and_then(|point| monitor_at(&panel, point))
        .or_else(|| panel.current_monitor().ok().flatten())
        .or_else(|| panel.primary_monitor().ok().flatten());

    if let Some(monitor) = monitor {
        let scale = monitor.scale_factor();
        let monitor_position = monitor.position();
        let monitor_size = monitor.size();
        let mx = monitor_position.x as f64;
        let my = monitor_position.y as f64;
        let mw = monitor_size.width as f64;
        let mh = monitor_size.height as f64;
        let panel_size = panel
            .outer_size()
            .unwrap_or_else(|_| tauri::PhysicalSize::new(360, 480));
        let pw = panel_size.width as f64;
        let ph = panel_size.height as f64;
        let margin = 8.0 * scale;

        let (left, top) = match anchor {
            Some(TrayAnchor { rect, .. }) => {
                let (tx, ty, tw, th) = rect_physical(rect, scale);
                let gap = 4.0 * scale;
                let min_left = mx + margin;
                let max_left = (mx + mw - pw - margin).max(min_left);
                let left = (tx + tw - pw).clamp(min_left, max_left);
                let below = ty + th + gap;
                let above = ty - ph - gap;
                let raw_top = if ty + th / 2.0 < my + mh / 2.0 {
                    below
                } else {
                    above
                };
                let min_top = my + margin;
                let max_top = (my + mh - ph - margin).max(min_top);
                (left, raw_top.clamp(min_top, max_top))
            }
            None => (mx + mw - pw - 12.0 * scale, my + 32.0 * scale),
        };
        let _ = panel.set_position(PhysicalPosition::new(
            left.round() as i32,
            top.round() as i32,
        ));
    }

    let _ = panel.show();
    let _ = panel.set_focus();
}

pub fn hide_panel(app: &AppHandle) {
    if let Some(panel) = app.get_webview_window("panel") {
        let _ = panel.hide();
    }
}

/// 点击托盘图标切换面板显示；刚因失焦隐藏时忽略紧随其后的托盘点击。
pub fn toggle_panel(app: &AppHandle) {
    let Some(panel) = app.get_webview_window("panel") else {
        return;
    };
    if panel.is_visible().unwrap_or(false) {
        let _ = panel.hide();
        return;
    }
    let recently_hidden = app
        .state::<PanelState>()
        .last_blur_hide
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .is_some_and(|instant| instant.elapsed() < Duration::from_millis(200));
    if recently_hidden {
        return;
    }
    show_panel(app);
}

/// 根据前端测量的内容高度调整面板高度，上限为屏幕高度的 60%。
pub fn set_panel_height(app: &AppHandle, height: f64) {
    let Some(panel) = app.get_webview_window("panel") else {
        return;
    };
    let monitor = panel
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| panel.primary_monitor().ok().flatten());
    let max_height = monitor
        .map(|monitor| monitor.size().height as f64 / monitor.scale_factor() * 0.6)
        .unwrap_or(600.0);
    let logical_height = height.clamp(120.0, max_height.max(120.0));
    let _ = panel.set_size(tauri::LogicalSize::new(360.0, logical_height));
}
