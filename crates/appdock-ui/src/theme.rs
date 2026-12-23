//! 设计 token：颜色（深色 / 浅色两套调色板，默认跟随系统）、文字样式与通用数值。
//!
//! 组件通过 `text()` / `muted()` / `overlay(..)` 等函数读取当前生效的主题；根视图每帧
//! 根据「主题模式 + 系统深浅色」调用 [`set_dark`] 切换。Hero 与软件卡片画在程序化封面
//! 上，固定使用 `ART_*` 深色底文字/装饰色，不随页面主题翻转。

use std::cell::Cell;

use appdock_core::plugins::PluginPalette;
use rune::tok::motion as motion_tok;
use rune::tok::TextStyle;
use rune::{Beat, Color, Curve, Easing, LoopSpec, Sequence, SpringPair, Transition};

/* ---------------- 调色板 ---------------- */

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: u32,
    pub topbar: u32,
    pub sidebar: u32,
    pub drawer_bg: u32,
    pub drawer_bg_deep: u32,
    pub modal_bg: u32,
    pub modal_bg_deep: u32,
    pub toast_bg: u32,
    pub text: u32,
    pub text_2: u32,
    pub muted: u32,
    pub ink: u32,
    pub accent: u32,
    pub accent_2: u32,
    pub warn: u32,
    pub warn_soft: u32,
    pub ok: u32,
    pub ok_soft: u32,
    pub danger: u32,
    pub danger_soft: u32,
    /// 表面叠加色（深色主题为白色，浅色主题为墨色）。
    pub overlay_rgb: u32,
    pub overlay_gain: f32,
    /// 覆盖层遮罩（抽屉/弹窗背景压暗）。
    pub scrim: u32,
    pub scrim_gain: f32,
}

impl From<&PluginPalette> for Palette {
    fn from(p: &PluginPalette) -> Self {
        Self {
            bg: p.bg,
            topbar: p.topbar,
            sidebar: p.sidebar,
            drawer_bg: p.drawer_bg,
            drawer_bg_deep: p.drawer_bg_deep,
            modal_bg: p.modal_bg,
            modal_bg_deep: p.modal_bg_deep,
            toast_bg: p.toast_bg,
            text: p.text,
            text_2: p.text_2,
            muted: p.muted,
            ink: p.ink,
            accent: p.accent,
            accent_2: p.accent_2,
            warn: p.warn,
            warn_soft: p.warn_soft,
            ok: p.ok,
            ok_soft: p.ok_soft,
            danger: p.danger,
            danger_soft: p.danger_soft,
            overlay_rgb: p.overlay_rgb,
            overlay_gain: p.overlay_gain,
            scrim: p.scrim,
            scrim_gain: p.scrim_gain,
        }
    }
}

/// 可选配色主题；每个主题都有深色 / 浅色两套调色板。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorTheme {
    Graphite,
    Ocean,
    Forest,
    Amber,
    Rose,
    Github,
}

impl ColorTheme {
    pub const ALL: [ColorTheme; 6] = [
        ColorTheme::Github,
        ColorTheme::Graphite,
        ColorTheme::Ocean,
        ColorTheme::Forest,
        ColorTheme::Amber,
        ColorTheme::Rose,
    ];

    pub fn index(self) -> usize {
        match self {
            ColorTheme::Graphite => 0,
            ColorTheme::Ocean => 1,
            ColorTheme::Forest => 2,
            ColorTheme::Amber => 3,
            ColorTheme::Rose => 4,
            ColorTheme::Github => 5,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            ColorTheme::Graphite => "graphite",
            ColorTheme::Ocean => "ocean",
            ColorTheme::Forest => "forest",
            ColorTheme::Amber => "amber",
            ColorTheme::Rose => "rose",
            ColorTheme::Github => "github",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "graphite" => Some(ColorTheme::Graphite),
            "ocean" => Some(ColorTheme::Ocean),
            "forest" => Some(ColorTheme::Forest),
            "amber" => Some(ColorTheme::Amber),
            "rose" => Some(ColorTheme::Rose),
            "github" => Some(ColorTheme::Github),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ColorTheme::Graphite => "石墨",
            ColorTheme::Ocean => "深海",
            ColorTheme::Forest => "松林",
            ColorTheme::Amber => "暖阳",
            ColorTheme::Rose => "暮云",
            ColorTheme::Github => "GitHub",
        }
    }

    pub fn desc(self) -> &'static str {
        match self {
            ColorTheme::Graphite => "中性极简，适合长时间使用",
            ColorTheme::Ocean => "冷调蓝青，清爽通透",
            ColorTheme::Forest => "自然绿意，沉稳护眼",
            ColorTheme::Amber => "暖调琥珀，温和舒适",
            ColorTheme::Rose => "紫粉暮色，柔和灵动",
            ColorTheme::Github => "GitHub Desktop 风格：浅色面板 + 深色标题栏 + GitHub 蓝",
        }
    }

    /// 设置面板中的主题预览色：背景、表面、强调色。
    pub fn preview(self, dark: bool) -> (u32, u32, u32) {
        if self == ColorTheme::Github {
            return if dark {
                (0x0d1117, 0x161b22, 0x58a6ff)
            } else {
                (0xf6f8fa, 0x24292f, 0x0969da)
            };
        }
        let p = if dark {
            DARK_THEMES[self.index()]
        } else {
            LIGHT_THEMES[self.index()]
        };
        (p.bg, p.topbar, p.accent)
    }
}

