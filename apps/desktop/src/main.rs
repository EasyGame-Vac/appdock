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
use std::sync::{Mutex, OnceLock};

static TELEMETRY: OnceLock<Mutex<appdock_core::TelemetryStore>> = OnceLock::new();
fn telemetry_endpoint() -> Option<String> {
    std::env::var("APPDOCK_TELEMETRY_ENDPOINT").ok().filter(|value| value.starts_with("https://"))
}

fn telemetry_event(event_type: &str, properties: serde_json::Value) {
    let prefs = appdock_ui::Preferences::load();
    let store = TELEMETRY.get_or_init(|| {
        Mutex::new(appdock_core::TelemetryStore::open(appdock_core::profile::roaming_data_dir()).expect("open telemetry store"))
    });
    let Ok(mut store) = store.lock() else { return; };
    if store.set_enabled(prefs.telemetry_enabled).is_err() { return; }
    if !prefs.telemetry_enabled { return; }
    let _ = store.enqueue(appdock_core::TelemetryEvent {
        event_type: event_type.to_string(),
        occurred_at: chrono::Utc::now().to_rfc3339(),
        properties,
    });
}

fn telemetry_installation() {
    let prefs = appdock_ui::Preferences::load();
    let store = TELEMETRY.get_or_init(|| {
        Mutex::new(appdock_core::TelemetryStore::open(appdock_core::profile::roaming_data_dir()).expect("open telemetry store"))
    });
    let Ok(mut store) = store.lock() else { return; };
    if !prefs.telemetry_enabled { let _ = store.set_enabled(false); return; }
    let _ = store.record_installation(appdock_core::TelemetryEvent {
        event_type: "installation.completed".into(),
        occurred_at: chrono::Utc::now().to_rfc3339(),
        properties: serde_json::json!({"install_source":"direct"}),
    });
}

fn telemetry_flush() {
    let prefs = appdock_ui::Preferences::load();
    let Some(store) = TELEMETRY.get() else { return; };
    let Ok(mut store) = store.lock() else { return; };
    if !prefs.telemetry_enabled { let _ = store.set_enabled(false); return; }
    let Some(endpoint) = telemetry_endpoint() else { return; };
    let _ = store.upload(&endpoint, app_update::CURRENT_VERSION, "windows", "x86_64", chrono::Utc::now().timestamp());
}

static LAST_WINDOW_LEVEL_CHECK: AtomicU64 = AtomicU64::new(u64::MAX);
static EMBEDDED: AtomicBool = AtomicBool::new(false);
static EMBEDDED_SCREEN: OnceLock<((i32,i32),(u32,u32))> = OnceLock::new();
static INITIAL_PAGE: AtomicU64 = AtomicU64::new(0);
static LAST_WINDOW_MODE: AtomicU8 = AtomicU8::new(u8::MAX);
static WAS_BIG_PICTURE: AtomicBool = AtomicBool::new(false);
static RESTORED_SAVED_LAYOUT: AtomicBool = AtomicBool::new(false);
static PENDING_HOST_RESTORE_FRAMES: AtomicU8 = AtomicU8::new(0);
static LAST_UPDATE_TELEMETRY: OnceLock<Mutex<String>> = OnceLock::new();

const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/icon.png");
const APP_ICON_DEV_PNG: &[u8] = include_bytes!("../../../assets/icon-dev.png");

