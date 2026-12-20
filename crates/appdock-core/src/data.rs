//! 真实软件条目的数据模型、分类规则与主题生成。
//!
//! 这里不包含任何示例软件数据；所有条目都由 [`crate::scan`] 从本机读取后构造。

use std::sync::Arc;

/// 从本机提取到的真实软件图标（直通 alpha 的 sRGB RGBA8）。
#[derive(Clone, Debug)]
pub struct IconImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg1: u32,
    pub bg2: u32,
    pub bg3: u32,
    pub g1: u32,
    pub g2: u32,
    pub g3: u32,
    pub line: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    Rings,
    Grid,
    Waves,
    Vinyl,
    Bars,
    Spotlight,
    Aperture,
    Stack,
    Branch,
    Blocks,
    Brush,
    Orbit,
    Bubbles,
    Prism,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppSource {
    Registry,
    StartMenu,
    StoreApp,
}

impl AppSource {
    pub fn label(self) -> &'static str {
        match self {
            AppSource::Registry => "注册表",
            AppSource::StartMenu => "开始菜单",
            AppSource::StoreApp => "Store 应用",
        }
    }

    pub fn eyebrow(self) -> &'static str {
        match self {
            AppSource::Registry => "REGISTRY",
            AppSource::StartMenu => "START MENU",
            AppSource::StoreApp => "STORE APP",
        }
    }
}

/// 真实启动入口：普通可执行文件（带快捷方式参数）或 `shell:AppsFolder` 应用。
#[derive(Clone, Debug)]
pub enum Launch {
    Exe { path: String, args: String },
    ShellApp { app_id: String },
}

#[derive(Clone, Debug)]
pub struct AppItem {
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub category: &'static str,
    pub source: AppSource,
    pub install_dir: String,
    pub uninstall: String,
    pub quiet_uninstall: String,
    /// 原始 `YYYYMMDD` 安装日期字符串，可能为空。
    pub install_date: String,
    pub size_mb: Option<u64>,
    pub launch: Option<Launch>,
    pub icon_source: String,
    /// `DisplayIcon` / 快捷方式 `IconLocation` 里的图标资源索引。
    pub icon_index: i32,
    /// 从 `icon_source` / 启动目标 / AppsFolder 提取到的真实图标。
    pub icon_image: Option<IconImage>,
    pub art: Palette,
    pub pattern: Pattern,
    pub accent_a: u32,
    pub accent_b: u32,
    pub icon: [u32; 2],
    pub icon_fg: u32,
    pub watermark: String,
}

impl AppItem {
    /// 只填好名称和来源，其余字段由扫描器补齐。
    pub fn new_base(id: String, name: String, source: AppSource) -> Self {
        let mut item = Self {
            id,
            name: name.trim().to_string(),
            publisher: String::new(),
            version: String::new(),
            category: "system",
            source,
            install_dir: String::new(),
            uninstall: String::new(),
            quiet_uninstall: String::new(),
            install_date: String::new(),
            size_mb: None,
            launch: None,
            icon_source: String::new(),
            icon_index: 0,
            icon_image: None,
            art: PRESETS[0].art,
            pattern: Pattern::Rings,
            accent_a: PRESETS[0].accent_a,
            accent_b: PRESETS[0].accent_b,
            icon: PRESETS[0].icon,
            icon_fg: PRESETS[0].icon_fg,
            watermark: String::new(),
        };
        apply_theme(&mut item);
        item
    }

    pub fn has_uninstall(&self) -> bool {
        self.uninstall_command().is_some()
    }

    /// 卸载命令：优先交互式 `UninstallString`，没有时退回 `QuietUninstallString`。
    pub fn uninstall_command(&self) -> Option<&str> {
        let normal = self.uninstall.trim();
        if !normal.is_empty() {
            return Some(normal);
        }
        let quiet = self.quiet_uninstall.trim();
        if !quiet.is_empty() {
            return Some(quiet);
        }
        None
    }

    pub fn can_launch(&self) -> bool {
        self.launch.is_some()
    }

    pub fn size_label(&self) -> String {
        match self.size_mb {
            Some(mb) if mb > 0 => format_size_mb(mb),
            _ => "未知".into(),
        }
    }

    pub fn date_label(&self) -> String {
        format_install_date(&self.install_date).unwrap_or_else(|| "未知".into())
    }

    pub fn version_label(&self) -> String {
        if self.version.trim().is_empty() {
            "版本未知".into()
        } else {
            format!("v{}", self.version.trim())
        }
    }