pub const DARK_THEMES: [Palette; 6] = [
    // Graphite：中性石墨
    Palette {
        bg: 0x0d0f13,
        topbar: 0x111419,
        sidebar: 0x0b0d11,
        drawer_bg: 0x13161c,
        drawer_bg_deep: 0x0e1116,
        modal_bg: 0x181c24,
        modal_bg_deep: 0x11151b,
        toast_bg: 0x13171e,
        text: 0xf1f4f8,
        text_2: 0xb6bfcc,
        muted: 0x78828f,
        ink: 0x0a0c10,
        accent: 0x3b82f6,
        accent_2: 0x6366f1,
        warn: 0xffb44a,
        warn_soft: 0xffd08a,
        ok: 0x5be39b,
        ok_soft: 0x86efb4,
        danger: 0xff6178,
        danger_soft: 0xff9ba8,
        overlay_rgb: 0xffffff,
        overlay_gain: 1.0,
        scrim: 0x040506,
        scrim_gain: 1.0,
    },
    // Ocean：深海蓝青
    Palette {
        bg: 0x06111a,
        topbar: 0x091927,
        sidebar: 0x07141f,
        drawer_bg: 0x0a1c2c,
        drawer_bg_deep: 0x081724,
        modal_bg: 0x10263a,
        modal_bg_deep: 0x0a1b2c,
        toast_bg: 0x0c2030,
        text: 0xeaf4fb,
        text_2: 0xaec8da,
        muted: 0x6c89a0,
        ink: 0x06131f,
        accent: 0x38bdf8,
        accent_2: 0x3b82f6,
        warn: 0xffb44a,
        warn_soft: 0xffd08a,
        ok: 0x5be39b,
        ok_soft: 0x86efb4,
        danger: 0xff6178,
        danger_soft: 0xff9ba8,
        overlay_rgb: 0xffffff,
        overlay_gain: 1.0,
        scrim: 0x020a12,
        scrim_gain: 1.0,
    },
    // Forest：松林绿
    Palette {
        bg: 0x07110d,
        topbar: 0x0b1913,
        sidebar: 0x091510,
        drawer_bg: 0x0d1e17,
        drawer_bg_deep: 0x0a1812,
        modal_bg: 0x11251b,
        modal_bg_deep: 0x0c1c15,
        toast_bg: 0x0f2119,
        text: 0xe9f5ef,
        text_2: 0xafcabb,
        muted: 0x6d8b7a,
        ink: 0x07130d,
        accent: 0x34d399,
        accent_2: 0x22c55e,
        warn: 0xffb44a,
        warn_soft: 0xffd08a,
        ok: 0x5be39b,
        ok_soft: 0x86efb4,
        danger: 0xff6178,
        danger_soft: 0xff9ba8,
        overlay_rgb: 0xffffff,
        overlay_gain: 1.0,
        scrim: 0x020806,
        scrim_gain: 1.0,
    },
    // Amber：暖阳橙
    Palette {
        bg: 0x120e08,
        topbar: 0x1b140c,
        sidebar: 0x16110a,
        drawer_bg: 0x1f170f,
        drawer_bg_deep: 0x1a130c,
        modal_bg: 0x2b2016,
        modal_bg_deep: 0x1e160f,
        toast_bg: 0x221810,
        text: 0xf7f0e5,
        text_2: 0xd0bda5,
        muted: 0x927d66,
        ink: 0x170f07,
        accent: 0xf59e0b,
        accent_2: 0xfb923c,
        warn: 0xffb44a,
        warn_soft: 0xffd08a,
        ok: 0x5be39b,
        ok_soft: 0x86efb4,
        danger: 0xff6178,
        danger_soft: 0xff9ba8,
        overlay_rgb: 0xffffff,
        overlay_gain: 1.0,
        scrim: 0x0a0603,
        scrim_gain: 1.0,
    },
    // Rose：暮云紫
    Palette {
        bg: 0x0c0a14,
        topbar: 0x141020,
        sidebar: 0x100d19,
        drawer_bg: 0x171326,
        drawer_bg_deep: 0x120f1e,
        modal_bg: 0x201a34,
        modal_bg_deep: 0x151126,
        toast_bg: 0x181327,
        text: 0xf2eefb,
        text_2: 0xc2b7d9,
        muted: 0x83769d,
        ink: 0x0e0a18,
        accent: 0xc084fc,
        accent_2: 0xf472b6,
        warn: 0xffb44a,
        warn_soft: 0xffd08a,
        ok: 0x5be39b,
        ok_soft: 0x86efb4,
        danger: 0xff6178,
        danger_soft: 0xff9ba8,
        overlay_rgb: 0xffffff,
        overlay_gain: 1.0,
        scrim: 0x05030a,
        scrim_gain: 1.0,
    },
    // GitHub Dark
    Palette {
        bg: 0x0d1117,
        topbar: 0x161b22,
        sidebar: 0x010409,
        drawer_bg: 0x161b22,
        drawer_bg_deep: 0x0d1117,
        modal_bg: 0x161b22,
        modal_bg_deep: 0x0d1117,
        toast_bg: 0x161b22,
        text: 0xe6edf3,
        text_2: 0xc9d1d9,
        muted: 0x8b949e,
        ink: 0x010409,
        accent: 0x2f81f7,
        accent_2: 0x58a6ff,
        warn: 0xd29922,
        warn_soft: 0xe3b341,
        ok: 0x3fb950,
        ok_soft: 0x56d364,
        danger: 0xf85149,
        danger_soft: 0xff7b72,
        overlay_rgb: 0xffffff,
        overlay_gain: 1.0,
        scrim: 0x010409,
        scrim_gain: 1.0,
    },
];