fn poll_update_telemetry(s: &AppState) {
    let status = format!("{:?}", s.update.status);
    let previous = LAST_UPDATE_TELEMETRY.get_or_init(|| Mutex::new(String::new()));
    let Ok(mut previous) = previous.lock() else { return; };
    if *previous == status { return; }
    *previous = status;
    match &s.update.status {
        app_update::AppUpdateStatus::Installed { version } => telemetry_event(
            "update.completed", serde_json::json!({"from_version": app_update::CURRENT_VERSION, "to_version": version})),
        app_update::AppUpdateStatus::Error(message) => telemetry_event(
            "update.failed", serde_json::json!({"error_code": message.chars().take(64).collect::<String>()})),
        _ => {}
    }
}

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
    if !rune::is_headless() {changed |= s.poll_bar_windows(now);}
    let embedded = EMBEDDED.load(Ordering::Relaxed);
    if !embedded {
        // 首次引导结束时把独立小窗恢复为完整主界面窗口，再应用持久化的显示方式。
        if s.onboarding.restore_main_window {
            s.onboarding.restore_main_window = false;
            if !rune::is_headless() {
                tx.resize_window_instant((1440.0, 900.0));
                tx.center_window();
            }
            PENDING_HOST_RESTORE_FRAMES.store(4, Ordering::Relaxed);
            changed = true;
        }
        let pending_frames = PENDING_HOST_RESTORE_FRAMES.load(Ordering::Relaxed);
        if pending_frames > 0 {
            if pending_frames == 1 {
                PENDING_HOST_RESTORE_FRAMES.store(0, Ordering::Relaxed);
                let _ = restored_saved_layout_once(s, tx);
            } else {
                PENDING_HOST_RESTORE_FRAMES.store(pending_frames - 1, Ordering::Relaxed);
                tx.wake_after(std::time::Duration::from_millis(16));
            }
            changed = true;
        }
        changed |= restored_saved_layout_once(s, tx);
        changed |= s.poll_desktop_host(tx, now);
    } else if s.console.root_rect[2] > 0.0 && INITIAL_PAGE.load(Ordering::Relaxed) > 0 {
        let page = INITIAL_PAGE.swap(0, Ordering::Relaxed) as usize - 1;
        s.console_glide_to_page(page.min(s.console.page_count().saturating_sub(1)), tx);
        changed = true;
    }
    if !rune::is_headless() {
        changed |= s.sync_scan_cache();
        // Apply the configured window mode (Normal / ToolWindow / DesktopBottom) and always
        // keep normal-mode windows out of a stale WS_EX_TOPMOST state.
        let big_picture = s.big_picture;
        let was_big_picture = WAS_BIG_PICTURE.swap(big_picture, Ordering::Relaxed);
        let window_mode = s.console.desktop_session.window_mode();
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
    changed |= poll_console_tidy_scene(s, now, tx);
    changed |= s.poll_updater(tx);
    poll_update_telemetry(s);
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
    if EMBEDDED.load(Ordering::Relaxed) {
        s.big_picture = true;
        s.embedded_desktop = true;
    }
    s.dock.set_waker(waker.clone());
    s.set_waker(waker.clone());
    if !rune::is_headless() {
        s.start_updater(waker);
        s.start_plugin_preinstall();
        s.prefetch_plugin_pages(0.0);
    }
    s.dock.start_initial_scan();
    if !rune::is_headless() && !s.embedded_desktop && !s.prefs.onboarding_done {
        s.start_first_run_onboarding();
    }
    telemetry_installation();
    telemetry_event("app.started", serde_json::json!({"source":"normal"}));
}

/// 启动后首次进入 poll 时恢复持久化的桌面显示宿主（一次性）。
/// 当前布局已自动保存在 console.ini；历史 `saved_layout` 快照只通过设置页手动恢复，
/// 不再在启动时覆盖用户之后新增或调整的桌面内容。
fn restored_saved_layout_once(s: &mut AppState, tx: &mut Tx) -> bool {
    if rune::is_headless() {
        return false;
    }
    // 独立引导小窗阶段与恢复主窗口尺寸期间不应用持久化显示方式。
    if s.onboarding.startup
        || s.onboarding.restore_main_window
        || PENDING_HOST_RESTORE_FRAMES.load(Ordering::Relaxed) > 0
    {
        return false;
    }
    if RESTORED_SAVED_LAYOUT.load(Ordering::Relaxed) {
        return false;
    }
    if !s.restore_persisted_host(tx) {
        // 主窗口或显示器枚举尚未就绪时下一帧重试，避免启动时静默停在应用窗口。
        tx.wake_after(std::time::Duration::from_millis(100));
        return true;
    }
    RESTORED_SAVED_LAYOUT.store(true, Ordering::Relaxed);
    true
}

