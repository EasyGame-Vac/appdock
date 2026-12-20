//! AppDock Desktop：Rune 原生客户端（概念演示，示例数据）。
//!
//! 运行：`cargo run -p appdock-desktop`
//! 无头快照：`cargo run -p appdock-desktop -- --scene update --snap target/update.png`

#![forbid(unsafe_code)]

use appdock_core::{ToastIcon, ToastKind};
use appdock_ui::AppState;
use rune::{App, AppSpec, Key, KeyEvent, Tx};

fn poll(s: &mut AppState, now: f64, _tx: &mut Tx) -> bool {
    s.dock.tick(now)
}

fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.is_command('k') {
        tx.focus("search", true);
        return true;
    }
    if matches!(ev.key, Key::Escape) {
        if s.dock.modal_app.is_some() {
            s.dock.close_modal();
            return true;
        }
        if s.dock.drawer_open {
            s.dock.close_drawer();
            return true;
        }
    }
    false
}

/* ---------------- 无头验证用的场景 ---------------- */

fn scene_update(s: &mut AppState) {
    s.dock.select("vscode");
}

fn scene_updating(s: &mut AppState) {
    s.dock.select("vscode");
    if let Some(app) = s.dock.app_mut("vscode") {
        app.progress = Some(58.0);
    }
}

fn scene_running(s: &mut AppState) {
    s.dock.select("steam");
    if !s.dock.running.contains(&"steam") {
        s.dock.running.push("steam");
    }
    if let Some(app) = s.dock.app_mut("steam") {
        app.last_used = "刚刚".into();
    }
}

fn scene_drawer(s: &mut AppState) {
    s.dock.open_drawer();
}

fn scene_all_updated(s: &mut AppState) {
    for id in ["netease", "vscode", "docker", "blender", "chrome"] {
        if let Some(app) = s.dock.app_mut(id) {
            app.version = app.latest.clone();
            app.has_update = false;
            app.progress = None;
        }
    }
    s.dock.updated_log = vec![
        appdock_core::UpdatedEntry {
            id: "chrome",
            name: "Google Chrome",
            latest: "142.0.7444.60".into(),
        },
        appdock_core::UpdatedEntry {
            id: "blender",
            name: "Blender",
            latest: "5.0.0".into(),
        },
        appdock_core::UpdatedEntry {
            id: "docker",
            name: "Docker Desktop",
            latest: "4.46.0".into(),
        },
        appdock_core::UpdatedEntry {
            id: "vscode",
            name: "Visual Studio Code",
            latest: "1.108.0".into(),
        },
        appdock_core::UpdatedEntry {
            id: "netease",
            name: "网易云音乐",
            latest: "3.2.0".into(),
        },
    ];
    s.dock.open_drawer();
}

fn scene_uninstall(s: &mut AppState) {
    s.dock.open_modal("steam");
}

fn scene_search(s: &mut AppState) {
    s.search.replace_text("docker");
    s.dock.set_query("docker".into());
}

fn scene_toast(s: &mut AppState) {
    s.dock.push_toast(
        ToastKind::Ok,
        ToastIcon::Check,
        "Visual Studio Code 已更新至 v1.108.0",
    );
    s.dock
        .push_toast(ToastKind::Info, ToastIcon::Download, "开始更新 5 个应用");
}

fn main() {
    let spec = AppSpec::<AppState> {
        families: (
            "Segoe UI, Microsoft YaHei UI, Microsoft YaHei",
            "Cascadia Mono, Consolas",
        ),
        scenes: &[
            ("update", scene_update),
            ("updating", scene_updating),
            ("running", scene_running),
            ("drawer", scene_drawer),
            ("all-updated", scene_all_updated),
            ("uninstall", scene_uninstall),
            ("search", scene_search),
            ("toast", scene_toast),
        ],
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new(
            "AppDock — 软件站台",
            (1440.0, 900.0),
            AppState::default,
            appdock_ui::view,
        )
    };
    App::new(spec).strict_keys(true).run();
}
