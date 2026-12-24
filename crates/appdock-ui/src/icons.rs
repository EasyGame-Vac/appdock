//! 线性图标目录（沿用原型页的矢量图形，由 Rune 的 `icon()` 着色渲染）。

use appdock_core::ToastIcon;
use rune::Icon;

macro_rules! icon {
    ($name:ident, $id:literal, $view:expr, $body:expr) => {
        pub static $name: Icon = Icon {
            name: $id,
            view: $view,
            body: $body,
        };
    };
}

/* ---------------- 品牌与界面图标 ---------------- */

icon!(
    BRAND_STAR,
    "brand-star",
    40.0,
    r##"<path d="M20 8.2c1.15 5.35 3.4 7.6 8.75 8.75-5.35 1.15-7.6 3.4-8.75 8.75-1.15-5.35-3.4-7.6-8.75-8.75 5.35-1.15 7.6-3.4 8.75-8.75z" fill="currentColor" stroke="none"/><circle cx="29.5" cy="29.5" r="2.6" fill="currentColor" stroke="none"/><circle cx="10.5" cy="10.5" r="1.7" fill="currentColor" stroke="none" opacity=".8"/>"##
);

macro_rules! line_icon {
    ($name:ident, $id:literal, $body:literal) => {
        icon!(
            $name,
            $id,
            24.0,
            concat!(
                r##"<g fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"##,
                $body,
                "</g>"
            )
        );
    };
}

