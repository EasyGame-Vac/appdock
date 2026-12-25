//! 内置 AI 助手（P1）：AppDock 原生面板 + 通过 ACP（`opencode acp`）复用 OpenCode Agent。
//!
//! 每轮提问启动一个 `opencode acp` 子进程：initialize → session/new 或 session/resume →
//! session/prompt，流式展示 agent_message_chunk / tool_call；权限请求 `session/request_permission`
//! 通过 AppDock 原生选项按钮回复；取消时终止子进程。工作目录固定为
//! `%APPDATA%\AppDock\ai-workspace`（绝对路径），避免默认落进用户主目录。

use std::cell::Cell;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;

use rune::{Live, TextEdit, Waker};
use serde_json::{Value, json};

use crate::theme::Viewport;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssistantRole {
    User,
    Assistant,
    Tool,
    Error,
}

#[derive(Clone, Debug)]
pub struct AssistantMessage {
    pub role: AssistantRole,
    pub text: String,
}

pub struct AssistantPermission {
    pub title: String,
    pub options: Vec<(String, String)>, // (optionId, 显示名称)
    pub reply: Option<SyncSender<Option<String>>>,
}

#[derive(Clone, Debug)]
pub struct AssistantSessionInfo {
    pub id: String,
    pub title: String,
    pub updated_at: Option<String>,
}

pub enum AssistantEvent {
    SessionId(String),
    Model(String),
    Models(Vec<String>),
    Sessions(Vec<AssistantSessionInfo>),
    HistoryLoaded {
        session_id: String,
        messages: Vec<AssistantMessage>,
        model: Option<String>,
    },
    TextDelta(String),
    ToolCall(String),
    Permission {
        title: String,
        options: Vec<(String, String)>,
        reply: SyncSender<Option<String>>,
    },
    Finished,
    Error(String),
}

#[derive(Clone, Debug)]
pub struct MascotDrag {
    pub start_pointer: [f32; 2],
    pub start_right: f32,
    pub start_bottom: f32,
}

#[derive(Clone, Debug)]
pub struct PanelDrag {
    pub start_pointer: [f32; 2],
    /// 按下时面板左上角的实际显示位置（滑块基准）。
    pub start_pos: [f32; 2],
    pub current_pos: [f32; 2],
    /// 拖动前持久化的位置，取消时恢复。
    pub original_pos: Option<[f32; 2]>,
}

#[derive(Clone, Debug)]
pub struct PanelResize {
    pub start_pointer: [f32; 2],
    pub start_size: [f32; 2],
    pub current_size: [f32; 2],
    pub pos: [f32; 2],
    pub original_size: Option<[f32; 2]>,
    pub original_pos: Option<[f32; 2]>,
}

pub const PANEL_DEFAULT_W: f32 = 460.0;
pub const PANEL_DEFAULT_H: f32 = 560.0;
pub const PANEL_MIN_W: f32 = 340.0;
pub const PANEL_MIN_H: f32 = 360.0;
pub const PANEL_RESIZE_HANDLE: f32 = 24.0;

fn panel_content_height(viewport: Viewport) -> f32 {
    (viewport.height - crate::components::topbar::TOPBAR_HEIGHT).max(0.0)
}

/// 小坞面板最终尺寸：未保存时用默认尺寸，已保存则沿用并夹取到窗口内容区及最小可用尺寸内。
pub fn panel_size(viewport: Viewport, saved: Option<[f32; 2]>) -> [f32; 2] {
    let fallback = [PANEL_DEFAULT_W, PANEL_DEFAULT_H];
    let desired = match saved {
        Some(s) => [
            if s[0].is_finite() { s[0] } else { fallback[0] },
            if s[1].is_finite() { s[1] } else { fallback[1] },
        ],
        None => fallback,
    };
    let max_w = viewport.width.max(1.0);
    let max_h = panel_content_height(viewport).max(1.0);
    let min_w = PANEL_MIN_W.min(max_w);
    let min_h = PANEL_MIN_H.min(max_h);
    [desired[0].clamp(min_w, max_w), desired[1].clamp(min_h, max_h)]
}

/// 固定左上角缩放时，右下角不能超出内容区。
pub fn clamp_panel_size_at(viewport: Viewport, pos: [f32; 2], size: [f32; 2]) -> [f32; 2] {
    let max_w = (viewport.width - pos[0]).max(1.0);
    let max_h = (panel_content_height(viewport) - pos[1]).max(1.0);
    let min_w = PANEL_MIN_W.min(max_w);
    let min_h = PANEL_MIN_H.min(max_h);
    let w = if size[0].is_finite() { size[0] } else { min_w };
    let h = if size[1].is_finite() { size[1] } else { min_h };
    [w.clamp(min_w, max_w), h.clamp(min_h, max_h)]
}

/// 面板默认位置：在顶栏下方的内容区居中。
pub fn panel_center_pos(viewport: Viewport, size: [f32; 2]) -> [f32; 2] {
    let content_h = panel_content_height(viewport);
    [
        ((viewport.width - size[0]) * 0.5).max(0.0),
        ((content_h - size[1]) * 0.5).max(0.0),
    ]
}

/// 自由拖动时把面板左上角限制在内容区可见范围内，避免拖出窗口丢失。
pub fn clamp_panel_pos(viewport: Viewport, size: [f32; 2], pos: [f32; 2]) -> [f32; 2] {
    let max_x = (viewport.width - size[0]).max(0.0);
    let max_y = (panel_content_height(viewport) - size[1]).max(0.0);
    let x = if pos[0].is_finite() { pos[0] } else { 0.0 };
    let y = if pos[1].is_finite() { pos[1] } else { 0.0 };
    [x.clamp(0.0, max_x), y.clamp(0.0, max_y)]
}

#[cfg(test)]
mod panel_tests {
    use super::*;
    use crate::components::topbar::TOPBAR_HEIGHT;

    fn vp(width: f32, height: f32) -> Viewport {
        Viewport::new(width, height)
    }

    #[test]
    fn panel_center_pos_is_inside_content_area() {
        let viewport = vp(1440.0, 900.0);
        let size = panel_size(viewport, None);
        assert_eq!(size, [PANEL_DEFAULT_W, PANEL_DEFAULT_H]);
        let pos = panel_center_pos(viewport, size);
        assert_eq!(pos, [490.0, 144.0]);
        assert_eq!(TOPBAR_HEIGHT, 52.0);
        assert!(pos[1] + size[1] <= viewport.height - TOPBAR_HEIGHT);
    }

    #[test]
    fn panel_size_respects_saved_size_and_small_viewport() {
        let viewport = vp(1440.0, 900.0);
        assert_eq!(panel_size(viewport, Some([720.0, 680.0])), [720.0, 680.0]);
        assert_eq!(panel_size(viewport, Some([100.0, 100.0])), [PANEL_MIN_W, PANEL_MIN_H]);
        let small = vp(600.0, 400.0);
        assert_eq!(panel_size(small, None), [PANEL_DEFAULT_W, 348.0]);
        assert_eq!(panel_size(viewport, Some([9999.0, 9999.0])), [1440.0, 848.0]);
    }