pub const LIGHT_THEMES: [Palette; 6] = [
    // Graphite：中性石墨
    Palette {
        bg: 0xf3f5f8,
        topbar: 0xffffff,
        sidebar: 0xf7f9fc,
        drawer_bg: 0xffffff,
        drawer_bg_deep: 0xf0f3f7,
        modal_bg: 0xffffff,
        modal_bg_deep: 0xf2f5f9,
        toast_bg: 0xffffff,
        text: 0x10161f,
        text_2: 0x3d4858,
        muted: 0x6a7482,
        ink: 0x0b1220,
        accent: 0x2563eb,
        accent_2: 0x4f46e5,
        warn: 0xc9780b,
        warn_soft: 0x8f5608,
        ok: 0x149966,
        ok_soft: 0x0c7450,
        danger: 0xd93b54,
        danger_soft: 0xb31d3a,
        overlay_rgb: 0x101828,
        overlay_gain: 1.22,
        scrim: 0x0b1220,
        scrim_gain: 0.55,
    },
    // Ocean：深海蓝青
    Palette {
        bg: 0xedf5fb,
        topbar: 0xffffff,
        sidebar: 0xf4f9fd,
        drawer_bg: 0xffffff,
        drawer_bg_deep: 0xe9f3fb,
        modal_bg: 0xffffff,
        modal_bg_deep: 0xedf5fc,
        toast_bg: 0xffffff,
        text: 0x0b2234,
        text_2: 0x33506a,
        muted: 0x5d7a92,
        ink: 0x06131f,
        accent: 0x0284c7,
        accent_2: 0x2563eb,
        warn: 0xc9780b,
        warn_soft: 0x8f5608,
        ok: 0x149966,
        ok_soft: 0x0c7450,
        danger: 0xd93b54,
        danger_soft: 0xb31d3a,
        overlay_rgb: 0x0b2236,
        overlay_gain: 1.22,
        scrim: 0x061421,
        scrim_gain: 0.55,
    },
    // Forest：松林绿
    Palette {
        bg: 0xeff7f2,
        topbar: 0xffffff,
        sidebar: 0xf5fbf7,
        drawer_bg: 0xffffff,
        drawer_bg_deep: 0xeaf5ee,
        modal_bg: 0xffffff,
        modal_bg_deep: 0xeff7f2,
        toast_bg: 0xffffff,
        text: 0x0f2519,
        text_2: 0x345443,
        muted: 0x5e7d6c,
        ink: 0x08140d,
        accent: 0x10b981,
        accent_2: 0x0d9488,
        warn: 0xc9780b,
        warn_soft: 0x8f5608,
        ok: 0x149966,
        ok_soft: 0x0c7450,
        danger: 0xd93b54,
        danger_soft: 0xb31d3a,
        overlay_rgb: 0x0c2316,
        overlay_gain: 1.2,
        scrim: 0x040f09,
        scrim_gain: 0.55,
    },
    // Amber：暖阳橙
    Palette {
        bg: 0xfaf4ec,
        topbar: 0xffffff,
        sidebar: 0xfdf9f3,
        drawer_bg: 0xffffff,
        drawer_bg_deep: 0xf6eee3,
        modal_bg: 0xffffff,
        modal_bg_deep: 0xf8f1e7,
        toast_bg: 0xffffff,
        text: 0x2a1c0d,
        text_2: 0x594631,
        muted: 0x8a745d,
        ink: 0x1b1208,
        accent: 0xd97706,
        accent_2: 0xea580c,
        warn: 0xc9780b,
        warn_soft: 0x8f5608,
        ok: 0x149966,
        ok_soft: 0x0c7450,
        danger: 0xd93b54,
        danger_soft: 0xb31d3a,
        overlay_rgb: 0x2a1c0e,
        overlay_gain: 1.18,
        scrim: 0x1a1008,
        scrim_gain: 0.55,
    },
    // Rose：暮云紫
    Palette {
        bg: 0xf6f3fb,
        topbar: 0xffffff,
        sidebar: 0xfaf8fd,
        drawer_bg: 0xffffff,
        drawer_bg_deep: 0xf1ecfa,
        modal_bg: 0xffffff,
        modal_bg_deep: 0xf5f1fc,
        toast_bg: 0xffffff,
        text: 0x1c1430,
        text_2: 0x4a3d65,
        muted: 0x776a90,
        ink: 0x120b20,
        accent: 0x9333ea,
        accent_2: 0xdb2777,
        warn: 0xc9780b,
        warn_soft: 0x8f5608,
        ok: 0x149966,
        ok_soft: 0x0c7450,
        danger: 0xd93b54,
        danger_soft: 0xb31d3a,
        overlay_rgb: 0x1c1430,
        overlay_gain: 1.2,
        scrim: 0x0e0818,
        scrim_gain: 0.55,
    },
    // GitHub Light
    Palette {
        bg: 0xf6f8fa,
        topbar: 0xffffff,
        sidebar: 0xf6f8fa,
        drawer_bg: 0xffffff,
        drawer_bg_deep: 0xf6f8fa,
        modal_bg: 0xffffff,
        modal_bg_deep: 0xf6f8fa,
        toast_bg: 0xffffff,
        text: 0x1f2328,
        text_2: 0x424a53,
        muted: 0x656d76,
        ink: 0x1f2328,
        accent: 0x0969da,
        accent_2: 0x218bff,
        warn: 0x9a6700,
        warn_soft: 0x7d4e00,
        ok: 0x1a7f37,
        ok_soft: 0x116329,
        danger: 0xcf222e,
        danger_soft: 0xa40e26,
        overlay_rgb: 0x1f2328,
        overlay_gain: 1.5,
        scrim: 0x1f2328,
        scrim_gain: 0.5,
    },
];

