//! AppDock Desktop：Rune 原生客户端（真实读取本机软件，更新通过 winget）。
//!
//! 运行：`cargo run -p appdock-desktop`
//! 无头快照：`cargo run -p appdock-desktop -- --scene home --snap target/home.png`

#![forbid(unsafe_code)]

use appdock_core::{ToastIcon, ToastKind};
use appdock_ui::AppState;
use rune::{App, AppSpec, Key, KeyEvent, Tx};

fn poll(s: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let changed = s.dock.tick(now);
    if let Some(wait) = s.dock.next_wake_in() {
        tx.wake_after(std::time::Duration::from_secs_f64(wait.clamp(0.0, 60.0)));
    }
    changed
}

fn setup(s: &mut AppState, waker: rune::Waker) {
    s.dock.set_waker(waker);
    s.dock.start_initial_scan();
}

fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.is_command('k') {
        tx.focus("search", true);
        return true;
    }
    if matches!(ev.key, Key::Escape) {
        if s.settings_open {
            s.settings_open = false;
            return true;
        }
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

/* ---------------- 无头验证用的场景（仅 `--scene` 调试使用） ---------------- */

fn scene_home(s: &mut AppState) {
    s.dock.prime_blocking();
}

fn scene_update(s: &mut AppState) {
    s.dock.prime_blocking();
    if let Some(id) = s
        .dock
        .update_entries()
        .iter()
        .find_map(|u| u.app_id.clone())
    {
        s.dock.select(&id);
    }
    s.dock.open_drawer();
}

fn scene_drawer(s: &mut AppState) {
    s.dock.prime_blocking();
    s.dock.open_drawer();
}

fn scene_search(s: &mut AppState) {
    s.dock.prime_blocking();
    s.search.replace_text("git");
    s.dock.set_query("git".into());
}

fn scene_uninstall(s: &mut AppState) {
    s.dock.prime_blocking();
    if let Some(id) = s
        .dock
        .items
        .iter()
        .find(|a| a.has_uninstall())
        .map(|a| a.id.clone())
    {
        s.dock.select(&id);
        s.dock.open_modal(&id);
    }
}

fn scene_hero_update(s: &mut AppState) {
    s.dock.prime_blocking();
    let id = s
        .dock
        .items
        .iter()
        .filter(|a| s.dock.update_for_app(&a.id).is_some())
        .max_by_key(|a| a.name.chars().count())
        .map(|a| a.id.clone());
    if let Some(id) = id {
        s.dock.select(&id);
    }
}

fn scene_settings(s: &mut AppState) {
    s.dock.prime_blocking();
    s.settings_open = true;
}

fn scene_toast(s: &mut AppState) {
    s.dock.prime_blocking();
    let n = s.dock.active_count();
    let up = s.dock.updates_count();
    s.dock.push_toast(
        ToastKind::Ok,
        ToastIcon::Check,
        format!("扫描完成：发现 {n} 个已安装软件"),
    );
    s.dock.push_toast(
        ToastKind::Info,
        ToastIcon::Download,
        format!("检查完成：发现 {up} 个可用更新"),
    );
}

fn main() {
    // 窗口标题栏 / 任务栏 / Alt+Tab 图标（Windows 上读取内嵌 PNG）。
    if let Err(e) = rune::set_app_icon(include_bytes!("../../../assets/icon.png").to_vec()) {
        eprintln!("AppDock: 设置应用图标失败：{e}");
    }

    let spec = AppSpec::<AppState> {
        families: (
            "Segoe UI, Microsoft YaHei UI, Microsoft YaHei",
            "Cascadia Mono, Consolas",
        ),
        scenes: &[
            ("home", scene_home),
            ("update", scene_update),
            ("drawer", scene_drawer),
            ("search", scene_search),
            ("uninstall", scene_uninstall),
            ("hero-update", scene_hero_update),
            ("settings", scene_settings),
            ("toast", scene_toast),
        ],
        poll: Some(poll),
        on_key: Some(on_key),
        setup: Some(setup),
        ..AppSpec::new(
            "AppDock — 软件站台",
            (1440.0, 900.0),
            AppState::default,
            appdock_ui::view,
        )
    };
    App::new(spec).strict_keys(true).run();
}