    #[test]
    fn clamp_panel_pos_keeps_panel_inside_content_area() {
        let viewport = vp(1440.0, 900.0);
        let size = panel_size(viewport, None);
        assert_eq!(clamp_panel_pos(viewport, size, [-50.0, -80.0]), [0.0, 0.0]);
        assert_eq!(
            clamp_panel_pos(viewport, size, [9999.0, 9999.0]),
            [980.0, 288.0]
        );
        assert_eq!(
            clamp_panel_pos(viewport, size, [f32::NAN, f32::INFINITY]),
            [0.0, 0.0]
        );
    }

    #[test]
    fn clamp_panel_pos_allows_tall_panel_to_touch_content_top() {
        let viewport = vp(600.0, 400.0);
        let size = panel_size(viewport, None);
        assert_eq!(size, [PANEL_DEFAULT_W, 348.0]);
        assert_eq!(clamp_panel_pos(viewport, size, [80.0, 80.0]), [80.0, 0.0]);
        assert_eq!(
            clamp_panel_pos(viewport, size, [9999.0, 9999.0]),
            [140.0, 0.0]
        );
    }

    #[test]
    fn clamp_panel_size_at_keeps_bottom_right_in_content_area() {
        let viewport = vp(1440.0, 900.0);
        assert_eq!(
            clamp_panel_size_at(viewport, [200.0, 100.0], [900.0, 900.0]),
            [900.0, 748.0]
        );
        assert_eq!(
            clamp_panel_size_at(viewport, [200.0, 100.0], [2000.0, 2000.0]),
            [1240.0, 748.0]
        );
        assert_eq!(
            clamp_panel_size_at(viewport, [200.0, 100.0], [100.0, 100.0]),
            [PANEL_MIN_W, PANEL_MIN_H]
        );
        assert_eq!(
            clamp_panel_size_at(viewport, [1400.0, 800.0], [460.0, 560.0]),
            [40.0, 48.0]
        );
    }

    #[test]
    fn drag_callbacks_move_with_live_offset_and_commit_or_cancel() {
        let mut s = crate::AppState::default();
        s.assistant.panel_viewport.set([1440.0, 900.0]);
        s.assistant.panel_pos = Some([120.0, 20.0]);
        s.assistant.panel_size = Some([460.0, 560.0]);
        s.assistant_panel_drag_start([300.0, 100.0]);
        s.assistant_panel_drag_move([340.0, 130.0]);
        assert_eq!(s.assistant.panel_live_offset.get(), [40.0, 30.0]);
        assert_eq!(s.assistant.panel_pos, Some([120.0, 20.0]));
        s.assistant_panel_drag_move([9999.0, 9999.0]);
        assert_eq!(s.assistant.panel_live_offset.get(), [860.0, 268.0]);
        s.assistant_panel_drag_end(true);
        assert_eq!(s.assistant.panel_pos, Some([120.0, 20.0]));
        assert_eq!(s.assistant.panel_live_offset.get(), [0.0, 0.0]);
        assert!(s.assistant.panel_drag.is_none());

        // 松手提交：位置写入状态并归零 Live 偏移，下一帧由布局 pin 接住。
        s.assistant_panel_drag_start([300.0, 100.0]);
        s.assistant_panel_drag_move([340.0, 130.0]);
        s.assistant_panel_drag_end(true);
        assert_eq!(s.assistant.panel_pos, Some([120.0, 20.0]));
        assert_eq!(s.assistant.panel_live_offset.get(), [0.0, 0.0]);
        assert!(s.assistant.panel_drag.is_none());
    }

    #[test]
    fn resize_callbacks_update_live_size_and_clamp_or_cancel() {
        let mut s = crate::AppState::default();
        s.assistant.panel_viewport.set([1440.0, 900.0]);
        s.assistant.panel_pos = Some([100.0, 50.0]);
        s.assistant.panel_size = Some([460.0, 560.0]);
        s.assistant.panel_live_w.set(460.0);
        s.assistant.panel_live_h.set(560.0);
        s.assistant_panel_resize_start([500.0, 500.0]);
        s.assistant_panel_resize_move([600.0, 560.0]);
        assert_eq!(s.assistant.panel_live_w.get(), 560.0);
        assert_eq!(s.assistant.panel_live_h.get(), 620.0);
        assert_eq!(s.assistant.panel_size, Some([460.0, 560.0]));
        s.assistant_panel_resize_move([9999.0, 9999.0]);
        assert_eq!(s.assistant.panel_live_w.get(), 1340.0);
        assert_eq!(s.assistant.panel_live_h.get(), 798.0);
        s.assistant_panel_resize_end(true);
        assert_eq!(s.assistant.panel_size, Some([460.0, 560.0]));
        assert_eq!(s.assistant.panel_pos, Some([100.0, 50.0]));
        assert_eq!(s.assistant.panel_live_w.get(), 460.0);
        assert_eq!(s.assistant.panel_live_h.get(), 560.0);
        assert!(s.assistant.panel_resize.is_none());
    }

    #[test]
    fn parses_exported_session_messages_and_model() {
        use serde_json::json;
        let value = json!({
            "info": {
                "model": { "id": "deepseek-v4.1-flash", "providerID": "opencode-go", "variant": "default" }
            },
            "messages": [
                { "type": "model-switched", "model": {} },
                { "type": "user", "text": "你好" },
                {
                    "type": "assistant",
                    "content": [
                        { "type": "reasoning", "text": "内部推理" },
                        { "type": "tool", "name": "appdock_overview", "state": { "status": "completed" } },
                        { "type": "tool", "name": "appdock_remove", "state": { "status": "failed" } },
                        { "type": "text", "text": "第一段" },
                        { "type": "text", "text": "第二段" }
                    ]
                },
                { "type": "idle" }
            ]
        });
        let messages = parse_exported_messages(&value).expect("解析导出消息");
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0].role, AssistantRole::User);
        assert_eq!(messages[0].text, "你好");
        assert_eq!(messages[1].role, AssistantRole::Tool);
        assert_eq!(messages[1].text, "调用工具：appdock_overview");
        assert_eq!(messages[2].role, AssistantRole::Tool);
        assert_eq!(messages[2].text, "工具失败：appdock_remove");
        assert_eq!(messages[3].role, AssistantRole::Assistant);
        assert_eq!(messages[3].text, "第一段第二段");
        assert_eq!(
            export_session_model(&value).as_deref(),
            Some("opencode-go/deepseek-v4.1-flash")
        );
    }
}

