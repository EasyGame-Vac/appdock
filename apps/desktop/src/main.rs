//! AppDock Desktop：Rune 原生客户端（真实读取本机软件，更新通过 winget）。
//!
//! 运行：`cargo run -p appdock-desktop`
//! 无头快照：`cargo run -p appdock-desktop -- --scene home --snap target/home.png`

#![forbid(unsafe_code)]

use appdock_core::{ToastIcon, ToastKind};
use appdock_ui::{AppState, Page, update as app_update};
use rune::{App, AppSpec, Key, KeyEvent, Tx};

fn poll(s: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let mut changed = s.dock.tick(now);
    changed |= s.sync_console_desktop();
    changed |= s.poll_updater(tx);
    changed |= s.prune_navigation();
    changed |= s.poll_console();
    changed |= s.poll_devctl(now);
    changed |= s.poll_plugins(now);
    changed |= s.poll_market();
    if s.music_is_playing() {
        tx.wake_after(std::time::Duration::from_millis(200));
    }
    if let Some(wait) = s.dock.next_wake_in() {
        tx.wake_after(std::time::Duration::from_secs_f64(wait.clamp(0.0, 60.0)));
    }
    if let Some(wait) = s.devctl_next_wake(now) {
        tx.wake_after(std::time::Duration::from_secs_f64(wait.clamp(0.0, 60.0)));
    }
    if let Some(wait) = s.plugins_next_wake(now) {
        tx.wake_after(std::time::Duration::from_secs_f64(wait.clamp(0.0, 60.0)));
    }
    if s.update.is_busy() {
        tx.wake_after(std::time::Duration::from_millis(120));
    }
    changed
}

fn setup(s: &mut AppState, waker: rune::Waker) {
    s.dock.set_waker(waker.clone());
    s.set_waker(waker.clone());
    if !rune::is_headless() {
        s.start_updater(waker);
    }
    s.dock.start_initial_scan();
}

fn app_on_quit(s: &mut AppState, _tx: &mut Tx) {
    s.on_app_quit();
}

fn version_banner() -> String {
    format!(
        "{} {} ({})",
        app_update::APP_SLUG,
        app_update::CURRENT_VERSION,
        app_update::BUILD_CHANNEL
    )
}

fn handle_version_flag() -> bool {
    if std::env::args_os()
        .skip(1)
        .any(|arg| arg.to_str() == Some("--version"))
    {
        println!("{}", version_banner());
        return true;
    }
    false
}

/// 处理安装器叠加层启动（双击 setup.exe）、`--install-windows`、`--uninstall` 与
/// `--apply-update` 更新助手调用；正常启动时立即返回。必须在创建窗口与线程之前执行。
#[cfg(windows)]
fn windows_update_hooks() {
    use rune_update::windows::supervisor::SupervisorConfig;

    rune_update::windows::run_if_asked_with(|| SupervisorConfig {
        product: Some(app_update::product_spec()),
        ..Default::default()
    });
    rune_update::win_install::run_if_asked_with_product(
        || Some(app_update::product_spec()),
        || Some(appdock_ui::config_dir()),
    );
}

#[cfg(not(windows))]
fn windows_update_hooks() {}

fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.is_command('k') {
        s.settings_open = false;
        s.nav_menu_open = false;
        s.dock.close_drawer();
        s.close_detail();
        s.go_page(Page::Library);
        tx.focus("search", true);
        return true;
    }
    if matches!(ev.key, Key::Escape) {
        if s.nav_menu_open {
            s.nav_menu_open = false;
            return true;
        }
        if s.market.open {
            s.close_plugin_market(tx);
            return true;
        }
        if s.detail_modal.is_some() {
            s.close_detail_modal(tx);
            return true;
        }
        if s.devctl.logs.is_some() {
            s.devctl.close_logs();
            return true;
        }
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
        if s.console_escape(tx) {
            return true;
        }
        if s.detail_app.is_some() {
            s.close_detail();
            return true;
        }
    }
    if matches!(ev.key, Key::Left | Key::Right)
        && s.page == Page::Console
        && s.detail_app.is_none()
        && s.detail_modal.is_none()
        && !s.settings_open
        && !s.dock.drawer_open
        && !s.console.picker_open
        && s.console.folder_panel.is_none()
        && s.console.rename_folder.is_none()
        && s.console.app_menu.is_none()
        && s.console.drag.is_none()
        && s.console.resize.is_none()
    {
        let pages = s.console.page_count().max(1);
        let target = if matches!(ev.key, Key::Right) {
            (s.console.page + 1).min(pages - 1)
        } else {
            s.console.page.saturating_sub(1)
        };
        s.console.page = target;
        let width = s.console.root_rect[2].max(360.0);
        tx.scroll_to_x("console-pager", target as f32 * width);
        return true;
    }
    false
}

/* ---------------- 无头验证用的场景（仅 `--scene` 调试使用） ---------------- */

fn prime_console(s: &mut AppState) {
    s.dock.prime_blocking();
    let _ = s.sync_console_desktop();
    s.devctl.prime_blocking(0.0);
    s.prime_plugins_blocking(0.0);
    s.page = Page::Console;
}

fn scene_plugin(s: &mut AppState) {
    prime_console(s);
    if let Some((plugin_id, widget_id)) = s.plugins.first_widget() {
        s.console_add_plugin_widget(&plugin_id, &widget_id);
        s.prime_plugins_blocking(0.0);
    }
}