    /// 安装目录；没有记录时回退到启动入口所在的文件夹。
    pub fn open_dir(&self) -> Option<String> {
        let dir = self.install_dir.trim().trim_matches('"');
        if !dir.is_empty() && std::path::Path::new(dir).is_dir() {
            return Some(dir.to_string());
        }
        if let Some(Launch::Exe { path, .. }) = &self.launch {
            let parent = std::path::Path::new(path).parent()?;
            if !parent.as_os_str().is_empty() && parent.is_dir() {
                return Some(parent.display().to_string());
            }
        }
        None
    }

    /// 图标方块里的字母 / 汉字：取名称的第一个字母或汉字。
    pub fn glyph(&self) -> String {
        self.name
            .trim()
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().collect::<String>())
            .unwrap_or_else(|| "?".into())
    }

    /// Hero 区域的摘要文字。
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.publisher.trim().is_empty() {
            parts.push(format!("发布者：{}", self.publisher.trim()));
        }
        parts.push(format!("来源：{}", self.source.label()));
        if let Some(dir) = self.open_dir() {
            parts.push(format!("安装于 {dir}"));
        }
        parts.join(" · ")
    }
}

pub struct Category {
    pub key: &'static str,
    pub label: &'static str,
    pub color: u32,
}

pub const CATEGORIES: &[Category] = &[
    Category {
        key: "all",
        label: "全部软件",
        color: 0xffffff,
    },
    Category {
        key: "game",
        label: "游戏娱乐",
        color: 0x5cc8ff,
    },
    Category {
        key: "media",
        label: "影音视听",
        color: 0xff8fb1,
    },
    Category {
        key: "dev",
        label: "开发工具",
        color: 0xa18cff,
    },
    Category {
        key: "design",
        label: "设计创作",
        color: 0xffb86b,
    },
    Category {
        key: "system",
        label: "系统常用",
        color: 0x5be39b,
    },
];

pub fn category_label(key: &str) -> &'static str {
    CATEGORIES
        .iter()
        .find(|c| c.key == key)
        .map(|c| c.label)
        .unwrap_or("其他")
}

pub fn category_color(key: &str) -> u32 {
    CATEGORIES
        .iter()
        .find(|c| c.key == key)
        .map(|c| c.color)
        .unwrap_or(0x8d99ae)
}

/// 按名称 / 发布者关键词做启发式分类；只影响侧栏分组，不影响数据本身。
pub fn classify(name: &str, publisher: &str, source: AppSource) -> &'static str {
    let hay = format!("{name} {publisher}").to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| hay.contains(w));

    if any(&[
        "visual studio",
        "vs code",
        "vscode",
        "android studio",
        "intellij",
        "pycharm",
        "webstorm",
        "clion",
        "goland",
        "rider",
        "datagrip",
        "rustrover",
        "git",
        "github",
        "gitlab",
        "docker",
        "node.js",
        "nodejs",
        "python",
        "java ",
        "jdk",
        "jre",
        "golang",
        "go programming",
        "rust",
        "cargo",
        ".net sdk",
        "dotnet",
        "sql server",
        "mysql",
        "postgres",
        "redis",
        "navicat",
        "dbeaver",
        "postman",
        "insomnia",
        "apifox",
        "jenkins",
        "unity",
        "unreal",
        "godot",
        "hbuilder",
        "cursor",
        "trae",
        "windsurf",
        "antigravity",
        "sourcetree",
        "xshell",
        "putty",
        "mobaxterm",
        "vim",
        "neovim",
        "emacs",
        "conda",
        "anaconda",
        "ffmpeg",
        "cmake",
        "llvm",
        "mingw",
        "msys",
        "cygwin",
        "developer",
        "jetbrains",
        "sublime",
        "fiddler",
        "wireshark",
    ]) {
        return "dev";
    }

    if any(&[
        "steam",
        "epic games",
        "wegame",
        "battle.net",
        "battlenet",
        "riot",
        "ubisoft",
        "uplay",
        "ea app",
        "origin",
        "gog galaxy",
        "xbox",
        "game",
        "游戏",
        "原神",
        "崩坏",
        "绝区零",
        "明日方舟",
        "鸣潮",
        "英雄联盟",
        "league of legends",
        "valorant",
        "minecraft",
        "roblox",
        "discord",
        "teamspeak",
        "tap",
        "taptap",
    ]) {
        return "game";
    }

    if any(&[
        "photoshop",
        "illustrator",
        "blender",
        "krita",
        "clip studio",
        "sai",
        "figma",
        "sketch",
        "affinity",
        "coreldraw",
        "3ds max",
        "maya",
        "cinema 4d",
        "zbrush",
        "autocad",
        "solidworks",
        "adobe",
        "design",
        "draw",
        "paint",
        "pixso",
        "axure",
        "procreate",
        "绘画",
        "设计",
        "美图",
        "pureref",
        "aseprite",
        "gimp",
        "inkscape",
        "substance",
    ]) {
        return "design";
    }

    if any(&[
        "vlc",
        "potplayer",
        "obs",
        "spotify",
        "music",
        "音乐",
        "netflix",
        "bilibili",
        "哔哩",
        "爱奇艺",
        "腾讯视频",
        "优酷",
        "剪映",
        "capcut",
        "premiere",
        "after effects",
        "davinci",
        "audition",
        "foobar",
        "mpv",
        "kodi",
        "影音",
        "player",
        "播放器",
        "直播",
        "网易云",
        "qq音乐",
        "酷狗",
        "迅雷影音",
        "格式工厂",
        "handbrake",
        "audacity",
        "foobar2000",
    ]) {
        return "media";
    }

    if source == AppSource::StoreApp {
        return "system";
    }
    "system"
}