pub struct AssistantState {
    /// 右下角小坞形象：距离窗口右边 / 下边的边距、是否贴右边隐藏、是否临时展开、拖拽状态。
    pub mascot_right: f32,
    pub mascot_bottom: f32,
    pub mascot_docked: bool,
    pub mascot_peek: bool,
    /// 贴边收起后，需要鼠标先离开图标再悬停才会展开（避免松手时指针仍在图标上导致刚收起就展开）。
    pub mascot_hover_armed: bool,
    pub mascot_dragged: bool,
    /// 指针当前是否悬停在小坞上（用于悬停上浮 / 标签淡入）。
    pub mascot_hovering: bool,
    /// 拖动时的倾斜角度（弧度）。
    pub mascot_tilt: f32,
    pub mascot_drag: Option<MascotDrag>,
    /// 小坞面板左上角相对内容区（顶栏下方）的坐标；None 表示尚未拖动过，按窗口居中显示。
    pub panel_pos: Option<[f32; 2]>,
    /// 用户缩放后的面板尺寸；None 表示使用默认尺寸。
    pub panel_size: Option<[f32; 2]>,
    pub panel_drag: Option<PanelDrag>,
    pub panel_resize: Option<PanelResize>,
    /// 拖动中的实时位移（仅触发布局后的绘制偏移，不重建界面）。
    pub panel_live_offset: Live<[f32; 2]>,
    /// 缩放中的实时宽高（仅绑定布局尺寸，不重建界面）。
    pub panel_live_w: Live<f32>,
    pub panel_live_h: Live<f32>,
    /// 最近一帧渲染时的窗口逻辑尺寸，供拖动/缩放边界夹取使用。
    pub panel_viewport: Cell<[f32; 2]>,
    pub open: bool,
    pub input: TextEdit,
    pub messages: Vec<AssistantMessage>,
    pub busy: bool,
    pub session_id: Option<String>,
    /// 当前 ACP 会话上报的模型（provider/model#variant），未上报时回退读取 OpenCode 全局默认模型。
    pub model: Option<String>,
    /// 通过 `opencode models` 获取的可用模型列表。
    pub models: Vec<String>,
    pub models_loading: bool,
    pub model_menu_open: bool,
    /// 小坞专属设置面板（桌面整理等相关开关）。
    pub settings_open: bool,
    /// 历史会话（ACP session/list）。
    pub sessions: Vec<AssistantSessionInfo>,
    pub sessions_loading: bool,
    pub history_open: bool,
    pub loading_history: bool,
    pub auto_loaded: bool,
    /// 是否展开滚动的工具调用分组（默认折叠）。
    pub show_tools: bool,
    pub error: Option<String>,
    pub permission: Option<AssistantPermission>,
    tx: Sender<AssistantEvent>,
    rx: Receiver<AssistantEvent>,
    pub child: Arc<Mutex<Option<Child>>>,
    waker: Option<Waker>,
}

fn last_session_path() -> PathBuf {
    crate::config_dir().join("assistant-session.ini")
}

fn mascot_layout_path() -> PathBuf {
    crate::config_dir().join("assistant-mascot.ini")
}

fn load_mascot_layout() -> (f32, f32, bool) {
    let mut right = 12.0f32;
    let mut bottom = 0.0f32;
    let mut docked = false;
    if let Ok(text) = std::fs::read_to_string(mascot_layout_path()) {
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                match k.trim() {
                    "right" => right = v.trim().parse().unwrap_or(right),
                    "bottom" => bottom = v.trim().parse().unwrap_or(bottom),
                    "docked" => docked = matches!(v.trim(), "1" | "true" | "yes"),
                    _ => {}
                }
            }
        }
    }
    (right.max(0.0), bottom.max(0.0), docked)
}

pub fn save_mascot_layout(right: f32, bottom: f32, docked: bool) {
    let path = mascot_layout_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let text = format!(
        "right={:.1}\nbottom={:.1}\ndocked={}\n",
        right.max(0.0),
        bottom.max(0.0),
        u8::from(docked)
    );
    let _ = std::fs::write(path, text);
}

fn panel_layout_path() -> PathBuf {
    crate::config_dir().join("assistant-panel.ini")
}

struct PanelLayout {
    pos: Option<[f32; 2]>,
    size: Option<[f32; 2]>,
}

fn load_panel_layout() -> PanelLayout {
    let mut pos = None;
    let mut size = None;
    if let Ok(text) = std::fs::read_to_string(panel_layout_path()) {
        let mut x = None;
        let mut y = None;
        let mut w = None;
        let mut h = None;
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                let val = v.trim().parse::<f32>().ok().filter(|v| v.is_finite());
                match k.trim() {
                    "x" => x = val,
                    "y" => y = val,
                    "w" => w = val,
                    "h" => h = val,
                    _ => {}
                }
            }
        }
        if let (Some(x), Some(y)) = (x, y) {
            pos = Some([x.max(0.0), y.max(0.0)]);
        }
        if let (Some(w), Some(h)) = (w, h) {
            size = Some([w, h]);
        }
    }
    PanelLayout { pos, size }
}

pub fn save_panel_layout(pos: [f32; 2], size: [f32; 2]) {
    let path = panel_layout_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let text = format!(
        "x={:.1}\ny={:.1}\nw={:.1}\nh={:.1}\n",
        pos[0].max(0.0),
        pos[1].max(0.0),
        size[0].max(0.0),
        size[1].max(0.0)
    );
    let _ = std::fs::write(path, text);
}