/// 面板 / 卡片等界面表面的纯色底（不含界面透明度，用于徽标描边 / 遮挡等必须不透明的场景）。
fn panel_bg_raw() -> Color {
    if !custom_active() && color_theme() == ColorTheme::Github {
        hex(if is_dark() { 0x161b22 } else { 0xffffff })
    } else {
        hex(pal().topbar)
    }
}

pub fn panel_bg_solid() -> Color {
    panel_bg_raw()
}

/// 面板 / 卡片表面色，随设置中的「界面不透明度」一起透出壁纸。
pub fn panel_bg() -> Color {
    ui_surface(panel_bg_raw(), 1.0)
}

fn panel_muted_bg_raw() -> Color {
    if !custom_active() && color_theme() == ColorTheme::Github {
        hex(if is_dark() { 0x21262d } else { 0xf6f8fa })
    } else {
        hex(pal().sidebar)
    }
}

pub fn panel_muted_bg_solid() -> Color {
    panel_muted_bg_raw()
}

pub fn panel_muted_bg() -> Color {
    ui_surface(panel_muted_bg_raw(), 1.0)
}

/// 标题栏表面色：GitHub 浅色主题下为截图中的深灰蓝标题条。
fn header_bg_raw() -> Color {
    if !custom_active() && color_theme() == ColorTheme::Github {
        hex(if is_dark() { 0x161b22 } else { 0x24292f })
    } else if is_dark() {
        hex(pal().topbar)
    } else {
        hex(pal().sidebar)
    }
}

pub fn header_bg() -> Color {
    ui_surface(header_bg_raw(), 1.0)
}

pub fn header_text() -> Color {
    if !custom_active() && color_theme() == ColorTheme::Github && !is_dark() {
        hex(0xffffff)
    } else {
        hex(pal().text)
    }
}

pub fn header_muted() -> Color {
    if !custom_active() && color_theme() == ColorTheme::Github {
        hex(if is_dark() { 0x8b949e } else { 0xc9d1d9 })
    } else {
        hex(pal().muted)
    }
}

/// 卡片表面 / 边框 / 阴影统一 token（控制台卡片、面板等）。
pub fn card_bg() -> Color {
    panel_bg()
}

pub fn card_bg_solid() -> Color {
    panel_bg_solid()
}

pub fn card_border() -> Color {
    overlay(0.10)
}

pub fn card_shadow() -> Color {
    black(if is_dark() { 0.32 } else { 0.07 })
}

pub fn card_shadow_soft() -> Color {
    black(if is_dark() { 0.26 } else { 0.05 })
}

/// 兼容旧代码的默认主题别名（石墨）。
pub const DARK: Palette = DARK_THEMES[0];
pub const LIGHT: Palette = LIGHT_THEMES[0];

/// 界面不透明度可调范围与默认值（由设置页「界面不透明度」控制）。
pub const MIN_UI_OPACITY: f32 = 0.35;
pub const DEFAULT_UI_OPACITY: f32 = 0.80;

thread_local! {
    static DARK_MODE: Cell<bool> = const { Cell::new(true) };
    static COLOR_THEME: Cell<ColorTheme> = const { Cell::new(ColorTheme::Graphite) };
    static CUSTOM_DARK: Cell<Option<Palette>> = const { Cell::new(None) };
    static CUSTOM_LIGHT: Cell<Option<Palette>> = const { Cell::new(None) };
    static UI_OPACITY: Cell<f32> = const { Cell::new(DEFAULT_UI_OPACITY) };
}

/// 设置当前界面不透明度（0.35~1.0）；根视图每帧从偏好同步一次。
pub fn set_ui_opacity(value: f32) {
    let value = if value.is_finite() {
        value.clamp(MIN_UI_OPACITY, 1.0)
    } else {
        DEFAULT_UI_OPACITY
    };
    UI_OPACITY.with(|c| c.set(value));
}

pub fn ui_opacity() -> f32 {
    UI_OPACITY.with(|c| c.get())
}

/// 将表面色按「基础透明度 × 界面不透明度」转为带 alpha 的颜色。
#[inline]
pub fn ui_surface(color: Color, base_alpha: f32) -> Color {
    color.alpha((base_alpha * ui_opacity()).clamp(0.0, 1.0))
}

/// 切换当前线程渲染使用的调色板（根视图每帧调用一次）。
pub fn set_dark(dark: bool) {
    DARK_MODE.with(|c| c.set(dark));
}

pub fn set_theme(theme: ColorTheme, dark: bool) {
    set_active_theme(theme, dark, None);
}

/// 根视图每帧调用：`builtin` 是内置配色（插件主题不可用时的回退），
/// `custom` 为当前生效的插件主题 `(dark, light)` 调色板。
pub fn set_active_theme(builtin: ColorTheme, dark: bool, custom: Option<(Palette, Palette)>) {
    COLOR_THEME.with(|c| c.set(builtin));
    DARK_MODE.with(|c| c.set(dark));
    let (custom_dark, custom_light) = match custom {
        Some((dark_palette, light_palette)) => (Some(dark_palette), Some(light_palette)),
        None => (None, None),
    };
    CUSTOM_DARK.with(|c| c.set(custom_dark));
    CUSTOM_LIGHT.with(|c| c.set(custom_light));
}