fn scene_plugin_page(s: &mut AppState) {
    prime_console(s);
    if let Some((plugin_id, page_id)) = s.plugins.first_page() {
        s.open_plugin_page(&plugin_id, &page_id);
        s.prime_plugins_blocking(0.0);
    }
}

fn scene_plugin_market(s: &mut AppState) {
    prime_console(s);
    s.plugin_market_open(appdock_ui::plugin_market::MarketTab::Discover);
    s.market.prime_index_blocking();
}

fn scene_plugin_github(s: &mut AppState) {
    prime_console(s);
    s.plugin_market_open(appdock_ui::plugin_market::MarketTab::GitHub);
}

fn add_demo_apps(s: &mut AppState, count: usize) {
    let ids: Vec<String> = s
        .dock
        .items
        .iter()
        .filter(|a| a.name != "Microsoft Edge")
        .take(count)
        .map(|a| a.id.clone())
        .collect();
    for id in ids {
        let _ = s.console.restore_app(&id);
    }
}

fn scene_home(s: &mut AppState) {
    prime_console(s);
}

fn scene_console(s: &mut AppState) {
    prime_console(s);
}

fn scene_console_apps(s: &mut AppState) {
    prime_console(s);
    add_demo_apps(s, 10);
}

fn scene_console_edit(s: &mut AppState) {
    prime_console(s);
    add_demo_apps(s, 10);
    s.console_edit_enter();
}

fn scene_console_picker(s: &mut AppState) {
    prime_console(s);
    s.console_open_picker();
}

fn scene_console_menu(s: &mut AppState) {
    prime_console(s);
    add_demo_apps(s, 6);
    if let Some(item) = s
        .console
        .items
        .iter()
        .find(|i| matches!(i.kind, appdock_ui::console::DeskItemKind::App { .. }))
        .cloned()
        && let appdock_ui::console::DeskItemKind::App { app_id } = item.kind
    {
        s.console_open_app_menu(item.id, &app_id);
    }
}

fn scene_console_folder(s: &mut AppState) {
    prime_console(s);
    add_demo_apps(s, 4);
    let apps: Vec<u64> = s
        .console
        .items
        .iter()
        .filter(|i| matches!(i.kind, appdock_ui::console::DeskItemKind::App { .. }))
        .map(|i| i.id)
        .take(3)
        .collect();
    if apps.len() >= 2 {
        if let Some(fid) = s.console.merge_apps_to_folder(apps[0], apps[1]) {
            let _ = s.console.rename_folder(fid, "工具与应用");
            s.console_open_folder_panel(fid);
        }
    }
}

fn scene_detail_modal(s: &mut AppState) {
    s.dock.prime_blocking();
    let _ = s.sync_console_desktop();
    s.devctl.prime_blocking(0.0);
    s.page = Page::Console;
    let id = s
        .dock
        .items
        .iter()
        .find(|a| s.dock.update_for_app(&a.id).is_some())
        .or_else(|| s.dock.items.iter().find(|a| a.can_launch()))
        .map(|a| a.id.clone());
    if let Some(id) = id {
        s.open_detail_modal(&id);
    }
}

fn scene_library(s: &mut AppState) {
    s.dock.prime_blocking();
    s.page = Page::Library;
}

fn scene_detail(s: &mut AppState) {
    s.dock.prime_blocking();
    s.page = Page::Library;
    let id = s
        .dock
        .items
        .iter()
        .find(|a| s.dock.update_for_app(&a.id).is_some())
        .or_else(|| s.dock.items.iter().find(|a| a.can_launch()))
        .map(|a| a.id.clone());
    if let Some(id) = id {
        s.open_detail(&id);
    }
}

fn scene_picker(s: &mut AppState) {
    prime_console(s);
    s.console_open_picker();
}

fn scene_devlogs(s: &mut AppState) {
    s.dock.prime_blocking();
    s.devctl.prime_blocking(0.0);
    s.page = Page::Console;
    if let Some(project) = s
        .devctl
        .projects
        .iter()
        .find(|p| p.managed)
        .or_else(|| s.devctl.projects.first())
    {
        let name = project.name.clone();
        s.devctl.prime_logs_blocking(&name);
    }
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
    s.page = Page::Library;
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
        s.open_detail(&id);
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
    // 更新器/安装器的预启动开关必须在任何窗口、线程和单实例检查之前处理。
    if handle_version_flag() {
        return;
    }
    windows_update_hooks();
    rune::handoff::Handoff::new().init();

    let headless = rune::is_headless();
    rune::set_app_id(app_update::APP_ID);
    let _ = rune_notify::adopt(&rune_notify::Identity::new(
        app_update::APP_ID,
        app_update::APP_NAME,
    ));
    if !headless && !rune::single_instance(app_update::APP_ID) {
        return;
    }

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
            ("console", scene_console),
            ("console-apps", scene_console_apps),
            ("console-edit", scene_console_edit),
            ("console-picker", scene_console_picker),
            ("console-menu", scene_console_menu),
            ("console-folder", scene_console_folder),
            ("console-modal", scene_detail_modal),
            ("library", scene_library),
            ("detail", scene_detail),
            ("picker", scene_picker),
            ("plugin", scene_plugin),
            ("plugin-page", scene_plugin_page),
            ("plugin-market", scene_plugin_market),
            ("plugin-github", scene_plugin_github),
            ("devlogs", scene_devlogs),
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
    App::new(spec)
        .strict_keys(true)
        .on_quit(app_on_quit)
        .run();
}