fn load_last_session() -> Option<String> {
    let text = std::fs::read_to_string(last_session_path()).ok()?;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == "session_id"
        {
            let v = v.trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

pub fn save_session_id(id: &str) {
    save_last_session(Some(id));
}

fn save_last_session(id: Option<&str>) {
    let path = last_session_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let text = match id {
        Some(id) => format!("session_id={id}\n"),
        None => String::new(),
    };
    let _ = std::fs::write(path, text);
}

impl Default for AssistantState {
    fn default() -> Self {
        let (tx, rx) = channel();
        let session_id = load_last_session();
        let (mascot_right, mascot_bottom, mascot_docked) = load_mascot_layout();
        let layout = load_panel_layout();
        let init_size = layout
            .size
            .unwrap_or([PANEL_DEFAULT_W, PANEL_DEFAULT_H]);
        Self {
            mascot_right,
            mascot_bottom,
            mascot_docked,
            mascot_peek: false,
            mascot_hover_armed: true,
            mascot_dragged: false,
            mascot_hovering: false,
            mascot_tilt: 0.0,
            mascot_drag: None,
            panel_pos: layout.pos,
            panel_size: layout.size,
            panel_drag: None,
            panel_resize: None,
            panel_live_offset: Live::new([0.0, 0.0]),
            panel_live_w: Live::new(init_size[0]),
            panel_live_h: Live::new(init_size[1]),
            panel_viewport: Cell::new([1440.0, 900.0]),
            open: false,
            input: TextEdit::default(),
            messages: Vec::new(),
            busy: false,
            session_id,
            model: None,
            models: Vec::new(),
            models_loading: false,
            model_menu_open: false,
            settings_open: false,
            sessions: Vec::new(),
            sessions_loading: false,
            history_open: false,
            loading_history: false,
            auto_loaded: false,
            show_tools: false,
            error: None,
            permission: None,
            tx,
            rx,
            child: Arc::new(Mutex::new(None)),
            waker: None,
        }
    }
}

impl AssistantState {
    pub fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    /// 内置助手专用工作区：写入受限 OpenCode 项目配置（默认 agent `appdock`，拒绝 shell / 文件读写 /
    /// 子代理等所有非 AppDock MCP 工具，仅允许 `appdock_*` 工具），避免默认 build agent 乱跑命令。
    pub fn workspace_dir() -> PathBuf {
        let dir = crate::config_dir().join("ai-workspace");
        let _ = std::fs::create_dir_all(&dir);
        let deny_all = json!([
            { "action": "*", "resource": "*", "effect": "deny" },
            { "action": "appdock_*", "resource": "*", "effect": "allow" }
        ]);
        let cfg = json!({
            "$schema": "https://opencode.ai/config.json",
            "default_agent": "appdock",
            "permissions": deny_all,
            "agents": {
                "appdock": {
                    "description": "AppDock 控制台助手：仅通过 AppDock MCP 工具查询与操作 AppDock",
                    "mode": "primary",
                    "system": "你是 AppDock 的内置助手。只能使用 appdock_ 前缀的本地 MCP 工具来查询和控制 AppDock；禁止使用 shell、文件读写、代码执行、网络、子代理或询问工具；不要读取或修改配置文件。先用 overview / list_apps / get_console_layout 等只读工具获取真实状态；名称重名或模糊时先向用户确认，不要猜测。更新、卸载、结束运行等高影响动作必须先生成计划并调用 confirm_plan，由用户在 AppDock 原生确认框中确认。回答简洁中文。"
                }
            }
        });
        if let Ok(text) = serde_json::to_string_pretty(&cfg) {
            let path = dir.join("opencode.json");
            let stale = std::fs::read_to_string(&path).map(|s| s != text).unwrap_or(true);
            if stale {
                let _ = std::fs::write(path, text);
            }
        }
        dir
    }

    pub fn drain_events(&mut self) -> Vec<AssistantEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    /// 录制专用（仅开发版）：模拟「用户发送一句话」——写入可选模型、记录用户消息、
    /// 显示“正在思考…”占位，但不启动 `opencode acp` 子进程、不调用任何模型。
    /// 供 `--scene console-tidy` 的宣传片实机录制脚本按时间线调用（`assistant_submit` 是
    /// 真入口；这里只把 UI 状态摆到同一帧上，后续预览/确认/整理动画仍走真实 AppState 逻辑）。
    pub fn submit_scripted(&mut self, model: Option<String>) {
        if self.busy {
            return;
        }
        let prompt = self.input.text.trim().to_string();
        if prompt.is_empty() {
            return;
        }
        self.input.replace_text("");
        self.error = None;
        self.permission = None;
        if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
            self.model = Some(m);
        }
        self.busy = true;
        self.messages.push(AssistantMessage {
            role: AssistantRole::User,
            text: prompt,
        });
        self.messages.push(AssistantMessage {
            role: AssistantRole::Assistant,
            text: String::new(),
        });
    }

    /// 录制专用（仅开发版）：设置助手面板当前显示的模型名（不调用任何模型）。
    pub fn set_scripted_model(&mut self, model: &str) {
        self.model = Some(model.to_string());
    }

    /// 录制专用（仅开发版）：把“正在思考”的占位替换为一句助手回复并结束忙碌状态。
    pub fn finish_scripted_reply(&mut self, reply: &str) {
        if let Some(last) = self.messages.last_mut()
            && last.role == AssistantRole::Assistant
        {
            last.text = reply.to_string();
        } else {
            self.messages.push(AssistantMessage {
                role: AssistantRole::Assistant,
                text: reply.to_string(),
            });
        }
        self.busy = false;
        self.permission = None;
    }

    /// 录制专用（仅开发版）：助手把流程文字设为“整理排序预览完成”。
    pub fn scripted_tool_label(&mut self, label: &str) {
        self.messages.push(AssistantMessage {
            role: AssistantRole::Tool,
            text: label.to_string(),
        });
    }

    pub fn submit(&mut self) {
        if self.busy {
            return;
        }
        let prompt = self.input.text.trim().to_string();
        if prompt.is_empty() {
            return;
        }
        let Some(bin) = find_opencode_bin() else {
            self.error = Some(
                "未找到 OpenCode CLI（opencode / opencode-cli.exe）。请安装 OpenCode 或设置环境变量 APPDOCK_OPENCODE_BIN 后重试。"
                    .into(),
            );
            return;
        };
        self.input.replace_text("");
        self.error = None;
        self.permission = None;
        if self.model.is_none() {
            self.model = opencode_default_model();
        }
        self.busy = true;
        self.messages.push(AssistantMessage {
            role: AssistantRole::User,
            text: prompt.clone(),
        });
        self.messages.push(AssistantMessage {
            role: AssistantRole::Assistant,
            text: String::new(),
        });
        let session = self.session_id.clone();
        let cwd = Self::workspace_dir();
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        let child_slot = self.child.clone();
        let desired_model = self.model.clone();
        thread::spawn(move || {
            run_turn(bin, cwd, session, prompt, desired_model, tx, wake, child_slot);
        });
    }

    /// 后台运行 `opencode models` 获取可选模型列表（provider/model）。
    pub fn refresh_models(&mut self) {
        if self.models_loading {
            return;
        }
        let Some(bin) = find_opencode_bin() else {
            self.models.clear();
            self.error = Some("未找到 OpenCode CLI，无法获取模型列表".into());
            return;
        };
        self.models_loading = true;
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let mut cmd = Command::new(&bin);
            cmd.arg("models").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            let models: Vec<String> = match cmd.output() {
                Ok(out) if out.status.success() => {
                    let text = String::from_utf8_lossy(&out.stdout);
                    let mut list: Vec<String> = Vec::new();
                    for line in text.lines() {
                        let line = line.trim();
                        if line.is_empty() {
                            continue;
                        }
                        // 某些版本输出 "provider/model  name" 形式，取第一列作为值。
                        let token = line.split_whitespace().next().unwrap_or(line);
                        if !token.contains('/') {
                            continue;
                        }
                        let token = token.trim().to_string();
                        if !list.iter().any(|m| m == &token) {
                            list.push(token);
                        }
                    }
                    list
                }
                _ => Vec::new(),
            };
            let _ = tx.send(AssistantEvent::Models(models));
            if let Some(wake) = &wake {
                wake();
            }
        });
    }

    pub fn stop(&mut self) {
        if !self.busy {
            return;
        }
        if let Ok(mut slot) = self.child.lock()
            && let Some(mut child) = slot.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(perm) = self.permission.take()
            && let Some(reply) = perm.reply
        {
            let _ = reply.send(None);
        }
        self.busy = false;
        self.messages.push(AssistantMessage {
            role: AssistantRole::Tool,
            text: "已停止本轮请求".into(),
        });
    }

    /// 应用退出时直接终止助手子进程并释放等待中的权限确认，不追加会话消息。
    pub fn shutdown(&mut self) {
        if let Ok(mut slot) = self.child.lock()
            && let Some(mut child) = slot.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(perm) = self.permission.take()
            && let Some(reply) = perm.reply
        {
            let _ = reply.send(None);
        }
        self.busy = false;
    }

    pub fn new_session(&mut self) {
        if self.busy {
            self.stop();
        }
        self.session_id = None;
        save_last_session(None);
        self.auto_loaded = true;
        self.messages.clear();
        self.error = None;
        self.permission = None;
        self.history_open = false;
        self.input.replace_text("");
    }

    /// 读取 OpenCode 中该工作区的历史会话列表（ACP session/list）。
    pub fn refresh_sessions(&mut self) {
        if self.sessions_loading {
            return;
        }
        let Some(bin) = find_opencode_bin() else {
            self.sessions.clear();
            self.error = Some("未找到 OpenCode CLI，无法读取历史会话".into());
            return;
        };
        self.sessions_loading = true;
        let cwd = Self::workspace_dir();
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            list_sessions_job(bin, cwd, tx, wake);
        });
    }

    /// 通过 ACP session/load 加载历史会话并回放消息。
    pub fn load_session(&mut self, session_id: String) {
        if self.busy || self.loading_history {
            return;
        }
        let Some(bin) = find_opencode_bin() else {
            self.error = Some("未找到 OpenCode CLI，无法加载历史会话".into());
            return;
        };
        self.history_open = false;
        self.loading_history = true;
        self.error = None;
        self.permission = None;
        self.history_open = false;
        let cwd = Self::workspace_dir();
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            load_session_job(bin, cwd, session_id, tx, wake);
        });
    }

    /// 面板打开时自动加载上次会话（每个进程只自动尝试一次）。
    pub fn auto_load_last_if_needed(&mut self) {
        if self.auto_loaded {
            return;
        }
        self.auto_loaded = true;
        if self.messages.is_empty()
            && !self.busy
            && !self.loading_history
            && let Some(sid) = self.session_id.clone()
        {
            self.load_session(sid);
        }
    }

    pub fn choose_permission(&mut self, option_id: Option<String>) {
        if let Some(perm) = self.permission.take()
            && let Some(reply) = perm.reply
        {
            let _ = reply.send(option_id);
        }
    }
}