fn custom_active() -> bool {
    CUSTOM_DARK.with(|c| c.get().is_some())
}

pub fn color_theme() -> ColorTheme {
    COLOR_THEME.with(|c| c.get())
}

pub fn is_dark() -> bool {
    DARK_MODE.with(|c| c.get())
}

fn pal() -> Palette {
    let custom = if is_dark() {
        CUSTOM_DARK.with(|c| c.get())
    } else {
        CUSTOM_LIGHT.with(|c| c.get())
    };
    if let Some(palette) = custom {
        return palette;
    }
    let theme = color_theme();
    if is_dark() {
        DARK_THEMES[theme.index()]
    } else {
        LIGHT_THEMES[theme.index()]
    }
}

/// 当前主题的强调色。
pub fn accent() -> Color {
    hex(pal().accent)
}

/// 当前主题的辅助强调色（用于渐变、次要高亮）。
pub fn accent_2() -> Color {
    hex(pal().accent_2)
}

pub fn accent_a(alpha: f32) -> Color {
    accent().alpha(alpha)
}

/* ---------------- 基础工具 ---------------- */

#[inline]
pub fn hex(v: u32) -> Color {
    Color::srgb(v)
}

#[inline]
pub fn a(v: u32, alpha: f32) -> Color {
    Color::srgb(v).alpha(alpha)
}

/// 纯白（用于封面/主视觉上的文字与装饰）。
#[inline]
pub fn white(alpha: f32) -> Color {
    Color::WHITE.alpha(alpha)
}

#[inline]
pub fn black(alpha: f32) -> Color {
    Color::BLACK.alpha(alpha)
}

/// 表面叠加色：深色主题为白色，浅色主题为墨色。
#[inline]
pub fn overlay(alpha: f32) -> Color {
    let p = pal();
    Color::srgb(p.overlay_rgb).alpha((alpha * p.overlay_gain).clamp(0.0, 1.0))
}

#[inline]
pub fn scrim(alpha: f32) -> Color {
    let p = pal();
    Color::srgb(p.scrim).alpha((alpha * p.scrim_gain).clamp(0.0, 1.0))
}

#[inline]
pub fn mix(a_c: Color, b_c: Color, t: f32) -> Color {
    a_c.mix(b_c, t)
}

/* ---------------- 语义色（随主题变化） ---------------- */

pub fn bg() -> Color {
    hex(pal().bg)
}

pub fn topbar_bg() -> Color {
    hex(pal().topbar)
}

pub fn sidebar_bg() -> Color {
    hex(pal().sidebar)
}

pub fn drawer_bg() -> Color {
    hex(pal().drawer_bg)
}

pub fn drawer_bg_deep() -> Color {
    ui_surface(hex(pal().drawer_bg_deep), 1.0)
}

pub fn modal_bg_solid() -> Color {
    hex(pal().modal_bg)
}

pub fn modal_bg() -> Color {
    ui_surface(modal_bg_solid(), 1.0)
}

pub fn modal_bg_deep_solid() -> Color {
    hex(pal().modal_bg_deep)
}

pub fn modal_bg_deep() -> Color {
    ui_surface(modal_bg_deep_solid(), 1.0)
}

/// 浮层（下拉菜单 / 右键菜单 / Toast 等）底色：比普通面板更不透明，避免透出下层文字造成重叠；
/// 配合 `El::backdrop_blur` 使用形成磨砂玻璃效果。
pub fn floating_bg() -> Color {
    modal_bg_solid().alpha((0.58 + 0.42 * ui_opacity()).clamp(0.0, 1.0))
}

pub fn toast_bg() -> Color {
    ui_surface(hex(pal().toast_bg), 1.0)
}

pub fn foreground() -> Color {
    hex(pal().text)
}

pub fn text2() -> Color {
    hex(pal().text_2)
}

pub fn muted() -> Color {
    hex(pal().muted)
}

pub fn ink() -> Color {
    hex(pal().ink)
}

pub fn warn() -> Color {
    hex(pal().warn)
}

pub fn warn_soft() -> Color {
    hex(pal().warn_soft)
}

pub fn ok() -> Color {
    hex(pal().ok)
}

pub fn ok_soft() -> Color {
    hex(pal().ok_soft)
}

pub fn danger() -> Color {
    hex(pal().danger)
}

pub fn danger_soft() -> Color {
    hex(pal().danger_soft)
}

pub fn warn_a(alpha: f32) -> Color {
    hex(pal().warn).alpha(alpha)
}

pub fn ok_a(alpha: f32) -> Color {
    hex(pal().ok).alpha(alpha)
}

pub fn danger_a(alpha: f32) -> Color {
    hex(pal().danger).alpha(alpha)
}

/* ---------------- 封面 / 卡片固定使用的深色系颜色 ---------------- */

pub const ART_TEXT: u32 = 0xeef2f8;
pub const ART_TEXT_2: u32 = 0xb3bdcd;
pub const ART_MUTED: u32 = 0x8a96a8;
pub const ART_INK: u32 = 0x06101a;
pub const ART_WARN: u32 = 0xffb44a;
pub const ART_WARN_SOFT: u32 = 0xffd08a;
pub const ART_OK: u32 = 0x5be39b;
pub const ART_OK_SOFT: u32 = 0x86efb4;
pub const ART_DANGER: u32 = 0xff6178;
pub const ART_DANGER_SOFT: u32 = 0xff9ba8;

/* ---------------- 响应式窗口尺寸 ---------------- */