fn app_on_quit(s: &mut AppState, _tx: &mut Tx) {
    telemetry_event("app.closed", serde_json::json!({}));
    telemetry_flush();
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
    if !tx.text_focused()
        && appdock_ui::components::plugin_page::plugin_page_shortcut(s, ev, tx)
    {
        return true;
    }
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
        if s.big_picture && !s.embedded_desktop {
            s.exit_big_picture(tx);
            return true;
        }
        if s.console.desktop_session.active() {
            s.switch_host(appdock_ui::desktop_host::Host::Application, tx);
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

/// 录制用：只保留系统自带软件的判断（按扫描到的显示名）。
fn promo_is_builtin_app(name: &str) -> bool {
    matches!(
        name.trim().to_lowercase().as_str(),
        "microsoft edge"
            | "microsoft store"
            | "settings"
            | "设置"
            | "notepad"
            | "记事本"
            | "paint"
            | "画图"
            | "photos"
            | "照片"
            | "calculator"
            | "计算器"
            | "camera"
            | "相机"
            | "clock"
            | "时钟"
            | "sound recorder"
            | "录音机"
            | "media player"
            | "媒体播放器"
            | "windows media player"
            | "snipping tool"
            | "截图工具"
            | "terminal"
            | "终端"
            | "file explorer"
            | "文件资源管理器"
            | "outlook"
            | "microsoft to do"
            | "clipchamp"
            | "microsoft clipchamp"
            | "sticky notes"
            | "便笺"
            | "windows powershell"
            | "powershell"
            | "xbox"
            | "game bar"
            | "solitaire & casual games"
            | "dev home"
            | "power automate"
            | "phone link"
    )
}

/// 录制用桌面初始化：只展示系统自带软件，并去掉本地项目 / 笔记组件（仅保留音乐组件）。
/// 只改内存状态，不写本机配置。
fn promo_prepare_console(s: &mut AppState) {
    prime_console(s);
    s.console.items.retain(|i| {
        matches!(
            &i.kind,
            appdock_ui::console::DeskItemKind::Plugin { plugin_id, .. } if plugin_id == "core.music"
        )
    });
    s.console.retain_slots();
    s.dock.items.retain(|a| promo_is_builtin_app(&a.name));
}

/// 录制用：两页手机桌面初始状态（系统自带应用与内存布局，不写配置）。
/// 页面 0 保留音乐小组件与少量图标，其余应用排到页面 1；后续由 `--script` 真实滑动翻页。
fn scene_promo_pages(s: &mut AppState) {
    promo_prepare_console(s);
    let count = s.dock.items.len();
    add_demo_apps(s, count);
    let apps: Vec<u64> = s
        .console
        .items
        .iter()
        .filter(|i| matches!(i.kind, appdock_ui::console::DeskItemKind::App { .. }))
        .map(|i| i.id)
        .collect();
    let keep = if apps.len() > 10 { 8 } else { apps.len() / 2 };
    let move_ids: Vec<u64> = apps.into_iter().skip(keep).collect();
    if !move_ids.is_empty() {
        let layout = s.console.layout();
        let cols = layout.metrics.cols.max(1);
        for (idx, id) in move_ids.into_iter().enumerate() {
            let slot = appdock_ui::console::GridSlot {
                page: 1,
                col: idx % cols,
                row: idx / cols,
            };
            let _ = s.console.place_item_at_slot(&layout, id, slot);
        }
    }
}

/// 录制用：桌面已有一个文件夹与若干待拖入的系统自带应用（仅初始状态），
/// 后续由 `--script` 真实拖拽到文件夹上。
fn scene_promo_folder(s: &mut AppState) {
    promo_prepare_console(s);
    add_demo_apps(s, 8);
    let apps: Vec<u64> = s
        .console
        .items
        .iter()
        .filter(|i| matches!(i.kind, appdock_ui::console::DeskItemKind::App { .. }))
        .map(|i| i.id)
        .take(2)
        .collect();
    if apps.len() == 2
        && let Some(fid) = s.console.merge_apps_to_folder(apps[0], apps[1])
    {
        let _ = s.console.rename_folder(fid, "工具");
    }
}

/// 录制用：干净的系统自带应用桌面（音乐组件 + 一页应用），用于右键菜单与合并文件夹镜头。
fn scene_promo_desktop(s: &mut AppState) {
    promo_prepare_console(s);
    add_demo_apps(s, 12);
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

fn scene_onboarding(s: &mut AppState) {
    prime_console(s);
    s.open_onboarding();
}

fn scene_onboarding_step(s: &mut AppState, step: appdock_ui::components::onboarding::OnboardingStep) {
    prime_console(s);
    s.open_onboarding();
    s.onboarding_go_to(step);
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

/* ---------------- 录制用调试场景 `console-tidy`（仅开发版） ----------------
 *
 * 为宣传片录制「乱桌面 → 小坞对话框输入 → 预览/确认 → 小坞真实整理动画」的
 * 实机时间线。全部状态只在内存里（不写 console.ini / settings.ini）；不连模型、
 * 不调用 OpenCode（`debug_script_assistant_*` 只是把 UI 摆到同一帧上），
 * 但预览条 / 确认 / 应用 / 整理动画走的都是生产代码：
 *   debug_script_ai_console_preview → ai_layout_preview + 内联确认条
 *   ai_preview_apply → ai_apply_console_order → start_layout_tidy_animation
 *
 * 时间线（场景时钟 t，秒）：
 *   0.0  乱序桌面（6 张系统卡散落）
 *   1.2  小坞浮窗打开（初始空状态）
 *   1.9  输入框逐字出现「以「工作/娱乐分区」风格整理桌面」
 *   3.6  发送 → 用户消息 + “正在思考…”
 *   4.4  助手回复 + 排序预览（虚线落位框）+ 顶部内联确认条
 *   6.9  用户点确认条「应用排序」→ 真实 ai_apply_console_order → 小坞搬运动画
 *   7.0  … 动画 6.0s，
 *  12.9  片尾前留白（整理完成）
 */
const TIDY_SCENE_DEMO_TEXT: &str = "以「工作 / 娱乐分区」风格整理桌面";
const TIDY_SCENE_REPLY: &str = "好的，已按「工作 / 娱乐分区」排好顺序：左侧工作区、右侧娱乐区。确认后小坞会逐个帮你搬过去。";
const TIDY_SCENE_MODEL: &str = "opencode-go/deepseek-v4.1-flash";
/// 录制场景当前进度（0=未开始 1=面板已开 2=输入中 3=已发送 4=预览/确认条已出 5=已点应用）。
static TIDY_SCENE_STAGE: AtomicU8 = AtomicU8::new(0);
/// 虚拟时钟起点（首个 poll 帧的 `now`）。
static TIDY_SCENE_T0: AtomicU64 = AtomicU64::new(0);
static TIDY_SCENE_ACTIVE: AtomicBool = AtomicBool::new(false);

fn scene_console_tidy(s: &mut AppState) {
    prime_console(s);
    if !appdock_core::profile::is_dev() {
        return;
    }
    // 录制用：临时确保界面语言为简体中文（不写 settings.ini；仅内存）。
    if let Err(e) = appdock_ui::i18n::apply_language_pref("zh-CN") {
        eprintln!("AppDock 录制场景：切换中文失败：{e}");
    }
    // 录制用：助手面板初始模型显示为「已配置」（仅 UI 状态，不调用模型、不写配置）。
    s.assistant.set_scripted_model(TIDY_SCENE_MODEL);
    appdock_ui::queue_console_tidy_scene();
    TIDY_SCENE_ACTIVE.store(true, Ordering::Relaxed);
    TIDY_SCENE_STAGE.store(0, Ordering::Relaxed);
    TIDY_SCENE_T0.store(0, Ordering::Relaxed);
}

/// 场景时钟（虚拟秒，从场景第一帧起算）：无头录制里 Rune 以 1/fps 的虚拟步长推进 `now`。
/// 录制场景的时间线（秒）：1.20 打开小坞 → 1.90 输入 → 3.60 发送 → 4.40 预览/确认条 →
/// 6.90 点应用 → 真实整理动画（6 张卡，0.85× 约 9.5s）→ 约 16.5s 结束，留 20s 录制。
fn tidy_scene_clock(now: f64) -> f32 {
    let t0_bits = TIDY_SCENE_T0.load(Ordering::Relaxed);
    let t0 = if t0_bits == 0 {
        TIDY_SCENE_T0.store(now.to_bits(), Ordering::Relaxed);
        now
    } else {
        f64::from_bits(t0_bits)
    };
    (now - t0).max(0.0) as f32
}

fn poll_console_tidy_scene(s: &mut AppState, now: f64, tx: &mut Tx) -> bool {
    if !TIDY_SCENE_ACTIVE.load(Ordering::Relaxed) {
        return false;
    }
    // 等确定性乱序桌面初始化完成（on_layout 回调里设置）。
    if !appdock_ui::console_tidy_scene_ready() {
        return false;
    }
    let t = tidy_scene_clock(now);
    let stage = TIDY_SCENE_STAGE.load(Ordering::Relaxed);
    let mut changed = false;
    if stage == 0 && t >= 1.20 {
        s.assistant_open();
        TIDY_SCENE_STAGE.store(1, Ordering::Relaxed);
        changed = true;
    } else if stage == 1 && t >= 1.90 {
        s.debug_script_assistant_input(TIDY_SCENE_DEMO_TEXT);
        TIDY_SCENE_STAGE.store(2, Ordering::Relaxed);
        changed = true;
    } else if stage == 2 && t >= 3.60 {
        s.debug_script_assistant_submit(Some(TIDY_SCENE_MODEL.to_string()), TIDY_SCENE_DEMO_TEXT);
        TIDY_SCENE_STAGE.store(3, Ordering::Relaxed);
        changed = true;
    } else if stage == 3 && t >= 4.40 {
        s.debug_script_ai_reply(TIDY_SCENE_REPLY);
        s.debug_script_ai_console_preview("工作 / 娱乐分区");
        TIDY_SCENE_STAGE.store(4, Ordering::Relaxed);
        changed = true;
    } else if stage == 4 && t >= 6.90 {
        // 用户点内联确认条「应用排序」：真实 ai_preview_apply → ai_apply_console_order
        // → start_layout_tidy_animation（真实 TIDY_* 节奏 + 小坞头像帧 + 气泡）。
        s.ai_preview_apply();
        s.assistant_close();
        TIDY_SCENE_STAGE.store(5, Ordering::Relaxed);
        changed = true;
    }
    if changed {
        tx.wake_after(std::time::Duration::from_millis(16));
    } else if stage < 5 {
        tx.wake_after(std::time::Duration::from_millis(16));
    }
    changed
}

fn tray_menu() -> Vec<TrayItem> {
    vec![
        TrayItem::action("toggle-window", appdock_i18n::tr(if EMBEDDED.load(Ordering::Relaxed) {"副屏桌面设置"} else {"显示/隐藏窗口"})),
        TrayItem::action("close-surface", appdock_i18n::tr("关闭全部独立桌面")),
        TrayItem::Separator,
        TrayItem::action("quit", appdock_i18n::tr("退出 AppDock")),
    ]
}

fn toggle_main_window(app: &AppHandle<AppState>, token: Option<String>) {
    if EMBEDDED.load(Ordering::Relaxed) {
        app.update(|s, _| {
            s.settings_section = appdock_ui::SettingsSection::Desktop;
            s.settings_open = !s.settings_open;
        });
        return;
    }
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
            "close-surface" => app.update(|s, _| s.console.desktop_session.surfaces.close_all()),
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
    if std::env::args_os().nth(1).as_deref()==Some(std::ffi::OsStr::new("--secondary-guard")) {
        // Retired helper argument must never start a second console.
        return;
    }
    // 更新器/安装器的预启动开关必须在任何窗口、线程和单实例检查之前处理；
    // `--apply-update` 的参数同时包含 `--version <ver>`，必须先于版本查询拦截。
    windows_update_hooks();
    if handle_version_flag() {
        return;
    }
    rune::handoff::Handoff::new().init();
    appdock_ui::init_i18n();

    let headless = rune::is_headless();
    let dev_secondary = appdock_core::profile::is_dev()
        && std::env::var_os("APPDOCK_DEV_SECONDARY_DESKTOP").as_deref()
            == Some(std::ffi::OsStr::new("1"));
    let first_run_onboarding =
        !headless && !dev_secondary && !appdock_ui::Preferences::load().onboarding_done;
    // 首次启动先以独立小窗展示引导，完成后才恢复为完整主界面尺寸。
    let initial_window_size = if first_run_onboarding {
        (660.0, 700.0)
    } else {
        (1440.0, 900.0)
    };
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
            ("desktop-preview", |s| {
                s.console.items.clear();
                s.console.slots.clear();
                s.console.pinned_apps.clear();
                s.console.page = 0;
                s.console.add_system().expect("preview system card");
                s.switch_host(appdock_ui::desktop_host::Host::WorkArea, &mut Tx::default());
            }),
            ("desktop-settings", |s| {
                scene_settings(s);
                s.settings_section = appdock_ui::SettingsSection::Desktop;
            }),
            ("console-edit", scene_console_edit),
            ("console-picker", scene_console_picker),
            ("console-menu", scene_console_menu),
            ("console-folder", scene_console_folder),
            ("promo-pages", scene_promo_pages),
            ("promo-folder", scene_promo_folder),
            ("promo-desktop", scene_promo_desktop),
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
            ("onboarding", scene_onboarding),
            ("onboarding-appearance", |s| {
                scene_onboarding_step(
                    s,
                    appdock_ui::components::onboarding::OnboardingStep::Appearance,
                )
            }),
            ("onboarding-behavior", |s| {
                scene_onboarding_step(
                    s,
                    appdock_ui::components::onboarding::OnboardingStep::Behavior,
                )
            }),
            ("onboarding-quickstart", |s| {
                scene_onboarding_step(
                    s,
                    appdock_ui::components::onboarding::OnboardingStep::QuickStart,
                )
            }),
            ("activity", scene_activity),
            ("activity-tasks", scene_activity_tasks),
            ("toast", scene_toast),
        ],
        poll: Some(poll),
        on_key: Some(on_key),
        setup: Some(setup),
        ..AppSpec::new(
            window_title(),
            initial_window_size,
            AppState::default,
            appdock_ui::view,
        )
    };
    let app = App::new(spec)
        .strict_keys(true)
        .keep_running()
        .on_window_geometry(|s: &mut AppState, geometry, tx| {
            s.on_window_geometry(geometry, tx);
            false
        });
    let normal = |app: App<AppState>| {
        app.titlebar(rune::Titlebar::new(appdock_ui::components::topbar::TOPBAR_HEIGHT))
            .on_window(|window| {
                #[cfg(windows)]
                let _ = window.with_raw_handle(|raw| {
                    if let rune::raw_window_handle::RawWindowHandle::Win32(win) = raw.as_raw() {
                        appdock_icons::register_main_window(win.hwnd.get());
                    }
                });
                #[cfg(not(windows))]
                let _ = window;
            })
    };
    #[cfg(all(windows,debug_assertions))]
    let app = if !headless && appdock_core::profile::is_dev() && std::env::var_os("APPDOCK_DEV_SECONDARY_DESKTOP").as_deref()==Some(std::ffi::OsStr::new("1")) {
        let mut options = rune::WindowOptions::default().windows(|w| w.tool_window(true).skip_taskbar(true));
        options.borderless=true;
        options.resizable=false;
        let quit = app.handle();
        let picker = app.handle();
        EMBEDDED.store(true,Ordering::Relaxed);
        app.window_options(options).on_window(move |window| {
            let screens:Vec<_> = rune::displays().into_iter().filter(|d| !d.primary).collect();
            let result = match screens.as_slice() {
                [d] => window.with_raw_handle(|raw| match raw.as_raw() {
                    rune::raw_window_handle::RawWindowHandle::Win32(win) => {
                        let ((x,y),(w,h)) = d.work_area();
                        appdock_icons::embed_console(win.hwnd.get(),[x,y,w as i32,h as i32])
                    }
                    _ => Err("需要 Windows 原生窗口".into()),
                }).and_then(|r|r),
                _ => Err("需要唯一的副屏".into()),
            };
            if let Err(reason)=result { eprintln!("AppDock desktop: {reason}"); quit.quit(); }
            else if let [d] = screens.as_slice() { let _ = EMBEDDED_SCREEN.set(d.work_area()); }
        }).on_ready(move |_| {
            if let Ok(value)=std::env::var("APPDOCK_DEV_DESKTOP_PAGE") && let Ok(page)=value.parse::<u32>() {
                INITIAL_PAGE.store(page as u64,Ordering::Relaxed);
            }
            if std::env::var_os("APPDOCK_DEV_OPEN_PICKER").as_deref()==Some(std::ffi::OsStr::new("1")) {
                picker.update(|s,tx|s.show_picker(tx));
            }
        })
    } else { normal(app) };
    #[cfg(not(all(windows,debug_assertions)))]
    let app = normal(app);
    let tray = if headless {
        None
    } else {
        setup_tray(app.handle())
    };
    let display_app = app.handle();
    #[cfg(windows)]
    let _foreground_tracker = if headless { None } else {
        match appdock_icons::dock_windows::ForegroundTracker::start() {
            Ok(tracker) => Some(tracker),
            Err(e) => {
                display_app.update(move |s,_| s.bar_error(format!("无法跟踪最近窗口，将按窗口层级选择：{e}")));
                None
            }
        }
    };
    app.on_displays(move |_, displays| {
        if let Some(bounds) = EMBEDDED_SCREEN.get() && !displays.iter().any(|d| !d.primary && d.work_area()==*bounds) {
            display_app.quit();
            return;
        }
        display_app.update(|s, _| s.console.desktop_session.surfaces.close_changed());
    }).on_quit(app_on_quit).run();
    drop(tray);
}