/// 查找 OpenCode CLI：APPDOCK_OPENCODE_BIN → PATH → Rune OpenCode 桌面内置 CLI（Windows 常见位置）。
pub fn find_opencode_bin() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("APPDOCK_OPENCODE_BIN") {
        let p = PathBuf::from(p.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in ["opencode.exe", "opencode-cli.exe", "opencode.cmd", "opencode.bat", "opencode"] {
                let cand = dir.join(name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        roots.push(PathBuf::from(&appdata).join("rune-opencode.stable").join("cli"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(&local).join("Programs").join("opencode").join("cli"));
    }
    let mut candidates: VecDeque<PathBuf> = VecDeque::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        let mut versions: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        for dir in versions.into_iter().rev() {
            for name in ["opencode-cli.exe", "opencode.exe"] {
                let cand = dir.join(name);
                if cand.is_file() {
                    candidates.push_back(cand);
                }
            }
        }
    }
    candidates.pop_front()
}

fn write_json(stdin: &mut impl Write, value: &Value) -> Result<(), String> {
    let line = serde_json::to_string(value).map_err(|e| e.to_string())?;
    stdin.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
    stdin.write_all(b"\n").map_err(|e| e.to_string())?;
    stdin.flush().map_err(|e| e.to_string())
}

fn run_turn(
    bin: PathBuf,
    cwd: PathBuf,
    session: Option<String>,
    prompt: String,
    desired_model: Option<String>,
    tx: Sender<AssistantEvent>,
    wake: Option<Waker>,
    child_slot: Arc<Mutex<Option<Child>>>,
) {
    let mut emit = |ev: AssistantEvent| {
        let _ = tx.send(ev);
        if let Some(wake) = &wake {
            wake();
        }
    };
    let mut cmd = Command::new(&bin);
    cmd.arg("acp")
        .current_dir(&cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            emit(AssistantEvent::Error(format!(
                "无法启动 OpenCode ACP（{}）：{e}",
                bin.display()
            )));
            return;
        }
    };
    let mut stdin = match child.stdin.take() {
        Some(s) => s,
        None => {
            emit(AssistantEvent::Error("无法打开 OpenCode ACP 输入流".into()));
            let _ = child.kill();
            return;
        }
    };
    let stdout = match child.stdout.take() {
        Some(s) => s,
        None => {
            emit(AssistantEvent::Error("无法读取 OpenCode ACP 输出流".into()));
            let _ = child.kill();
            return;
        }
    };
    if let Some(stderr) = child.stderr.take() {
        thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for _ in reader.lines() {
                // 仅排空避免管道阻塞；日志不暴露到界面。
            }
        });
    }
    if let Ok(mut slot) = child_slot.lock() {
        *slot = Some(child);
    }

    let result = run_protocol(&mut stdin, stdout, cwd, session, prompt, desired_model, &mut emit);
    if let Err(err) = result {
        emit(AssistantEvent::Error(err));
    }
    if let Ok(mut slot) = child_slot.lock()
        && let Some(mut child) = slot.take()
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[allow(unused_assignments)]
#[allow(clippy::too_many_arguments)]
fn run_protocol(
    stdin: &mut impl Write,
    stdout: impl std::io::Read,
    cwd: PathBuf,
    session: Option<String>,
    prompt: String,
    desired_model: Option<String>,
    emit: &mut impl FnMut(AssistantEvent),
) -> Result<(), String> {
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    let cwd_str = cwd.to_string_lossy().to_string();

    write_json(
        stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": { "readTextFile": false, "writeTextFile": false },
                    "terminal": false
                },
                "clientInfo": { "name": "AppDock", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
    )?;

    let mut next_id: u64 = 2;
    let mut session_id: Option<String> = session;

    // 读取并分发消息，直到指定 id 的响应到达。
    let mut pending_request_id: Option<u64> = Some(1);
    let mut stage = 0u8; // 0 init, 1 session, 2 prompt
    let mut resuming = session_id.is_some();

    loop {
        line.clear();
        let n = reader.read_line(&mut line).map_err(|e| e.to_string())?;
        if n == 0 {
            if stage >= 2 {
                emit(AssistantEvent::Error("OpenCode ACP 已退出（可能被停止或连接中断）".into()));
            } else {
                emit(AssistantEvent::Error("OpenCode ACP 进程提前退出；请确认 OpenCode 已登录并可用".into()));
            }
            return Ok(());
        }
        let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        // 1) 来自 Agent 的请求（需要客户端回复）。
        if msg.get("method").is_some() && msg.get("id").is_some() {
            let req_id = msg.get("id").cloned().unwrap_or(Value::Null);
            let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
            if method == "session/request_permission" {
                let params = msg.get("params").cloned().unwrap_or(Value::Null);
                let title = params
                    .pointer("/toolCall/title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("工具调用权限请求")
                    .to_string();
                let options: Vec<(String, String)> = params
                    .get("options")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|o| {
                                let id = o.get("optionId")?.as_str()?.to_string();
                                let name = o
                                    .get("name")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or(&id)
                                    .to_string();
                                Some((id, name))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let (reply_tx, reply_rx) = sync_channel::<Option<String>>(1);
                emit(AssistantEvent::Permission {
                    title,
                    options,
                    reply: reply_tx,
                });
                let choice = reply_rx
                    .recv_timeout(std::time::Duration::from_secs(300))
                    .ok()
                    .flatten();
                let result = match choice {
                    Some(option_id) => json!({
                        "outcome": { "outcome": "selected", "optionId": option_id }
                    }),
                    None => json!({ "outcome": { "outcome": "cancelled" } }),
                };
                let _ = write_json(stdin, &json!({"jsonrpc":"2.0","id":req_id,"result":result}));
            } else {
                let _ = write_json(
                    stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": { "code": -32601, "message": format!("AppDock client does not support {method}") }
                    }),
                );
            }
            continue;
        }
        // 2) 通知：流式文本 / 工具调用。
        if let Some(method) = msg.get("method").and_then(|v| v.as_str()) {
            if method == "session/update"
                && let Some(update) = msg.pointer("/params/update")
            {
                match update.get("sessionUpdate").and_then(|v| v.as_str()).unwrap_or("") {
                    "agent_message_chunk" => {
                        if let Some(text) = update.pointer("/content/text").and_then(|v| v.as_str()) {
                            emit(AssistantEvent::TextDelta(text.to_string()));
                        }
                    }
                    "config_option_update" => {
                        if let Some(model) = extract_model(update) {
                            emit(AssistantEvent::Model(model));
                        }
                    }
                    "tool_call" => {
                        let name = update
                            .get("name")
                            .and_then(|v| v.as_str())
                            .or_else(|| update.get("title").and_then(|v| v.as_str()))
                            .unwrap_or("tool");
                        let args = update.get("rawInput").cloned().unwrap_or(Value::Null);
                        emit(AssistantEvent::ToolCall(tool_step_label(name, &args)));
                    }
                    "tool_call_update" => {
                        let status = update.get("status").and_then(|v| v.as_str()).unwrap_or("");
                        if status == "failed" {
                            let name = update
                                .get("name")
                                .and_then(|v| v.as_str())
                                .or_else(|| update.get("title").and_then(|v| v.as_str()))
                                .unwrap_or("工具");
                            emit(AssistantEvent::ToolCall(format!("工具失败 · {name}")));
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }
        // 3) 响应。
        let id = msg.get("id").and_then(|v| v.as_u64());
        if id.is_some() && id == pending_request_id {
            if let Some(err) = msg.get("error") {
                let message = err
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("未知错误")
                    .to_string();
                match stage {
                    0 => {
                        pending_request_id = None;
                        emit(AssistantEvent::Error(format!("OpenCode ACP 初始化失败：{message}")));
                        return Ok(());
                    }
                    1 => {
                        if resuming {
                            // session/resume 失败一次：回退 session/new。
                            resuming = false;
                            session_id = None;
                            next_id += 1;
                            let rid = next_id;
                            pending_request_id = Some(rid);
                            write_json(
                                stdin,
                                &json!({
                                    "jsonrpc": "2.0",
                                    "id": rid,
                                    "method": "session/new",
                                    "params": { "cwd": cwd_str, "mcpServers": [] }
                                }),
                            )?;
                        } else {
                            pending_request_id = None;
                            emit(AssistantEvent::Error(format!("创建 OpenCode 会话失败：{message}")));
                            return Ok(());
                        }
                    }
                    2 => {
                        pending_request_id = None;
                        emit(AssistantEvent::ToolCall(format!("切换模型失败：{message}")));
                    }
                    _ => {
                        pending_request_id = None;
                        emit(AssistantEvent::Error(format!("OpenCode 请求失败：{message}")));
                        return Ok(());
                    }
                }
            } else if let Some(result) = msg.get("result") {
                match stage {
                    0 => {
                        pending_request_id = None;
                    }
                    1 => {
                        if let Some(sid) = result.get("sessionId").and_then(|v| v.as_str()) {
                            session_id = Some(sid.to_string());
                            emit(AssistantEvent::SessionId(sid.to_string()));
                        }
                        if let Some(model) = extract_model(result) {
                            emit(AssistantEvent::Model(model));
                        }
                        pending_request_id = None;
                    }
                    2 => {
                        if let Some(model) = extract_model(result) {
                            emit(AssistantEvent::Model(model));
                        }
                        pending_request_id = None;
                    }
                    _ => {
                        pending_request_id = None;
                        emit(AssistantEvent::Finished);
                        return Ok(());
                    }
                }
            }
        }
        // 4) 推进阶段。
        if pending_request_id.is_none() {
            match stage {
                0 => {
                    stage = 1;
                    next_id += 1;
                    let rid = next_id;
                    pending_request_id = Some(rid);
                    match &session_id {
                        Some(sid) => {
                            resuming = true;
                            write_json(
                                stdin,
                                &json!({
                                    "jsonrpc":"2.0","id":rid,"method":"session/resume",
                                    "params":{ "sessionId": sid, "cwd": cwd_str, "mcpServers": [] }
                                }),
                            )?
                        }
                        None => {
                            resuming = false;
                            write_json(
                                stdin,
                                &json!({
                                    "jsonrpc":"2.0","id":rid,"method":"session/new",
                                    "params":{ "cwd": cwd_str, "mcpServers": [] }
                                }),
                            )?
                        }
                    }
                }
                1 => {
                    let Some(sid) = session_id.clone() else {
                        emit(AssistantEvent::Error("OpenCode 没有返回会话 ID".into()));
                        return Ok(());
                    };
                    if let Some(model) = desired_model.clone().filter(|m| !m.trim().is_empty()) {
                        stage = 2;
                        next_id += 1;
                        let rid = next_id;
                        pending_request_id = Some(rid);
                        write_json(
                            stdin,
                            &json!({
                                "jsonrpc":"2.0","id":rid,"method":"session/set_config_option",
                                "params":{ "sessionId": sid, "configId": "model", "value": model }
                            }),
                        )?;
                    } else {
                        stage = 3;
                        next_id += 1;
                        let rid = next_id;
                        pending_request_id = Some(rid);
                        write_json(
                            stdin,
                            &json!({
                                "jsonrpc":"2.0","id":rid,"method":"session/prompt",
                                "params":{ "sessionId": sid, "prompt":[{"type":"text","text": prompt}] }
                            }),
                        )?;
                    }
                }
                2 => {
                    let Some(sid) = session_id.clone() else {
                        return Ok(());
                    };
                    stage = 3;
                    next_id += 1;
                    let rid = next_id;
                    pending_request_id = Some(rid);
                    write_json(
                        stdin,
                        &json!({
                            "jsonrpc":"2.0","id":rid,"method":"session/prompt",
                            "params":{ "sessionId": sid, "prompt":[{"type":"text","text": prompt}] }
                        }),
                    )?;
                }
                _ => {}
            }
        }
    }
}

fn run_opencode_json(bin: &Path, cwd: &Path, args: &[&str]) -> Result<Value, String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("无法运行 OpenCode CLI（{}）：{e}", bin.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let detail = stderr
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .map(str::trim)
            .unwrap_or("无错误输出");
        return Err(format!(
            "OpenCode CLI 执行失败（{}）：{detail}",
            out.status
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("解析 OpenCode 输出失败：{e}"))
}

fn session_time(item: &Value) -> Option<String> {
    for key in [
        "updatedAt",
        "updated_at",
        "updated",
        "time",
        "createdAt",
        "created_at",
        "created",
    ] {
        match item.get(key) {
            Some(Value::String(s)) if !s.trim().is_empty() => return Some(s.clone()),
            Some(Value::Number(n)) => return Some(n.to_string()),
            _ => {}
        }
    }
    None
}

fn list_sessions_job(
    bin: PathBuf,
    cwd: PathBuf,
    tx: Sender<AssistantEvent>,
    wake: Option<Waker>,
) {
    let emit = |ev: AssistantEvent| {
        let _ = tx.send(ev);
        if let Some(wake) = &wake {
            wake();
        }
    };
    let result = (|| -> Result<(), String> {
        let value = run_opencode_json(&bin, &cwd, &["session", "list", "--format", "json"])?;
        let arr = value
            .as_array()
            .ok_or("OpenCode 会话列表格式无效（缺少 JSON 数组）")?;
        let sessions: Vec<AssistantSessionInfo> = arr
            .iter()
            .filter_map(|item| {
                let id = item
                    .get("id")
                    .or_else(|| item.get("sessionId"))
                    .and_then(|v| v.as_str())?
                    .to_string();
                let title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or("未命名会话")
                    .to_string();
                Some(AssistantSessionInfo {
                    id,
                    title,
                    updated_at: session_time(item),
                })
            })
            .collect();
        emit(AssistantEvent::Sessions(sessions));
        Ok(())
    })();
    if let Err(err) = result {
        emit(AssistantEvent::Error(err));
    }
}

/// 把 ACP 工具调用整理成可读的「执行过程」步骤，而不是裸露的 `调用工具：xxx`。
pub(crate) fn tool_step_label(name: &str, args: &Value) -> String {
    let short = name.strip_prefix("appdock_").unwrap_or(name);
    let count = |key: &str| -> String {
        args.get(key)
            .and_then(|v| v.as_array())
            .map(|a| format!("{} 项", a.len()))
            .unwrap_or_default()
    };
    match short {
        "get_console_layout" => "读取桌面布局".into(),
        "overview" => "读取整体概况".into(),
        "list_apps" => {
            let q = args
                .get("query")
                .and_then(|v| v.as_str())
                .filter(|v| !v.trim().is_empty())
                .map(|v| format!("「{v}」"))
                .unwrap_or_default();
            format!("查询软件列表{q}")
        }
        "apply_console_order" => {
            let preview = args.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true);
            let page = args
                .get("page")
                .and_then(|v| v.as_u64())
                .map(|p| format!(" · 第 {} 页", p + 1))
                .unwrap_or_default();
            let n = count("order");
            if preview {
                format!("预览桌面排序{page}（{n}）")
            } else {
                format!("应用桌面排序{page}（{n}）")
            }
        }
        "plan_merge_apps_to_folder" => format!("规划应用归组（{}）", count("app_ids")),
        "list_widgets" => "读取可用组件列表".into(),
        "add_widget" => {
            let key = args
                .get("widget")
                .and_then(|v| v.as_str())
                .filter(|v| !v.trim().is_empty())
                .map(|v| format!("「{v}」"))
                .unwrap_or_default();
            format!("添加桌面组件{key}")
        }
        "plan_add_widget" => {
            let key = args
                .get("widget")
                .and_then(|v| v.as_str())
                .filter(|v| !v.trim().is_empty())
                .map(|v| format!("「{v}」"))
                .unwrap_or_default();
            format!("预览添加桌面组件{key}")
        }
        "confirm_plan" => "打开原生确认框".into(),
        other if other.starts_with("plan_") => format!("生成确认计划 · {other}"),
        other if other.starts_with("plugin_") => format!("调用插件工具 · {}", &other[7..]),
        other => format!("调用工具 · {other}"),
    }
}

fn push_history_chunk(messages: &mut Vec<AssistantMessage>, role: AssistantRole, text: &str) {
    if let Some(last) = messages.last_mut()
        && last.role == role
    {
        last.text.push_str(text);
    } else {
        messages.push(AssistantMessage {
            role,
            text: text.to_string(),
        });
    }
}

fn export_session_model(value: &Value) -> Option<String> {
    let model = value.get("info")?.get("model")?;
    let id = model.get("id").and_then(|v| v.as_str())?.trim();
    if id.is_empty() {
        return None;
    }
    let provider = model
        .get("providerID")
        .or_else(|| model.get("providerId"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty());
    Some(match provider {
        Some(provider) => format!("{provider}/{id}"),
        None => id.to_string(),
    })
}

fn parse_exported_messages(value: &Value) -> Result<Vec<AssistantMessage>, String> {
    let arr = value
        .get("messages")
        .and_then(|v| v.as_array())
        .ok_or("OpenCode 会话导出缺少 messages 数组")?;
    let mut messages: Vec<AssistantMessage> = Vec::new();
    for msg in arr {
        match msg.get("type").and_then(|v| v.as_str()) {
            Some("user") => {
                if let Some(text) = msg.get("text").and_then(|v| v.as_str())
                    && !text.is_empty()
                {
                    push_history_chunk(&mut messages, AssistantRole::User, text);
                }
            }
            Some("assistant") => {
                if let Some(content) = msg.get("content").and_then(|v| v.as_array()) {
                    for part in content {
                        match part.get("type").and_then(|v| v.as_str()) {
                            Some("text") => {
                                if let Some(text) = part.get("text").and_then(|v| v.as_str())
                                    && !text.is_empty()
                                {
                                    push_history_chunk(&mut messages, AssistantRole::Assistant, text);
                                }
                            }
                            Some("tool") => {
                                let title = part
                                    .get("title")
                                    .and_then(|v| v.as_str())
                                    .filter(|t| !t.trim().is_empty())
                                    .or_else(|| {
                                        part.get("name")
                                            .and_then(|v| v.as_str())
                                            .filter(|t| !t.trim().is_empty())
                                    })
                                    .unwrap_or("未命名工具");
                                let failed = part
                                    .pointer("/state/status")
                                    .and_then(|v| v.as_str())
                                    == Some("failed");
                                messages.push(AssistantMessage {
                                    role: AssistantRole::Tool,
                                    text: if failed {
                                        format!("工具失败：{title}")
                                    } else {
                                        format!("调用工具：{title}")
                                    },
                                });
                            }
                            _ => {}
                        }
                    }
                } else if let Some(text) = msg.get("text").and_then(|v| v.as_str())
                    && !text.is_empty()
                {
                    push_history_chunk(&mut messages, AssistantRole::Assistant, text);
                }
            }
            _ => {}
        }
    }
    Ok(messages)
}

fn load_session_job(
    bin: PathBuf,
    cwd: PathBuf,
    wanted_session: String,
    tx: Sender<AssistantEvent>,
    wake: Option<Waker>,
) {
    let emit = |ev: AssistantEvent| {
        let _ = tx.send(ev);
        if let Some(wake) = &wake {
            wake();
        }
    };
    let result = (|| -> Result<(), String> {
        // 直接从 OpenCode 的会话存储导出，而不是走 ACP session/load：
        // 大数据库下 ACP 会初始化整套会话运行时再回放，耗时可达数秒到十余秒；
        // export 只读取该会话数据，通常亚秒级返回。
        let value = run_opencode_json(
            &bin,
            &cwd,
            &["session", "export", wanted_session.as_str()],
        )?;
        let messages = parse_exported_messages(&value)?;
        let model = export_session_model(&value);
        emit(AssistantEvent::HistoryLoaded {
            session_id: wanted_session,
            messages,
            model,
        });
        Ok(())
    })();
    if let Err(err) = result {
        emit(AssistantEvent::Error(err));
    }
}

fn extract_model(value: &Value) -> Option<String> {
    let option_model = |opt: &Value| -> Option<String> {
        let id = opt
            .get("id")
            .or_else(|| opt.get("configId"))
            .and_then(|v| v.as_str())?;
        if id != "model" {
            return None;
        }
        for key in ["currentValue", "selectedValue", "value", "defaultValue"] {
            if let Some(s) = opt.get(key).and_then(|v| v.as_str())
                && !s.trim().is_empty()
            {
                return Some(s.to_string());
            }
        }
        None
    };
    if let Some(arr) = value.get("configOptions").and_then(|v| v.as_array()) {
        for opt in arr {
            if let Some(m) = option_model(opt) {
                return Some(m);
            }
        }
    }
    if let Some(m) = option_model(value) {
        return Some(m);
    }
    for key in ["model", "currentModel"] {
        if let Some(s) = value.get(key).and_then(|v| v.as_str())
            && !s.trim().is_empty()
        {
            return Some(s.to_string());
        }
    }
    None
}

/// 读取 OpenCode 全局默认模型（仅用于会话尚未上报模型时的展示回退）。
pub fn opencode_default_model() -> Option<String> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let dir = PathBuf::from(home).join(".config").join("opencode");
    for name in ["opencode.jsonc", "opencode.json"] {
        let Ok(text) = std::fs::read_to_string(dir.join(name)) else {
            continue;
        };
        let Ok(cfg) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        match cfg.get("model") {
            Some(Value::String(s)) if !s.trim().is_empty() => return Some(s.clone()),
            Some(Value::Object(o)) => {
                let provider = o
                    .get("providerID")
                    .and_then(|v| v.as_str())
                    .or_else(|| o.get("provider").and_then(|v| v.as_str()));
                let model = o.get("model").and_then(|v| v.as_str());
                if let (Some(p), Some(m)) = (provider, model) {
                    let variant = o.get("variant").and_then(|v| v.as_str());
                    return Some(match variant {
                        Some(v) => format!("{p}/{m}#{v}"),
                        None => format!("{p}/{m}"),
                    });
                }
            }
            _ => {}
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssistantSuggestion {
    pub label: String,
    pub prompt: String,
}

/// 根据 AppDock 当前真实状态生成「猜你想问」（最多 4 条，去重、按优先级排序）。
#[allow(clippy::too_many_arguments)]
pub fn guess_suggestions(
    running: usize,
    first_error: Option<&str>,
    dock_pinned: usize,
    desktop_apps: usize,
    folders: usize,
    scanning: bool,
    has_software: bool,
) -> Vec<AssistantSuggestion> {
    let mut out: Vec<AssistantSuggestion> = Vec::new();
    fn push_suggestion(out: &mut Vec<AssistantSuggestion>, label: String, prompt: String) {
        if out.len() < 4 && !out.iter().any(|s| s.label == label) {
            out.push(AssistantSuggestion { label, prompt });
        }
    }
    if let Some(err) = first_error {
        let short: String = err.chars().take(16).collect();
        push_suggestion(&mut out, 
            format!("解释错误：{short}"),
            format!("请查看 AppDock 最近的错误「{err}」，解释原因并给出处理建议。"),
        );
    }
    if running > 0 {
        push_suggestion(&mut out, 
            format!("{running} 个软件正在运行"),
            "请查看 AppDock 正在运行的软件，并总结它们当前的状态。".into(),
        );
    }
    if dock_pinned == 0 && desktop_apps > 0 {
        push_suggestion(&mut out, 
            "Dock 还是空的".into(),
            "请查看我当前的软件情况与控制台布局，建议把哪些软件移到 Dock。".into(),
        );
    }
    if folders > 0 {
        push_suggestion(&mut out, 
            format!("整理 {folders} 个文件夹"),
            "请查看控制台桌面上的文件夹和应用分布，给出更清晰的整理建议（先只给建议，不要修改）。".into(),
        );
    } else if desktop_apps > 0 {
        push_suggestion(&mut out, 
            "评估启动台布局".into(),
            "请查看当前控制台桌面布局，告诉我如何整理得更顺手（先只给建议，不要修改）。".into(),
        );
    }
    if !has_software && !scanning {
        push_suggestion(&mut out, 
            "扫描本机软件".into(),
            "请触发 AppDock 扫描本机软件，完成后告诉我结果。".into(),
        );
    }
    for (label, prompt) in [
        ("查看整体概况", "请查看 AppDock 整体概况，并告诉我最值得关注的事情。"),
        ("查看控制台布局", "请查看 AppDock 控制台桌面布局，并告诉我如何整理。"),
        (
            "列出常用软件",
            "请列出 AppDock 中最近使用的软件，并告诉我哪些不在桌面上。",
        ),
        ("查看已安装软件", "请列出 AppDock 中已安装的软件及分类分布。"),
    ] {
        push_suggestion(&mut out, label.into(), prompt.into());
    }
    out.truncate(4);
    out
}

/// 从当前 AppState 收集状态并生成猜你想问。
pub fn suggestions_for_state(s: &crate::AppState) -> Vec<AssistantSuggestion> {
    use crate::activity::ActivityLevel;
    use crate::console::DeskItemKind;
    let first_error = s
        .activity
        .messages
        .iter()
        .rev()
        .find(|m| matches!(m.level, ActivityLevel::Error | ActivityLevel::Warning))
        .map(|m| m.title.clone());
    let (desktop_apps, folders) =
        s.console
            .items
            .iter()
            .fold((0usize, 0usize), |(apps, folders), item| match item.kind {
                DeskItemKind::App { .. } => (apps + 1, folders),
                DeskItemKind::Folder { .. } => (apps, folders + 1),
                _ => (apps, folders),
            });
    let pinned = s
        .console
        .pinned_apps
        .iter()
        .filter(|id| s.dock.app(id).is_some())
        .count();
    guess_suggestions(
        s.dock.running_count(),
        first_error.as_deref(),
        pinned,
        desktop_apps,
        folders,
        s.dock.scanning,
        !s.dock.items.is_empty(),
    )
}

pub fn binary_status_label() -> String {
    match find_opencode_bin() {
        Some(path) => format!("OpenCode CLI：{}", path.display()),
        None => "未找到 OpenCode CLI；请安装 OpenCode 或设置环境变量 APPDOCK_OPENCODE_BIN".into(),
    }
}