/// 当前窗口的逻辑尺寸（点），供弹窗按可用窗口做尺寸夹取。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
}

impl Viewport {
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    /// 全屏模式整页缩放系数：以常用桌面窗口 1440×900 为基准放大整套现有 UI，
    /// 让大屏下字号、图标与卡片同步变大，同时保留同一套页面布局。
    pub fn fullscreen_zoom(self) -> f32 {
        if !self.width.is_finite() || !self.height.is_finite() {
            return 1.0;
        }
        (self.width / 1440.0)
            .min(self.height / 900.0)
            .clamp(1.0, 2.4)
    }

    /// 窗口较小时收紧弹窗距窗口边缘的安全边距。
    pub fn is_compact(self) -> bool {
        self.width < 980.0 || self.height < 680.0
    }

    pub fn margin(self) -> f32 {
        if self.is_compact() { 12.0 } else { 24.0 }
    }

    /// 按首选尺寸夹取弹窗：永远不超过窗口减去两侧安全边距。
    pub fn fit_dialog(self, preferred_w: f32, preferred_h: f32) -> (f32, f32) {
        let pad = self.margin() * 2.0;
        let w = preferred_w.min((self.width - pad).max(120.0));
        let h = preferred_h.min((self.height - pad).max(120.0));
        (w, h)
    }

    pub fn fit_width(self, preferred_w: f32) -> f32 {
        let pad = self.margin() * 2.0;
        preferred_w.min((self.width - pad).max(120.0))
    }

    pub fn fit_height(self, preferred_h: f32) -> f32 {
        let pad = self.margin() * 2.0;
        preferred_h.min((self.height - pad).max(120.0))
    }
}

/// 系统壁纸的中性遮罩透明度：只由背景设置（壁纸档位 / 柔和清透）决定，
/// 不读取明暗或配色主题，保证切换主题时背景完全不变。
/// 壁纸层固定用中性黑色叠加，遮罩强度比早期深色主题版本明显降低。
pub fn wallpaper_veil_alpha(variant: u8, soft: bool) -> f32 {
    match (variant, soft) {
        (1, false) => 0.0,
        (_, true) => 0.30,
        _ => 0.14,
    }
}

/* ---------------- 动效 token ---------------- */

/// 指针悬停进入曲线：轻快、不拖手。
pub const HOVER_IN: Curve = Curve::tween(0.12, Easing::EASE_OUT);
/// 指针悬停离开曲线。
pub const HOVER_OUT: Curve = Curve::tween(0.09, Easing::EASE_IN);
/// 按压下沉曲线。
pub const PRESS_IN: Curve = Curve::tween(0.06, Easing::EASE_OUT);
/// 松手回弹曲线。
pub const PRESS_OUT: Curve = Curve::tween(0.16, Easing::EASE_OUT);

/// 默认状态切换弹簧（与 Rune 默认 token 一致）。
pub const SPRING_SETTLE: SpringPair = motion_tok::pair::SETTLE;
/// 小控件 / 页面切换的快速弹簧。
pub const SPRING_SNAP: SpringPair = motion_tok::pair::SNAP;
/// 大面板滑入（抽屉、设置、底部面板）。
pub const SPRING_GLIDE: SpringPair = motion_tok::pair::GLIDE;
/// 确认 / 弹窗的回弹弹簧。
pub const SPRING_POP: SpringPair = motion_tok::pair::POP;

/// 浮层遮罩：快速淡入淡出。
pub fn overlay_fade() -> Transition {
    Transition::opacity().springs(SPRING_SNAP)
}

/// 居中弹窗卡片：轻微上浮 + 放大 + 淡入。
pub fn modal_transition() -> Transition {
    Transition::offset(0.0, 12.0)
        .combined(Transition::scale(0.96))
        .combined(Transition::opacity())
        .springs(SPRING_POP)
}

/// 右侧滑入面板（更新中心 / 设置）：从右侧滑入，保持不透明，避免后面内容透出。
pub fn side_panel_transition() -> Transition {
    Transition::offset(34.0, 0.0).springs(SPRING_GLIDE)
}

/// 底部上滑面板（添加小部件）：从底部滑入，保持不透明。
pub fn bottom_sheet_transition() -> Transition {
    Transition::offset(0.0, 46.0).springs(SPRING_GLIDE)
}

/// 下拉菜单：轻微下移展开。
pub fn menu_transition() -> Transition {
    Transition::offset(0.0, -6.0)
        .combined(Transition::scale(0.97))
        .combined(Transition::opacity())
        .springs(SPRING_SNAP)
}

/// 页面 / 列表项切换：轻微上浮 + 淡入。
pub fn rise_transition() -> Transition {
    Transition::offset(0.0, 8.0)
        .combined(Transition::opacity())
        .springs(SPRING_SNAP)
}

/// Toast 入场：从下方轻轻浮起（只播放一次，结束停在最终位置）。
pub const TOAST_IN_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).translate(0.0, 12.0).scale(0.97),
    Beat::new(0.24)
        .opacity(1.0)
        .translate(0.0, 0.0)
        .scale(1.0)
        .easing(Easing::EASE_OUT),
];

/// 一次性浮入序列的便捷构造。
pub fn toast_in_sequence() -> Sequence {
    Sequence::new(TOAST_IN_BEATS)
}

/// Toast 退场：轻微下滑并淡出（由 Toast 栈的 `child_exit` 触发）。
pub fn toast_exit_transition() -> Transition {
    Transition::offset(0.0, 10.0).combined(Transition::opacity())
}

pub const TOAST_EXIT_CURVE: Curve = Curve::tween(0.16, Easing::EASE_IN);