pub fn fmt_mb(mb: u32) -> String {
    format_size_mb(mb as u64)
}

pub fn format_size_mb(mb: u64) -> String {
    if mb >= 1024 {
        format!("{:.1} GB", mb as f64 / 1024.0)
    } else {
        format!("{mb} MB")
    }
}

pub fn format_install_date(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.len() == 8 && raw.bytes().all(|b| b.is_ascii_digit()) {
        Some(format!("{}-{}-{}", &raw[0..4], &raw[4..6], &raw[6..8]))
    } else {
        None
    }
}

#[derive(Clone, Copy)]
struct ThemePreset {
    art: Palette,
    pattern: Pattern,
    accent_a: u32,
    accent_b: u32,
    icon: [u32; 2],
    icon_fg: u32,
}

const fn p(bg1: u32, bg2: u32, bg3: u32, g1: u32, g2: u32, g3: u32, line: u32) -> Palette {
    Palette {
        bg1,
        bg2,
        bg3,
        g1,
        g2,
        g3,
        line,
    }
}

const PRESETS: &[ThemePreset] = &[
    ThemePreset {
        art: p(
            0x040a13, 0x0a2340, 0x050d18, 0x35a8ff, 0x19e0d0, 0x19e0d0, 0x8bd6ff,
        ),
        pattern: Pattern::Rings,
        accent_a: 0x62c8ff,
        accent_b: 0x3b7dff,
        icon: [0x2f8fe0, 0x0d2540],
        icon_fg: 0xffffff,
    },
    ThemePreset {
        art: p(
            0x070818, 0x1a1e52, 0x0a0b20, 0x7c8cff, 0xff6ad5, 0xff6ad5, 0xaab4ff,
        ),
        pattern: Pattern::Waves,
        accent_a: 0x9ba5ff,
        accent_b: 0xe06bff,
        icon: [0x8b95ff, 0x4b55d6],
        icon_fg: 0xffffff,
    },
    ThemePreset {
        art: p(
            0x120609, 0x3b0a12, 0x15070b, 0xff3b4e, 0xff8a6b, 0xff8a6b, 0xff9aa6,
        ),
        pattern: Pattern::Vinyl,
        accent_a: 0xff5f6d,
        accent_b: 0xff9a6b,
        icon: [0xff4d5e, 0xa10f24],
        icon_fg: 0xffffff,
    },
    ThemePreset {
        art: p(
            0x051014, 0x0a2a2b, 0x061116, 0x2de2c5, 0x59c2ff, 0x59c2ff, 0x9bf7e4,
        ),
        pattern: Pattern::Bars,
        accent_a: 0x2de2c5,
        accent_b: 0x67c8ff,
        icon: [0x2de2c5, 0x0e8f83],
        icon_fg: 0x041416,
    },
    ThemePreset {
        art: p(
            0x0e0914, 0x271538, 0x0c0712, 0xffc857, 0xff7a9c, 0xff7a9c, 0xffe0a3,
        ),
        pattern: Pattern::Spotlight,
        accent_a: 0xffc857,
        accent_b: 0xff7a9c,
        icon: [0xffd166, 0xf08a1d],
        icon_fg: 0x1a1206,
    },
    ThemePreset {
        art: p(
            0x07060f, 0x191130, 0x0b0816, 0xa56bff, 0xff5fd2, 0xff5fd2, 0xc6a5ff,
        ),
        pattern: Pattern::Aperture,
        accent_a: 0xb48cff,
        accent_b: 0xff6bd6,
        icon: [0x7b4dff, 0x22123f],
        icon_fg: 0xffffff,
    },
    ThemePreset {
        art: p(
            0x040915, 0x0a2040, 0x061126, 0x2a8cff, 0x38e1ff, 0x38e1ff, 0x7ac9ff,
        ),
        pattern: Pattern::Grid,
        accent_a: 0x4cb8ff,
        accent_b: 0x7a9bff,
        icon: [0x2f9cff, 0x0b5fbe],
        icon_fg: 0xffffff,
    },
    ThemePreset {
        art: p(
            0x04111d, 0x0a2c48, 0x05131f, 0x2bb5ff, 0x16e0c8, 0x16e0c8, 0x7dd6ff,
        ),
        pattern: Pattern::Stack,
        accent_a: 0x39b8ff,
        accent_b: 0x2de2d0,
        icon: [0x2cb8ff, 0x0b5f9e],
        icon_fg: 0xffffff,
    },
    ThemePreset {
        art: p(
            0x130c0a, 0x391a10, 0x160c0b, 0xff6a3d, 0xffb347, 0xffb347, 0xffb38f,
        ),
        pattern: Pattern::Branch,
        accent_a: 0xff8a5b,
        accent_b: 0xffb347,
        icon: [0xff7548, 0xc72f1a],
        icon_fg: 0xffffff,
    },
    ThemePreset {
        art: p(
            0x07101b, 0x12263f, 0x060f19, 0xff8a3d, 0x2f8fff, 0x2f8fff, 0xffd0a1,
        ),
        pattern: Pattern::Blocks,
        accent_a: 0xff9a3d,
        accent_b: 0xffd166,
        icon: [0xff9a3d, 0xd94f00],
        icon_fg: 0xffffff,
    },
    ThemePreset {
        art: p(
            0x0a0917, 0x1b1438, 0x0c1023, 0x7b5cff, 0x22d3ee, 0x22d3ee, 0xb9a8ff,
        ),
        pattern: Pattern::Brush,
        accent_a: 0x9d7bff,
        accent_b: 0x2fd8e8,
        icon: [0x8b5cf6, 0x22d3ee],
        icon_fg: 0xffffff,
    },
    ThemePreset {
        art: p(
            0x0d0b18, 0x3d1320, 0x110b16, 0xff6a4d, 0xffc24a, 0x4aa8ff, 0xffb27a,
        ),
        pattern: Pattern::Orbit,
        accent_a: 0xff7a4d,
        accent_b: 0xffc24a,
        icon: [0xff9a3d, 0xe0452f],
        icon_fg: 0xffffff,
    },
    ThemePreset {
        art: p(
            0x05140e, 0x0c3725, 0x061a12, 0x2ee07a, 0x9bf7b6, 0x9bf7b6, 0x8cf0b0,
        ),
        pattern: Pattern::Bubbles,
        accent_a: 0x2fe08a,
        accent_b: 0x1fd6b0,
        icon: [0x2ee07a, 0x0e8a4c],
        icon_fg: 0xffffff,
    },
    ThemePreset {
        art: p(
            0x0a0c11, 0x1b2230, 0x090b10, 0xe8b24c, 0xffd98a, 0xffd98a, 0xffd98f,
        ),
        pattern: Pattern::Prism,
        accent_a: 0xe9b44c,
        accent_b: 0xffd98a,
        icon: [0x3b465c, 0x151a24],
        icon_fg: 0xffd166,
    },
];

pub fn hash64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn watermark_for(name: &str) -> String {
    let trimmed = name.trim();
    let first = trimmed.split_whitespace().next().unwrap_or(trimmed);
    let limit = if first.is_ascii() { 8 } else { 3 };
    first.chars().take(limit).collect::<String>().to_uppercase()
}

/// 根据软件名称确定性地分配一套配色、封面图案与图标颜色，保证重启后保持一致。
pub fn apply_theme(item: &mut AppItem) {
    let h = hash64(&item.name.to_lowercase());
    let preset = &PRESETS[(h as usize) % PRESETS.len()];
    item.art = preset.art;
    item.pattern = preset.pattern;
    item.accent_a = preset.accent_a;
    item.accent_b = preset.accent_b;
    item.icon = preset.icon;
    item.icon_fg = preset.icon_fg;
    item.watermark = watermark_for(&item.name);
}
