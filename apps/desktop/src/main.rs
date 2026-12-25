//! AppDock Desktop：Rune 原生客户端（真实读取本机软件，更新通过 winget）。
//!
//! 运行：`cargo run -p appdock-desktop`
//! 无头快照：`cargo run -p appdock-desktop -- --scene home --snap target/home.png`

#![forbid(unsafe_code)]
#![cfg_attr(windows, windows_subsystem = "windows")]

use appdock_core::{ToastIcon, ToastKind};
use appdock_ui::{AppState, Page, update as app_update};
use rune::{
    App, AppHandle, AppSpec, Key, KeyEvent, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx,
};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

static LAST_WINDOW_LEVEL_CHECK: AtomicU64 = AtomicU64::new(u64::MAX);
static LAST_WINDOW_MODE: AtomicU8 = AtomicU8::new(u8::MAX);
static WAS_BIG_PICTURE: AtomicBool = AtomicBool::new(false);

const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icon.png");
const APP_ICON_DEV_PNG: &[u8] = include_bytes!("../../../assets/icon-dev.png");

/// 发布版使用原始图标，开发版使用带 DEV 角标的图标（任务栏 / 托盘 / 窗口）。
fn app_icon_png() -> &'static [u8] {
    if appdock_core::profile::is_dev() {
        APP_ICON_DEV_PNG
    } else {
        APP_ICON_PNG
    }
}

fn poll(s: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    let mut changed = s.dock.tick(now);
    if !rune::is_headless() {
        changed |= s.sync_scan_cache();
        // Apply the configured window mode (Normal / ToolWindow / DesktopBottom) and always
        // keep normal-mode windows out of a stale WS_EX_TOPMOST state.
        let big_picture = s.big_picture;
        let was_big_picture = WAS_BIG_PICTURE.swap(big_picture, Ordering::Relaxed);
        let window_mode = s.prefs.window_mode;
        let mode_code = window_mode.code();
        let mode_changed = LAST_WINDOW_MODE.swap(mode_code, Ordering::Relaxed) != mode_code;
        let slot = (now.max(0.0) * 4.0) as u64;
        let due = LAST_WINDOW_LEVEL_CHECK.swap(slot, Ordering::Relaxed) != slot;
        if !big_picture && (was_big_picture || mode_changed || due) {
            let _ = appdock_icons::apply_own_window_mode(
                window_mode.hide_from_taskbar(),
                window_mode.bottom_most(),
                mode_changed && window_mode.bottom_most(),
            );
        }
    }
    changed |= s.sync_console_desktop();
    changed |= s.poll_updater(tx);
    changed |= s.poll_host_activity();
    changed |= s.prune_navigation();
    changed |= s.poll_console(tx);
    changed |= s.poll_console_drag_edge(tx);
    changed |= s.poll_ai();
    changed |= s.poll_assistant();
    if s.assistant.busy {
        tx.wake_after(std::time::Duration::from_millis(120));
    }
    if s.console.undo.is_some() {
        tx.wake_after(std::time::Duration::from_millis(200));
    }
    if s.console_drop_feedback_pending() {
        tx.wake_after(std::time::Duration::from_millis(16));
    }
    changed |= s.poll_media_session();
    changed |= s.poll_devctl(now);
    changed |= s.poll_plugins(now);
    changed |= s.poll_market();
    if s.music_is_playing() {
        // ~30 fps 刷新进度条与时间文本，避免 200ms 一档的跳步
        tx.wake_after(std::time::Duration::from_millis(33));
    }
    if let Some(wait) = s.dock.next_wake_in() {
        tx.wake_after(std::time::Duration::from_secs_f64(wait.clamp(0.0, 60.0)));
    }
    if let Some(wait) = s.devctl_next_wake(now) {
        tx.wake_after(std::time::Duration::from_secs_f64(wait.clamp(0.0, 60.0)));
    }
    if let Some(wait) = s.media_session_next_wake() {
        tx.wake_after(wait);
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
        s.start_plugin_preinstall();
        s.prefetch_plugin_pages(0.0);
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
        appdock_core::profile::channel_label()
    )
}