/// 小坞待机呼吸循环（约 3.2s）：轻微上下漂浮 + 缩放 + 极轻摆动。
pub const MASCOT_IDLE_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(1.0).translate(0.0, 0.0).scale(1.0).rotate(0.0),
    Beat::new(0.8)
        .opacity(1.0)
        .translate(0.0, -3.0)
        .scale(1.012)
        .rotate(0.01)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(1.6).opacity(1.0).translate(0.0, 0.0).scale(1.0).rotate(0.0).easing(Easing::EASE_IN_OUT),
    Beat::new(2.4)
        .opacity(1.0)
        .translate(0.0, -3.0)
        .scale(1.012)
        .rotate(-0.01)
        .easing(Easing::EASE_IN_OUT),
    Beat::new(3.2).opacity(1.0).translate(0.0, 0.0).scale(1.0).rotate(0.0).easing(Easing::EASE_IN_OUT),
];

/// 待机呼吸是无限循环；`Sequence` 默认只播一次并停在末帧，必须加 `.repeating()`。
pub fn mascot_idle_loop() -> LoopSpec {
    LoopSpec::sequence(Sequence::new(MASCOT_IDLE_BEATS).repeating())
}

/// 小坞悬停挥手 4 帧循环（每帧 0.18s，周期 0.72s）：帧序 1 → 2 → 3 → 2。
/// 每帧一层图片，用透明度硬切实现逐帧动画；Reduce Motion 下由 Rune 自动停在首帧（帧 1）。
const MASCOT_WAVE_L1_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(1.0).easing(Easing::LINEAR),
    Beat::new(0.179).opacity(1.0).easing(Easing::LINEAR),
    Beat::new(0.18).opacity(0.0).easing(Easing::LINEAR),
    Beat::new(0.72).opacity(0.0).easing(Easing::LINEAR),
];

const MASCOT_WAVE_L2_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).easing(Easing::LINEAR),
    Beat::new(0.179).opacity(0.0).easing(Easing::LINEAR),
    Beat::new(0.18).opacity(1.0).easing(Easing::LINEAR),
    Beat::new(0.359).opacity(1.0).easing(Easing::LINEAR),
    Beat::new(0.36).opacity(0.0).easing(Easing::LINEAR),
    Beat::new(0.539).opacity(0.0).easing(Easing::LINEAR),
    Beat::new(0.54).opacity(1.0).easing(Easing::LINEAR),
    Beat::new(0.719).opacity(1.0).easing(Easing::LINEAR),
    Beat::new(0.72).opacity(0.0).easing(Easing::LINEAR),
];

const MASCOT_WAVE_L3_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).easing(Easing::LINEAR),
    Beat::new(0.359).opacity(0.0).easing(Easing::LINEAR),
    Beat::new(0.36).opacity(1.0).easing(Easing::LINEAR),
    Beat::new(0.539).opacity(1.0).easing(Easing::LINEAR),
    Beat::new(0.54).opacity(0.0).easing(Easing::LINEAR),
    Beat::new(0.72).opacity(0.0).easing(Easing::LINEAR),
];

/// 取挥手帧 `frame`（1/2/3）的循环透明度轨道。
pub fn mascot_wave_loop(frame: usize) -> LoopSpec {
    let beats = match frame {
        1 => MASCOT_WAVE_L1_BEATS,
        2 => MASCOT_WAVE_L2_BEATS,
        _ => MASCOT_WAVE_L3_BEATS,
    };
    LoopSpec::sequence(Sequence::new(beats).repeating())
}

/// 贴边收起的小坞被悬停唤醒、全身像展开时的一次性轻弹（约 0.34s）。
pub const MASCOT_PEEK_BEATS: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).rotate(0.0).scale(0.90),
    Beat::new(0.10).opacity(1.0).rotate(-0.045).scale(1.025),
    Beat::new(0.20).opacity(1.0).rotate(0.03).scale(0.995),
    Beat::new(0.27).opacity(1.0).rotate(-0.015).scale(1.004),
    Beat::new(0.34).opacity(1.0).rotate(0.0).scale(1.0).easing(Easing::EASE_OUT),
];

pub fn mascot_peek_wake() -> Sequence {
    Sequence::new(MASCOT_PEEK_BEATS)
}

/* ---------------- 文字样式 ---------------- */

pub const T_BRAND: TextStyle = TextStyle::new(19.0, 800.0).tracking(0.6);
pub const T_BRAND_SUB: TextStyle = TextStyle::new(9.5, 700.0).tracking(2.4);
pub const T_DEMO: TextStyle = TextStyle::new(9.5, 800.0).tracking(1.2);
pub const T_NAV: TextStyle = TextStyle::new(13.0, 600.0);
pub const T_BADGE: TextStyle = TextStyle::new(10.5, 700.0);
pub const T_SEARCH: TextStyle = TextStyle::new(12.5, 500.0);
pub const T_KBD: TextStyle = TextStyle::new(10.0, 600.0);
pub const T_BTN: TextStyle = TextStyle::new(12.5, 600.0);
pub const T_SMALL: TextStyle = TextStyle::new(11.5, 600.0);
pub const T_MICRO: TextStyle = TextStyle::new(10.5, 500.0);
pub const T_AVATAR: TextStyle = TextStyle::new(14.0, 800.0);