line_icon!(
    SEARCH,
    "search",
    r##"<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>"##
);
line_icon!(
    REFRESH,
    "refresh",
    r##"<path d="M20 11.5A8 8 0 0 0 5.7 7M4.5 4.5V8h3.5M4 12.5A8 8 0 0 0 18.3 17M19.5 19.5V16H16"/>"##
);
line_icon!(
    SUN,
    "sun",
    r##"<circle cx="12" cy="12" r="4"/><path d="M12 2.8v2.2M12 19v2.2M4.8 4.8l1.6 1.6M17.6 17.6l1.6 1.6M2.8 12H5M19 12h2.2M4.8 19.2l1.6-1.6M17.6 6.4l1.6-1.6"/>"##
);
line_icon!(
    MOON,
    "moon",
    r##"<path d="M20 14.2A8.2 8.2 0 0 1 9.8 4 8.2 8.2 0 1 0 20 14.2z"/>"##
);
line_icon!(
    MONITOR,
    "monitor",
    r##"<rect x="3.5" y="4.5" width="17" height="11.5" rx="2"/><path d="M9 20h6M12 16v4"/>"##
);
line_icon!(
    GEAR,
    "gear",
    r##"<circle cx="12" cy="12" r="3.2"/><path d="M19.4 13.5a7.8 7.8 0 0 0 0-3l1.7-1.3-1.8-3.1-2 .8a7.6 7.6 0 0 0-2.6-1.5L14.2 3h-4.4l-.5 2.4a7.6 7.6 0 0 0-2.6 1.5l-2-.8-1.8 3.1 1.7 1.3a7.8 7.8 0 0 0 0 3l-1.7 1.3 1.8 3.1 2-.8a7.6 7.6 0 0 0 2.6 1.5l.5 2.4h4.4l.5-2.4a7.6 7.6 0 0 0 2.6-1.5l2 .8 1.8-3.1z"/>"##
);
line_icon!(
    BELL,
    "bell",
    r##"<path d="M6.2 16.5V11a5.8 5.8 0 0 1 11.6 0v5.5l1.6 2H4.6l1.6-2z"/><path d="M10 20.5h4"/>"##
);
line_icon!(
    DOWNLOAD,
    "download",
    r##"<path d="M12 4v11M7.5 10.5 12 15l4.5-4.5M5 19.5h14"/>"##
);
line_icon!(CHECK, "check", r##"<path d="m5 12.5 4.5 4.5L19 7.5"/>"##);
line_icon!(
    FILTER,
    "filter",
    r##"<path d="M4 6h16l-6 7v5l-4 2v-7L4 6z"/>"##
);
line_icon!(
    BRANCH,
    "branch",
    r##"<circle cx="6" cy="5" r="2"/><circle cx="6" cy="19" r="2"/><circle cx="18" cy="7" r="2"/><path d="M6 7v10M18 9c0 4.2-4.2 5.2-8 5.2h-4"/>"##
);
line_icon!(
    FOLDER,
    "folder",
    r##"<path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.2h7a2 2 0 0 1 2 2v7.8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2V7.5z"/>"##
);
line_icon!(
    TRASH,
    "trash",
    r##"<path d="M4.5 7h15M9.5 7V4.8h5V7M6.5 7l.8 12a2 2 0 0 0 2 1.8h5.4a2 2 0 0 0 2-1.8L17.5 7M10 11v6M14 11v6"/>"##
);
line_icon!(CLOSE, "close", r##"<path d="M6 6l12 12M18 6 6 18"/>"##);
line_icon!(
    FULLSCREEN,
    "fullscreen",
    r##"<path d="M9 4H4v5M15 4h5v5M9 20H4v-5M15 20h5v-5"/>"##
);
line_icon!(
    EXIT_FULLSCREEN,
    "exit-fullscreen",
    r##"<path d="M4 9h5V4M20 9h-5V4M4 15h5v5M20 15h-5v5"/>"##
);
line_icon!(
    ARROW_RIGHT,
    "arrow-right",
    r##"<path d="M5 12h14M13 6l6 6-6 6"/>"##
);
line_icon!(
    ARROW_LEFT,
    "arrow-left",
    r##"<path d="M19 12H5M11 6l-6 6 6 6"/>"##
);
line_icon!(PLUS, "plus", r##"<path d="M12 5v14M5 12h14"/>"##);
line_icon!(CHEVRON_DOWN, "chevron-down", r##"<path d="m6 9 6 6 6-6"/>"##);
line_icon!(
    CONSOLE,
    "console",
    r##"<rect x="3.5" y="3.5" width="7" height="9" rx="2"/><rect x="13.5" y="3.5" width="7" height="5" rx="2"/><rect x="13.5" y="11.5" width="7" height="9" rx="2"/><rect x="3.5" y="15.5" width="7" height="5" rx="2"/>"##
);
line_icon!(
    EDIT,
    "edit",
    r##"<path d="M4 20l4.2-.9L18.9 8.4a2.1 2.1 0 0 0 0-3l-.3-.3a2.1 2.1 0 0 0-3 0L4.9 16.1 4 20z"/><path d="m14.7 6.5 2.8 2.8"/>"##
);
line_icon!(
    NOTE,
    "note",
    r##"<path d="M6 3.5h8.5l4.5 4.5V20a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 5 20V5A1.5 1.5 0 0 1 6.5 3.5z"/><path d="M14 3.5V8.5h5M8.5 12.5h7M8.5 16h7"/>"##
);
line_icon!(
    TERMINAL,
    "terminal",
    r##"<path d="m5 7 5 5-5 5M12.5 17H19"/>"##
);
line_icon!(
    MUSIC,
    "music",
    r##"<path d="M9 17.5V6l10-2v11"/><circle cx="6.8" cy="17.5" r="2.3"/><circle cx="16.8" cy="15" r="2.3"/>"##
);
line_icon!(
    PIN,
    "pin",
    r##"<path d="M9 4h6l-.8 4.6 2.8 2.8v1.6H7v-1.6l2.8-2.8L9 4zM12 13v7"/>"##
);
line_icon!(
    VOLUME,
    "volume",
    r##"<path d="M4.5 9.5h3.2L12 5.8v12.4l-4.3-3.7H4.5z"/><path d="M15.5 9a4.4 4.4 0 0 1 0 6M18 6.5a8 8 0 0 1 0 11"/>"##
);
line_icon!(
    VOLUME_OFF,
    "volume-off",
    r##"<path d="M4.5 9.5h3.2L12 5.8v12.4l-4.3-3.7H4.5z"/><path d="m16 9.5 4 5M20 9.5l-4 5"/>"##
);
icon!(
    PAUSE,
    "pause",
    24.0,
    r##"<rect x="6.5" y="5.5" width="4" height="13" rx="1.6" fill="currentColor" stroke="none"/><rect x="13.5" y="5.5" width="4" height="13" rx="1.6" fill="currentColor" stroke="none"/>"##
);
icon!(
    PREV,
    "prev",
    24.0,
    r##"<path d="M19 6.5v11L9 12l10-5.5z" fill="currentColor" stroke="none"/><rect x="5.5" y="6" width="2.4" height="12" rx="1.1" fill="currentColor" stroke="none"/>"##
);
icon!(
    NEXT,
    "next",
    24.0,
    r##"<path d="M5 6.5v11L15 12 5 6.5z" fill="currentColor" stroke="none"/><rect x="16.1" y="6" width="2.4" height="12" rx="1.1" fill="currentColor" stroke="none"/>"##
);
line_icon!(
    SHIELD,
    "shield",
    r##"<path d="M12 3.5 19 6v5.4c0 4.2-2.8 7.6-7 9.1-4.2-1.5-7-4.9-7-9.1V6l7-2.5z"/><path d="m9 12 2.2 2.2L15.2 10"/>"##
);
line_icon!(
    GRID,
    "grid",
    r##"<rect x="3.5" y="3.5" width="7" height="7" rx="2"/><rect x="13.5" y="3.5" width="7" height="7" rx="2"/><rect x="3.5" y="13.5" width="7" height="7" rx="2"/><rect x="13.5" y="13.5" width="7" height="7" rx="2"/>"##
);
line_icon!(
    GAMEPAD,
    "gamepad",
    r##"<path d="M7 8h10a4 4 0 0 1 3.85 3.06l.9 4.02a3 3 0 0 1-5.28 2.42L15 16H9l-1.47 1.5a3 3 0 0 1-5.28-2.42l.9-4.02A4 4 0 0 1 7 8z"/><path d="M8.5 11v3M7 12.5h3"/><circle cx="15.4" cy="11.6" r=".9" fill="currentColor" stroke="none"/><circle cx="17.4" cy="13.6" r=".9" fill="currentColor" stroke="none"/>"##
);
line_icon!(
    MEDIA,
    "media",
    r##"<circle cx="12" cy="12" r="8.5"/><path d="M10 8.5 15.5 12 10 15.5z" fill="currentColor" stroke="none"/>"##
);
line_icon!(
    CODE,
    "code",
    r##"<path d="m8.5 7-5 5 5 5M15.5 7l5 5-5 5M13.5 4.5l-3 15"/>"##
);
line_icon!(
    LANGUAGE,
    "language",
    r##"<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.4 2.3 3.7 5.1 3.7 8.5s-1.3 6.2-3.7 8.5M12 3.5C9.6 5.8 8.3 8.6 8.3 12s1.3 6.2 3.7 8.5"/>"##
);
line_icon!(
    DESIGN,
    "design",
    r##"<path d="M12 3.5a8.5 8.5 0 0 0 0 17c1.45 0 2.2-.9 2.2-2 0-1.35-1.15-1.8-1.15-2.95 0-1 .8-1.75 1.8-1.75h1.95a3.55 3.55 0 0 0 3.55-3.65c0-3.7-3.5-6.65-8.35-6.65z"/><circle cx="7.7" cy="11.2" r=".95" fill="currentColor" stroke="none"/><circle cx="10.4" cy="7.7" r=".95" fill="currentColor" stroke="none"/><circle cx="14.6" cy="7.9" r=".95" fill="currentColor" stroke="none"/>"##
);
line_icon!(
    SYSTEM,
    "system",
    r##"<path d="m12 3.5 8.5 4.7L12 13 3.5 8.2 12 3.5z"/><path d="m3.5 12.2 8.5 4.8 8.5-4.8M3.5 16.2l8.5 4.8 8.5-4.8"/>"##
);
line_icon!(
    UPDATES,
    "updates",
    r##"<circle cx="12" cy="12" r="8.5"/><path d="M12 16.2V8M8.4 11.4 12 7.8l3.6 3.6"/>"##
);
line_icon!(
    ACTIVITY,
    "activity",
    r##"<path d="M3 12h4l2.4-7 5.2 14 2.4-7h4"/>"##
);
line_icon!(
    INFO,
    "info",
    r##"<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5.5"/><circle cx="12" cy="8" r="1" fill="currentColor" stroke="none"/>"##
);
line_icon!(
    PUZZLE,
    "puzzle",
    r##"<path d="M5.5 7h3a2.5 2.5 0 0 1 5 0h3a1.5 1.5 0 0 1 1.5 1.5v2.45a2.5 2.5 0 0 1 0 5v2.55a1.5 1.5 0 0 1-1.5 1.5h-2a2.5 2.5 0 0 0-5 0h-4a1.5 1.5 0 0 1-1.5-1.5V8.5A1.5 1.5 0 0 1 5.5 7z"/>"##
);
line_icon!(
    SPARKLE,
    "sparkle",
    r##"<path d="m12 3 1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8L12 3z" fill="currentColor" stroke="none"/>"##
);
line_icon!(
    CLOCK,
    "clock",
    r##"<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>"##
);

icon!(
    PLAY,
    "play",
    24.0,
    r##"<path d="M8 5.6v12.8L19 12 8 5.6z" fill="currentColor" stroke="none"/>"##
);
icon!(
    STOP,
    "stop",
    24.0,
    r##"<rect x="6.5" y="6.5" width="11" height="11" rx="2.5" fill="currentColor" stroke="none"/>"##
);

/* ---------------- 应用图标 ---------------- */

macro_rules! app_line_icon {
    ($name:ident, $id:literal, $body:literal) => {
        line_icon!($name, $id, $body);
    };
}

app_line_icon!(
    APP_STEAM,
    "app-steam",
    r##"<circle cx="12" cy="12" r="8.6"/><circle cx="7.4" cy="15.7" r="2.2" fill="currentColor" stroke="none"/><circle cx="16.2" cy="8.1" r="2"/><path d="M9.2 14.2 14.5 9.6"/><circle cx="16.3" cy="15.2" r="1.2" fill="currentColor" stroke="none"/>"##
);
app_line_icon!(
    APP_VSCODE,
    "app-vscode",
    r##"<path d="M9.3 6.6 4 12l5.3 5.4M14.7 6.6 20 12l-5.3 5.4" stroke-width="2.1"/>"##
);
app_line_icon!(
    APP_CHROME,
    "app-chrome",
    r##"<circle cx="12" cy="12" r="8.4"/><circle cx="12" cy="12" r="3.1" fill="currentColor" stroke="none"/><path d="M12 3.6v2.7M19.3 16.2l-2.3-1.3M4.7 16.2l2.3-1.3"/>"##
);
app_line_icon!(
    APP_OBS,
    "app-obs",
    r##"<circle cx="12" cy="12" r="8.4"/><path d="M12 3.6 14.7 8.9M20.4 12l-6 1.2M7.8 19.3l2.3-5.6M3.6 12l6-1.2"/>"##
);
app_line_icon!(
    APP_BLENDER,
    "app-blender",
    r##"<circle cx="11.4" cy="12" r="6.2"/><circle cx="11.4" cy="12" r="2.1" fill="currentColor" stroke="none"/><path d="M11.4 5.8c4 0 7 2.2 9.2 5.2"/>"##
);
app_line_icon!(
    APP_KRITA,
    "app-krita",
    r##"<circle cx="12" cy="12" r="8.4"/><circle cx="9" cy="9.2" r="1.35" fill="currentColor" stroke="none"/><circle cx="15" cy="9.2" r="1.35" fill="currentColor" stroke="none"/><circle cx="8.4" cy="13.6" r="1.35" fill="currentColor" stroke="none"/><circle cx="12" cy="15.3" r="1.35" fill="currentColor" stroke="none"/><circle cx="15.4" cy="13.6" r="1.35" fill="currentColor" stroke="none"/>"##
);
app_line_icon!(
    APP_DOCKER,
    "app-docker",
    r##"<g fill="currentColor" stroke="none"><rect x="3.4" y="10" width="4.2" height="4.2" rx="1"/><rect x="8.6" y="10" width="4.2" height="4.2" rx="1"/><rect x="13.8" y="10" width="4.2" height="4.2" rx="1"/><rect x="8.6" y="5" width="4.2" height="4.2" rx="1"/><rect x="13.8" y="5" width="4.2" height="4.2" rx="1"/></g><path d="M2.8 17.1c3.1 2 6.4 2.1 9.4 1.1 2.6-.9 5-2.4 8.6-1.7"/>"##
);
app_line_icon!(
    APP_GIT,
    "app-git",
    r##"<circle cx="7" cy="6" r="2.1"/><circle cx="7" cy="18" r="2.1"/><circle cx="17" cy="9" r="2.1"/><path d="M7 8.1v7.8M8.8 7c3.2 0 5.2.6 6.3 2.2"/>"##
);
app_line_icon!(
    APP_NETEASE,
    "app-netease",
    r##"<path d="M9.5 17V6.4l8.4-2v10.3"/><circle cx="7.2" cy="17" r="2.3" fill="currentColor" stroke="none"/><circle cx="15.6" cy="14.7" r="2.3" fill="currentColor" stroke="none"/>"##
);
app_line_icon!(
    APP_CAPCUT,
    "app-capcut",
    r##"<path d="M5.6 5.6 18.4 18.4M18.4 5.6 5.6 18.4" stroke-width="2.3"/><circle cx="5.8" cy="18.2" r="1.3" fill="currentColor" stroke="none"/><circle cx="18.2" cy="18.2" r="1.3" fill="currentColor" stroke="none"/>"##
);
app_line_icon!(
    APP_POTPLAYER,
    "app-potplayer",
    r##"<path d="M8 5.2v13.6L19 12 8 5.2z" fill="currentColor" stroke="none"/>"##
);
app_line_icon!(
    APP_WECHAT,
    "app-wechat",
    r##"<path d="M9.5 4.5C5.6 4.5 2.5 7 2.5 10.1c0 1.8 1 3.3 2.5 4.3l-.7 2.4 2.8-1.4c.7.2 1.5.3 2.4.3 3.9 0 7-2.5 7-5.6s-3.1-5.6-7-5.6z" fill="currentColor" stroke="none"/><path d="M15.8 9.8c3.2.3 5.7 2.5 5.7 5.1 0 1.5-.8 2.8-2.1 3.7l.6 2-2.3-1.2c-.7.2-1.5.4-2.4.4-2.5 0-4.7-1.2-5.5-3 .5.1 1 .2 1.5.2 4.4 0 8-2.8 8-6.3 0-.3 0-.6-.1-.9-.5 0-.9 0-1.4 0z" fill="currentColor" stroke="none" opacity=".62"/>"##
);
app_line_icon!(
    APP_SEVENZIP,
    "app-sevenzip",
    r##"<rect x="6" y="3.5" width="12" height="17" rx="2.5"/><path d="M10.5 3.5v4M13.5 3.5v4M10.5 9.5v4M13.5 9.5v4M10.5 15.5v4" stroke-width="1.5"/>"##
);
app_line_icon!(
    APP_DISCORD,
    "app-discord",
    r##"<path d="M7.2 8.6c3.1-1.4 6.5-1.4 9.6 0 1.6 2.5 2.2 5.1 1.8 7.9-1.3 1-2.7 1.6-4.2 1.9l-.9-1.6c-1.1.2-1.9.2-3 0l-.9 1.6c-1.5-.3-2.9-.9-4.2-1.9-.4-2.8.2-5.4 1.8-7.9z"/><circle cx="9.4" cy="13.1" r="1.2" fill="currentColor" stroke="none"/><circle cx="14.6" cy="13.1" r="1.2" fill="currentColor" stroke="none"/>"##
);

pub fn app_icon(id: &str) -> &'static Icon {
    match id {
        "steam" => &APP_STEAM,
        "vscode" => &APP_VSCODE,
        "chrome" => &APP_CHROME,
        "obs" => &APP_OBS,
        "blender" => &APP_BLENDER,
        "krita" => &APP_KRITA,
        "docker" => &APP_DOCKER,
        "git" => &APP_GIT,
        "netease" => &APP_NETEASE,
        "capcut" => &APP_CAPCUT,
        "potplayer" => &APP_POTPLAYER,
        "wechat" => &APP_WECHAT,
        "sevenzip" => &APP_SEVENZIP,
        "discord" => &APP_DISCORD,
        _ => &SPARKLE,
    }
}

pub fn toast_icon(icon: ToastIcon) -> &'static Icon {
    match icon {
        ToastIcon::Info => &INFO,
        ToastIcon::Check => &CHECK,
        ToastIcon::Download => &DOWNLOAD,
        ToastIcon::Play => &PLAY,
        ToastIcon::Stop => &STOP,
        ToastIcon::Trash => &TRASH,
        ToastIcon::Folder => &FOLDER,
        ToastIcon::Search => &SEARCH,
        ToastIcon::Refresh => &REFRESH,
    }
}

pub fn category_icon(key: &str) -> &'static Icon {
    match key {
        "game" => &GAMEPAD,
        "media" => &MEDIA,
        "dev" => &CODE,
        "design" => &DESIGN,
        "system" => &SYSTEM,
        _ => &GRID,
    }
}