fn window_title() -> String {
    let base = appdock_i18n::tr("AppDock — 软件站台");
    if appdock_core::profile::is_dev() {
        format!("{base} · Dev")
    } else {
        base
    }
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

    // 开发版不接入发布版的安装器/更新助手（--apply-update / --install-windows），
    // 避免开发构建被当成 stable 产品替换或写入发布版目录。
    if appdock_core::profile::is_dev() {
        return;
    }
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
    if matches!(ev.key, Key::Function(11)) || (ev.is_command('b') && ev.mods.shift) {
        s.toggle_big_picture(tx);
        return true;
    }
    if matches!(ev.key, Key::Function(12)) && appdock_core::profile::is_dev() {
        if s.debug_open {
            s.close_debug_panel();
        } else {
            s.open_debug_panel();
        }
        return true;
    }
    if ev.is_command('k') {
        s.settings_open = false;
        s.settings_language_open = false;
        s.nav_menu_open = false;
        s.console.desktop_menu = None;
        s.console.background_open = false;
        s.console.picker_open = false;
        s.dock.close_drawer();
        s.close_detail();
        s.open_library_page();
        tx.focus("search", true);
        return true;
    }
    if matches!(ev.key, Key::Escape) {
        if s.ai_confirm.is_some() {
            s.ai_cancel_confirm();
            return true;
        }
        if s.assistant.open {
            s.assistant_close();
            return true;
        }
        if s.nav_menu_open {
            s.nav_menu_open = false;
            return true;
        }
        if s.plugin_menu_open.is_some() {
            s.plugin_menu_open = None;
            return true;
        }
        if s.activity_open {
            s.close_activity();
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
            if s.settings_language_open {
                s.settings_language_open = false;
                return true;
            }
            s.settings_open = false;
            return true;
        }
        if s.debug_open {
            s.close_debug_panel();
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
        if s.big_picture {
            s.exit_big_picture(tx);
            return true;
        }
    }
    if s.ai_confirm.is_some() {
        return false;
    }
    if matches!(ev.key, Key::Left | Key::Right)
        && s.page == Page::Console
        && s.detail_app.is_none()
        && s.detail_modal.is_none()
        && !s.settings_open
        && !s.debug_open
        && !s.dock.drawer_open
        && !s.console.picker_open
        && !s.console.background_open
        && s.console.folder_panel.is_none()
        && s.console.rename_folder.is_none()
        && s.console.app_menu.is_none()
        && s.console.desktop_menu.is_none()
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

fn scene_plugin_locales(s: &mut AppState) {
    prime_console(s);
    s.plugin_market_open(appdock_ui::plugin_market::MarketTab::LocalePacks);
    s.market.prime_index_blocking();
}

fn scene_plugin_github(s: &mut AppState) {
    prime_console(s);
    s.plugin_market_open(appdock_ui::plugin_market::MarketTab::GitHub);
}

fn scene_plugin_explore(s: &mut AppState) {
    prime_console(s);
    s.plugin_market_open(appdock_ui::plugin_market::MarketTab::Explore);
    s.market.prime_explore_blocking();
}

fn scene_plugin_multi(s: &mut AppState) {
    prime_console(s);
    s.plugin_market_open(appdock_ui::plugin_market::MarketTab::GitHub);
    if let Ok(source) =
        appdock_core::github::GitHubSource::parse("EasyGame-Vac/appdock-plugins")
    {
        s.market.prime_repo_blocking(source);
    }
}

fn scene_big_picture(s: &mut AppState) {
    prime_console(s);
    s.big_picture = true;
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
    s.open_library_page();
}

fn scene_detail(s: &mut AppState) {
    s.dock.prime_blocking();
    s.open_library_page();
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
    s.open_update_center();
}

fn scene_drawer(s: &mut AppState) {
    s.dock.prime_blocking();
    s.open_update_center();
}

fn scene_search(s: &mut AppState) {
    s.dock.prime_blocking();
    s.open_library_page();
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

fn scene_settings_language(s: &mut AppState) {
    s.dock.prime_blocking();
    s.settings_open = true;
    s.settings_language_open = true;
}

fn scene_activity(s: &mut AppState) {
    use appdock_ui::activity::{
        ActivityAction, ActivityActionKind, ActivityLevel, ActivityMessage, ActivitySource,
        ActivityTab, ActivityTask, TaskStatus,
    };
    s.dock.prime_blocking();
    let now = appdock_ui::activity::now_secs();
    s.activity.messages = vec![
        ActivityMessage {
            id: "scene-msg-1".into(),
            source: ActivitySource::host("软件扫描"),
            key: None,
            level: ActivityLevel::Error,
            title: "软件扫描失败".into(),
            body: "winget 查询超时，请稍后在控制台重新扫描。".into(),
            created_at: now - 70.0,
            updated_at: now - 45.0,
            read: false,
            actions: vec![ActivityAction::new(
                "打开控制台",
                ActivityActionKind::OpenConsole,
            )],
        },
        ActivityMessage {
            id: "scene-msg-2".into(),
            source: ActivitySource::host("更新中心"),
            key: None,
            level: ActivityLevel::Success,
            title: "检查软件更新完成".into(),
            body: "发现 2 个可用更新，可前往更新中心处理。".into(),
            created_at: now - 300.0,
            updated_at: now - 180.0,
            read: false,
            actions: vec![ActivityAction::new(
                "打开更新中心",
                ActivityActionKind::OpenUpdateCenter,
            )],
        },
        ActivityMessage {
            id: "scene-msg-3".into(),
            source: ActivitySource::plugin("git.projects", "Git 项目管理", false),
            key: None,
            level: ActivityLevel::Info,
            title: "已同步远程仓库状态".into(),
            body: "3 个仓库有新提交，点击动作可执行插件操作。".into(),
            created_at: now - 900.0,
            updated_at: now - 720.0,
            read: true,
            actions: vec![],
        },
    ];
    s.activity.tasks = vec![
        ActivityTask {
            id: "scene-task-1".into(),
            source: ActivitySource::plugin("git.projects", "Git 项目管理", false),
            key: None,
            title: "拉取远程更新".into(),
            subtitle: "演示插件流式任务：进度、日志与取消".into(),
            status: TaskStatus::Running,
            status_text: "正在拉取 origin/main…".into(),
            progress: Some(0.62),
            logs: vec!["fetch origin".into(), "压缩对象中 45%…".into()],
            created_at: now - 38.0,
            updated_at: now - 2.0,
            finished_at: None,
            cancelable: true,
            actions: vec![],
        },
        ActivityTask {
            id: "scene-task-2".into(),
            source: ActivitySource::host("更新中心"),
            key: None,
            title: "更新软件".into(),
            subtitle: "Google Chrome".into(),
            status: TaskStatus::Succeeded,
            status_text: "已更新 1 个软件".into(),
            progress: None,
            logs: vec!["已更新 Google Chrome 130.0".into()],
            created_at: now - 900.0,
            updated_at: now - 820.0,
            finished_at: Some(now - 820.0),
            cancelable: false,
            actions: vec![],
        },
        ActivityTask {
            id: "scene-task-3".into(),
            source: ActivitySource::host("软件扫描"),
            key: None,
            title: "扫描本机软件".into(),
            subtitle: "正在读取已安装软件…".into(),
            status: TaskStatus::Failed("winget 执行超时".into()),
            status_text: "扫描失败：winget 执行超时".into(),
            progress: None,
            logs: vec!["错误：winget 执行超时".into()],
            created_at: now - 3600.0,
            updated_at: now - 3560.0,
            finished_at: Some(now - 3560.0),
            cancelable: false,
            actions: vec![],
        },
    ];
    s.open_activity(ActivityTab::Messages);
}

fn scene_activity_tasks(s: &mut AppState) {
    scene_activity(s);
    s.open_activity(appdock_ui::activity::ActivityTab::Tasks);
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

/// 录制用调试场景（仅开发版 Debug 构建；无头录制宣传素材时使用）。
///
/// 这里只登记「下一帧 console 布局完成后构建确定性乱序桌面」；真正初始化在
/// `components::console::mod::maybe_init_console_tidy_scene`（`on_layout` 回调，
/// 此时真实窗口尺寸已写入 `console.root_rect`）。6 张「系统功能」卡（无隐私、
/// 不依赖本机软件）由 `debug_play_layout_tidy()` 播放一次真实整理动画
/// （真实 TIDY_* 节奏、真实小坞头像帧与气泡），不挂调试撤销条、不改偏好，
/// 全部状态只在内存里，不写 console.ini。
fn scene_console_tidy(s: &mut AppState) {
    prime_console(s);
    if !appdock_core::profile::is_dev() {
        return;
    }
    appdock_ui::queue_console_tidy_scene();
}

fn tray_menu() -> Vec<TrayItem> {
    vec![
        TrayItem::action("toggle-window", appdock_i18n::tr("显示/隐藏窗口")),
        TrayItem::Separator,
        TrayItem::action("quit", appdock_i18n::tr("退出 AppDock")),
    ]
}

fn toggle_main_window(app: &AppHandle<AppState>, token: Option<String>) {
    if app.is_visible() && app.is_minimized() != Some(true) {
        app.hide();
    } else if let Some(token) = token {
        app.activate(token);
    } else {
        app.open();
    }
}

fn setup_tray(app: AppHandle<AppState>) -> Option<Tray> {
    let png = app_icon_png();
    let icon = match (
        TrayIcon::from_png_resized(png, 32),
        TrayIcon::from_png_resized(png, 16),
    ) {
        (Ok(icon32), Ok(icon16)) => icon32.with_representation(icon16),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("AppDock: 解码托盘图标失败：{e}");
            return None;
        }
    };
    let app_name = appdock_core::profile::app_name();
    let tooltip = appdock_i18n::tr("AppDock — 左键显示/隐藏窗口，右键打开菜单")
        .replacen("AppDock", app_name, 1);
    let spec = TraySpec::new(
        appdock_core::profile::app_id(),
        app_name,
        icon,
    )
    .tooltip(tooltip)
    .menu(tray_menu());
    match Tray::new(spec, move |event| match event {
        TrayEvent::Activate { token } => toggle_main_window(&app, token),
        TrayEvent::Menu(id) => match id.as_str() {
            "toggle-window" => toggle_main_window(&app, None),
            "quit" => app.quit(),
            _ => {}
        },
        _ => {}
    }) {
        Ok(tray) => Some(tray),
        Err(e) => {
            eprintln!("AppDock: 创建托盘图标失败：{e}");
            None
        }
    }
}

fn main() {
    // 更新器/安装器的预启动开关必须在任何窗口、线程和单实例检查之前处理。
    if handle_version_flag() {
        return;
    }
    windows_update_hooks();
    rune::handoff::Handoff::new().init();
    appdock_ui::init_i18n();

    let headless = rune::is_headless();
    let app_id = appdock_core::profile::app_id();
    let app_name = appdock_core::profile::app_name();
    rune::set_app_id(app_id);
    let _ = rune_notify::adopt(&rune_notify::Identity::new(app_id, app_name));
    if !headless && !rune::single_instance(app_id) {
        return;
    }

    // 窗口标题栏 / 任务栏 / Alt+Tab 图标（Windows 上读取内嵌 PNG；开发版带 DEV 角标）。
    if let Err(e) = rune::set_app_icon(app_icon_png().to_vec()) {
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
            // 录制用：确定性“乱 → 整”桌面 + 真实整理动画（仅开发版；见 scene_console_tidy 注释）。
            ("console-tidy", scene_console_tidy),
            ("console-modal", scene_detail_modal),
            ("library", scene_library),
            ("detail", scene_detail),
            ("picker", scene_picker),
            ("plugin", scene_plugin),
            ("plugin-page", scene_plugin_page),
            ("plugin-market", scene_plugin_market),
            ("plugin-locales", scene_plugin_locales),
            ("plugin-github", scene_plugin_github),
            ("plugin-explore", scene_plugin_explore),
            ("plugin-multi", scene_plugin_multi),
            ("big-picture", scene_big_picture),
            ("devlogs", scene_devlogs),
            ("update", scene_update),
            ("drawer", scene_drawer),
            ("search", scene_search),
            ("uninstall", scene_uninstall),
            ("hero-update", scene_hero_update),
            ("settings", scene_settings),
            ("settings-language", scene_settings_language),
            ("activity", scene_activity),
            ("activity-tasks", scene_activity_tasks),
            ("toast", scene_toast),
        ],
        poll: Some(poll),
        on_key: Some(on_key),
        setup: Some(setup),
        ..AppSpec::new(
            window_title(),
            (1440.0, 900.0),
            AppState::default,
            appdock_ui::view,
        )
    };
    let app = App::new(spec)
        .strict_keys(true)
        .keep_running()
        .titlebar(rune::Titlebar::new(
            appdock_ui::components::topbar::TOPBAR_HEIGHT,
        ));
    let tray = if headless {
        None
    } else {
        setup_tray(app.handle())
    };
    app.on_quit(app_on_quit).run();
    drop(tray);
}