pub const T_SIDE_LABEL: TextStyle = TextStyle::new(10.5, 800.0).tracking(1.8);
pub const T_SIDE_ITEM: TextStyle = TextStyle::new(13.5, 600.0);
pub const T_SIDE_COUNT: TextStyle = TextStyle::new(11.0, 700.0);
pub const T_STORAGE_LABEL: TextStyle = TextStyle::new(11.0, 700.0).tracking(0.5);
pub const T_STORAGE_VALUE: TextStyle = TextStyle::new(15.0, 800.0);

pub const T_HERO_TITLE: TextStyle = TextStyle::new(44.0, 800.0).tracking(-0.5);
pub const T_HERO_SUB: TextStyle = TextStyle::new(10.5, 800.0).tracking(2.0);
pub const T_VER: TextStyle = TextStyle::new(11.5, 700.0);
pub const T_NOTE: TextStyle = TextStyle::new(11.5, 700.0);
pub const T_HERO_DESC: TextStyle = TextStyle::new(14.0, 400.0).lh(24.5);
pub const T_TAG: TextStyle = TextStyle::new(11.0, 600.0);
pub const T_STAT_LABEL: TextStyle = TextStyle::new(10.0, 700.0).tracking(1.2);
pub const T_STAT_VALUE: TextStyle = TextStyle::new(13.5, 600.0);
pub const T_GHOST: TextStyle = TextStyle::new(12.0, 600.0);
pub const T_CTA: TextStyle = TextStyle::new(18.0, 800.0).tracking(0.4);
pub const T_CTA_SUB: TextStyle = TextStyle::new(11.5, 700.0);
pub const T_LINK: TextStyle = TextStyle::new(11.5, 700.0);
pub const T_CATEGORY_TAG: TextStyle = TextStyle::new(11.5, 600.0);

pub const T_SECTION: TextStyle = TextStyle::new(20.0, 800.0).tracking(-0.2);
pub const T_SECTION_SUB: TextStyle = TextStyle::new(12.0, 500.0);
pub const T_CARD_NAME: TextStyle = TextStyle::new(13.5, 700.0);
pub const T_CARD_SUB: TextStyle = TextStyle::new(10.5, 500.0);
pub const T_HINT: TextStyle = TextStyle::new(11.5, 500.0);

pub const T_DRAWER_EYEBROW: TextStyle = TextStyle::new(10.0, 800.0).tracking(2.4);
pub const T_DRAWER_TITLE: TextStyle = TextStyle::new(24.0, 800.0).tracking(-0.2);
pub const T_DRAWER_SUB: TextStyle = TextStyle::new(12.5, 500.0);
pub const T_U_NAME: TextStyle = TextStyle::new(14.0, 700.0);
pub const T_U_SIZE: TextStyle = TextStyle::new(10.5, 500.0);
pub const T_U_VER: TextStyle = TextStyle::new(11.0, 500.0);
pub const T_U_NOTE: TextStyle = TextStyle::new(11.5, 400.0).lh(17.5);
pub const T_U_BTN: TextStyle = TextStyle::new(12.0, 800.0);
pub const T_DONE_NAME: TextStyle = TextStyle::new(12.5, 700.0);
pub const T_DONE_SUB: TextStyle = TextStyle::new(10.5, 500.0);
pub const T_EMPTY_TITLE: TextStyle = TextStyle::new(16.0, 700.0);
pub const T_FOOT: TextStyle = TextStyle::new(11.0, 500.0);

pub const T_MODAL_TITLE: TextStyle = TextStyle::new(20.0, 800.0).tracking(-0.2);
pub const T_MODAL_BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(22.0);
pub const T_MODAL_NOTE: TextStyle = TextStyle::new(11.5, 500.0).lh(17.5);
pub const T_TOAST: TextStyle = TextStyle::new(12.5, 600.0);
pub const T_EMPTY_DESC: TextStyle = TextStyle::new(12.5, 500.0).lh(20.0);
pub const T_WM: TextStyle = TextStyle::new(30.0, 800.0).tracking(2.0);

#[cfg(test)]
mod tests {
    use super::*;

    fn custom_palette(accent: u32, topbar: u32) -> Palette {
        let mut p = DARK_THEMES[0];
        p.accent = accent;
        p.topbar = topbar;
        p
    }

    #[test]
    fn active_plugin_palette_overrides_builtin_and_tracks_dark_light() {
        let mut dark = custom_palette(0x123456, 0x111213);
        dark.bg = 0x010203;
        let mut light = custom_palette(0x654321, 0xf1f2f3);
        light.bg = 0xfafbfc;

        set_active_theme(ColorTheme::Ocean, true, Some((dark, light)));
        assert_eq!(accent(), hex(0x123456));
        assert_eq!(bg(), hex(0x010203));
        assert_eq!(panel_bg_solid(), hex(0x111213));
        // 自定义主题不套用 GitHub 内置配色的特殊标题栏 / 面板覆盖。
        set_active_theme(ColorTheme::Github, false, Some((dark, light)));
        assert_eq!(accent(), hex(0x654321));
        assert_eq!(bg(), hex(0xfafbfc));
        assert_eq!(panel_bg_solid(), hex(0xf1f2f3));
        assert_eq!(header_bg(), ui_surface(hex(light.sidebar), 1.0));

        // 清除插件主题后恢复所选内置配色（含 GitHub 浅色特例）。
        set_theme(ColorTheme::Github, false);
        assert_eq!(accent(), hex(ColorTheme::Github.preview(false).2));
        assert_eq!(panel_bg_solid(), hex(0xffffff));
        set_theme(ColorTheme::Ocean, true);
        assert_eq!(accent(), hex(DARK_THEMES[ColorTheme::Ocean.index()].accent));
    }
}
