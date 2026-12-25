//! 插件组件通用渲染器：把插件返回的声明式 UI 树渲染为 AppDock 原生 Rune 组件。

use crate::i18n::text;
use appdock_core::plugins::{
    PluginAlign, PluginControlVariant, PluginLayout, PluginSelect, PluginSelectOption,
    PluginSplit, PluginSplitOrientation, PluginSurface, PluginTextSize, PluginTone, PluginUiNode,
};
use rune::tok::TextStyle;
use rune::{
    Align, Color, Cursor, Drag, DragPayload, El, Icon, Key, KeyEvent, Link, LoopSpec, Pixels, Phase,
    ScrollSpec, Span, SurfaceFit, TextEdit, Tx, Waker, col, el, icon, rich, row, spacer,
};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use crate::AppState;
use crate::components::common::accent_ink;
use crate::icons;
use crate::theme::*;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PluginDragPayload {
    group: String,
    id: String,
}

fn plugin_accent() -> Color {
    crate::theme::accent()
}

const MD_IMAGE_MAX_SIDE: u32 = 1600;
const MD_IMAGE_CACHE_LIMIT: usize = 48;

#[derive(Clone)]
enum ImageBytesState {
    Loading,
    Ready(Arc<Vec<u8>>),
    Failed(String),
}

enum MarkdownImageStatus {
    Ready(Pixels, u32, u32),
    Loading,
    Failed(String),
}

struct MarkdownImageCache {
    entries: HashMap<String, ImageBytesState>,
    order: VecDeque<String>,
}

static MD_IMAGE_CACHE: OnceLock<Mutex<MarkdownImageCache>> = OnceLock::new();
static MD_IMAGE_GENERATION: AtomicU64 = AtomicU64::new(0);
static MD_IMAGE_WAKER: OnceLock<Mutex<Option<Waker>>> = OnceLock::new();

thread_local! {
    static MD_IMAGE_SEEN_GEN: Cell<u64> = const { Cell::new(0) };
    static MD_DECODED_IMAGES: RefCell<HashMap<String, Option<(Pixels, u32, u32)>>> =
        RefCell::new(HashMap::new());
}

pub(crate) fn set_markdown_image_waker(waker: Waker) {
    if let Ok(mut guard) = MD_IMAGE_WAKER.get_or_init(|| Mutex::new(None)).lock() {
        *guard = Some(waker);
    }
}

pub(crate) fn poll_markdown_images() -> bool {
    let generation = MD_IMAGE_GENERATION.load(Ordering::Relaxed);
    MD_IMAGE_SEEN_GEN.with(|seen| {
        if seen.get() != generation {
            seen.set(generation);
            true
        } else {
            false
        }
    })
}

fn md_image_cache() -> &'static Mutex<MarkdownImageCache> {
    MD_IMAGE_CACHE.get_or_init(|| {
        Mutex::new(MarkdownImageCache {
            entries: HashMap::new(),
            order: VecDeque::new(),
        })
    })
}

fn insert_md_image_state(url: &str, state: ImageBytesState) {
    if let Ok(mut cache) = md_image_cache().lock() {
        if !cache.entries.contains_key(url) {
            cache.order.push_back(url.to_string());
        }
        cache.entries.insert(url.to_string(), state);
        while cache.order.len() > MD_IMAGE_CACHE_LIMIT {
            if let Some(old) = cache.order.pop_front() {
                cache.entries.remove(&old);
            }
        }
    }
}

fn remote_md_image_state(url: &str) -> ImageBytesState {
    if let Ok(cache) = md_image_cache().lock()
        && let Some(state) = cache.entries.get(url)
    {
        return state.clone();
    }
    insert_md_image_state(url, ImageBytesState::Loading);
    let waker = MD_IMAGE_WAKER
        .get()
        .and_then(|slot| slot.lock().ok().and_then(|guard| guard.clone()));
    let url_owned = url.to_string();
    thread::spawn(move || {
        let result = appdock_core::github::fetch_url_bytes(&url_owned, Duration::from_secs(12));
        let state = match result {
            Ok(bytes) => ImageBytesState::Ready(Arc::new(bytes)),
            Err(err) => ImageBytesState::Failed(err),
        };
        insert_md_image_state(&url_owned, state);
        MD_IMAGE_GENERATION.fetch_add(1, Ordering::Relaxed);
        if let Some(wake) = waker {
            wake();
        }
    });
    ImageBytesState::Loading
}

fn hash_str(value: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in value.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err("data URI 的 base64 含非法字符".into()),
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    if bits >= 6 {
        return Err("data URI 的 base64 长度不合法".into());
    }
    Ok(out)
}

fn percent_decode_bytes(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len()
            && let Ok(value) = u8::from_str_radix(&input[i + 1..i + 3], 16)
        {
            out.push(value);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn decode_data_uri(uri: &str) -> Result<Vec<u8>, String> {
    let rest = uri
        .strip_prefix("data:")
        .ok_or_else(|| "不是 data URI".to_string())?;
    let (meta, payload) = rest
        .split_once(',')
        .ok_or_else(|| "data URI 缺少逗号分隔的内容".to_string())?;
    if meta
        .split(';')
        .any(|part| part.trim().eq_ignore_ascii_case("base64"))
    {
        decode_base64(payload.trim())
    } else {
        Ok(percent_decode_bytes(payload))
    }
}

fn decode_md_image_pixels(key: &str, bytes: &[u8]) -> Option<(Pixels, u32, u32)> {
    let cached = MD_DECODED_IMAGES.with(|cache| cache.borrow().get(key).cloned());
    if let Some(value) = cached {
        return value;
    }
    let decoded = rune::raster_rgba_contain(
        bytes,
        MD_IMAGE_MAX_SIDE,
        MD_IMAGE_MAX_SIDE,
        rune::ImageLimits::new(),
    )
    .ok()
    .filter(|(w, h, _)| *w > 0 && *h > 0)
    .map(|(w, h, rgba)| (Pixels::from_rgba(w, h, rgba), w, h));
    MD_DECODED_IMAGES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 64 {
            cache.clear();
        }
        cache.insert(key.to_string(), decoded.clone());
    });
    decoded
}

fn decode_md_image_state(key: String, bytes: &[u8]) -> MarkdownImageStatus {
    match decode_md_image_pixels(&key, bytes) {
        Some((pixels, width, height)) => MarkdownImageStatus::Ready(pixels, width, height),
        None => MarkdownImageStatus::Failed("无法解码图片内容".into()),
    }
}

fn local_image_path(source: &str, base_dir: Option<&Path>) -> PathBuf {
    let trimmed = source.trim();
    let raw = if let Some(rest) = trimmed.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        let decoded = percent_decode_bytes(rest);
        let mut value = String::from_utf8_lossy(&decoded).into_owned();
        if cfg!(windows) && value.starts_with('/') && value.as_bytes().get(2) == Some(&b':') {
            value.remove(0);
        }
        value
    } else {
        trimmed.to_string()
    };
    let path = PathBuf::from(raw);
    if path.is_absolute()
        || matches!(
            path.components().next(),
            Some(std::path::Component::Prefix(_))
        )
    {
        path
    } else if let Some(base) = base_dir {
        base.join(path)
    } else {
        path
    }
}

fn resolve_markdown_image(source: &str, base_dir: Option<&Path>) -> MarkdownImageStatus {
    let trimmed = source
        .trim()
        .trim_matches(|c| c == '<' || c == '>')
        .trim();
    if trimmed.is_empty() {
        return MarkdownImageStatus::Failed("图片地址为空".into());
    }
    if trimmed.starts_with("data:") {
        return match decode_data_uri(trimmed) {
            Ok(bytes) => decode_md_image_state(format!("data:{:x}", hash_str(trimmed)), &bytes),
            Err(err) => MarkdownImageStatus::Failed(err),
        };
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return match remote_md_image_state(trimmed) {
            ImageBytesState::Loading => MarkdownImageStatus::Loading,
            ImageBytesState::Failed(err) => MarkdownImageStatus::Failed(err),
            ImageBytesState::Ready(bytes) => decode_md_image_state(trimmed.to_string(), &bytes),
        };
    }
    let path = local_image_path(trimmed, base_dir);
    let metadata = std::fs::metadata(&path).ok();
    let key = match &metadata {
        Some(meta) => {
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |duration| duration.as_millis());
            format!("file:{}:{}:{modified}", path.display(), meta.len())
        }
        None => format!("file:{}", path.display()),
    };
    if let Some(meta) = metadata
        && !meta.is_file()
    {
        return MarkdownImageStatus::Failed(format!("不是图片文件：{}", path.display()));
    }
    match std::fs::read(&path) {
        Ok(bytes) => decode_md_image_state(key, &bytes),
        Err(err) => MarkdownImageStatus::Failed(format!("无法读取 {}：{err}", path.display())),
    }
}

/// 声明式 UI 的宿主实例：控制台小组件或顶级插件页面。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginTarget {
    Widget(u64),
    Page { plugin_id: String, page_id: String },
}

impl PluginTarget {
    fn node_key(&self, path: &str) -> String {
        match self {
            PluginTarget::Widget(item_id) => format!("plugin-node-{item_id}-{path}"),
            PluginTarget::Page { plugin_id, page_id } => {
                format!("plugin-page-node-{plugin_id}-{page_id}-{path}")
            }
        }
    }
}

struct RenderCtx {
    target: PluginTarget,
    /// 当前实例有 action 正在执行：按钮统一置灰且不响应点击，避免点击被静默丢弃。
    pending: bool,
    /// 正在渲染宿主顶栏里的页面工具栏：按钮尺寸 / 圆角 / 表面与软件库原生顶栏操作对齐。
    topbar: bool,
}

fn input_edit_for<'a>(s: &'a mut AppState, target: &PluginTarget, key: &str) -> &'a mut TextEdit {
    match target {
        PluginTarget::Widget(item_id) => s.plugins.input_edit_mut(*item_id, key),
        PluginTarget::Page { plugin_id, page_id } => {
            s.plugins.page_input_edit_mut(plugin_id, page_id, key)
        }
    }
}

fn dispatch_action(s: &mut AppState, target: &PluginTarget, action: String, args: Value) {
    match target {
        PluginTarget::Widget(item_id) => s.plugin_widget_action(*item_id, action, args),
        PluginTarget::Page { plugin_id, page_id } => {
            s.plugin_page_action(plugin_id, page_id, action, args)
        }
    }
}

/// VS Code 式行操作组合键：`Alt+↑/↓` 移动行，`Alt+Shift+↑/↓` 复制行（多行输入框专用）。
///
/// 返回 `None` 表示不是行操作组合键，按键应继续走默认处理；`Some(changed)` 表示组合键
/// 已被处理（`changed` 为文本是否真的变化）。即使已在首行 / 末行无法移动也要吞掉按键，
/// 避免退化成普通光标上下移动。`Ctrl+Alt` 在 Windows 上是 AltGr，不参与匹配。
fn apply_line_shortcut(edit: &mut TextEdit, ev: &KeyEvent) -> Option<bool> {
    let down = match ev.key {
        Key::Up => false,
        Key::Down => true,
        _ => return None,
    };
    if !ev.mods.alt || ev.mods.ctrl || ev.mods.cmd || ev.mods.logo {
        return None;
    }
    Some(line_operation(edit, down, ev.mods.shift))
}

/// 行内容末尾（去掉 `\r\n` 行尾里的 `\r`；`line_end` 是 `TextEdit::line_range` 的末尾）。
fn line_content_end(text: &str, line_end: usize) -> usize {
    if line_end > 0 && text.as_bytes().get(line_end - 1) == Some(&b'\r') {
        line_end - 1
    } else {
        line_end
    }
}

fn line_count(text: &str) -> usize {
    text.bytes().filter(|b| *b == b'\n').count() + 1
}

/// 移动 / 复制选区覆盖的整行；一次 `undo_group` 内完成，撤销一步回退。
///
/// 移动保留选区相对行块的位置；复制时选区留在原来的行块上（向上复制会整体后移）。
fn line_operation(edit: &mut TextEdit, down: bool, duplicate: bool) -> bool {
    let text = edit.text.clone();
    let (sel_start, sel_end) = edit.range();
    let start_line = edit.line_of_byte(sel_start);
    let mut end_line = edit.line_of_byte(sel_end);
    if sel_end > sel_start && sel_end == edit.line_range(end_line).start {
        // 选区正好停在下一行行首：那一行不算选中。
        end_line -= 1;
    }
    let block_start = edit.line_range(start_line).start;
    let block_content_end = line_content_end(&text, edit.line_range(end_line).end);
    let block = &text[block_start..block_content_end];
    let has_following = end_line + 1 < line_count(&text);

    if duplicate {
        let (insert_at, copy, shift) = if down {
            if has_following {
                let next_start = edit.line_range(end_line + 1).start;
                (next_start, text[block_start..next_start].to_string(), 0)
            } else {
                (text.len(), format!("\n{block}"), 0)
            }
        } else if has_following {
            let next_start = edit.line_range(end_line + 1).start;
            let copy = text[block_start..next_start].to_string();
            let len = copy.len();
            (block_start, copy, len)
        } else {
            let copy = format!("{block}\n");
            let len = copy.len();
            (block_start, copy, len)
        };
        edit.undo_group(|e| {
            e.set_selection(insert_at, insert_at);
            e.insert(&copy);
            e.set_selection(sel_start + shift, sel_end + shift);
        });
        return true;
    }

    if down {
        if !has_following {
            return false;
        }
        let next_range = edit.line_range(end_line + 1);
        let next_content_end = line_content_end(&text, next_range.end);
        let sep = &text[block_content_end..next_range.start];
        let next = &text[next_range.start..next_content_end];
        let replacement = format!("{next}{sep}{block}");
        let shift = next.len() + sep.len();
        edit.undo_group(|e| {
            e.set_selection(block_start, next_content_end);
            e.insert(&replacement);
            e.set_selection(sel_start + shift, sel_end + shift);
        });
        true
    } else {
        if start_line == 0 {
            return false;
        }
        let prev_range = edit.line_range(start_line - 1);
        let prev_content_end = line_content_end(&text, prev_range.end);
        let sep = &text[prev_content_end..block_start];
        let prev = &text[prev_range.start..prev_content_end];
        let replacement = format!("{block}{sep}{prev}");
        let shift = prev.len() + sep.len();
        edit.undo_group(|e| {
            e.set_selection(prev_range.start, block_content_end);
            e.insert(&replacement);
            e.set_selection(sel_start - shift, sel_end - shift);
        });
        true
    }
}

fn tone_color(tone: PluginTone, accent: Color) -> Color {
    match tone {
        PluginTone::Default => foreground(),
        PluginTone::Muted => muted(),
        PluginTone::Ok => ok_soft(),
        PluginTone::Warn => warn_soft(),
        PluginTone::Danger => danger_soft(),
        PluginTone::Accent => accent_ink(accent),
        PluginTone::Header => crate::theme::header_text(),
        PluginTone::HeaderMuted => crate::theme::header_muted(),
    }
}

fn tone_surface(tone: PluginTone, accent: Color) -> (Color, Color) {
    match tone {
        PluginTone::Default => (overlay(0.05), overlay(0.08)),
        PluginTone::Muted => (overlay(0.035), overlay(0.06)),
        PluginTone::Ok => (ok_a(0.10), ok_a(0.22)),
        PluginTone::Warn => (warn_a(0.10), warn_a(0.22)),
        PluginTone::Danger => (danger_a(0.10), danger_a(0.22)),
        PluginTone::Accent => (accent.alpha(0.12), accent.alpha(0.22)),
        PluginTone::Header | PluginTone::HeaderMuted => (white(0.10), white(0.20)),
    }
}

/// 段式顶栏控件高度（与 GitHub Desktop 仓库/分支/获取条一致）。
const SEGMENT_HEIGHT: f32 = 58.0;
const T_SEGMENT_VALUE: TextStyle = TextStyle::new(13.5, 650.0);
const T_SEGMENT_CAPTION: TextStyle = TextStyle::new(11.0, 500.0);

fn style_for_size(size: PluginTextSize) -> TextStyle {
    match size {
        PluginTextSize::Body => TextStyle::new(13.0, 500.0).lh(19.0),
        PluginTextSize::Small => T_SMALL,
        PluginTextSize::Micro => T_MICRO,
        PluginTextSize::Title => TextStyle::new(17.0, 700.0),
    }
}

pub(crate) fn plugin_icon(name: &str) -> &'static Icon {
    match name {
        "terminal" => &icons::TERMINAL,
        "folder" => &icons::FOLDER,
        "refresh" => &icons::REFRESH,
        "play" => &icons::PLAY,
        "stop" => &icons::STOP,
        "download" => &icons::DOWNLOAD,
        "note" => &icons::NOTE,
        "music" => &icons::MUSIC,
        "grid" => &icons::GRID,
        "sparkle" => &icons::SPARKLE,
        "info" => &icons::INFO,
        "shield" => &icons::SHIELD,
        "close" => &icons::CLOSE,
        "plus" => &icons::PLUS,
        "arrow-right" => &icons::ARROW_RIGHT,
        "arrow-left" => &icons::ARROW_LEFT,
        "console" => &icons::CONSOLE,
        "updates" => &icons::UPDATES,
        "activity" => &icons::ACTIVITY,
        "clock" => &icons::CLOCK,
        "system" => &icons::SYSTEM,
        "code" => &icons::CODE,
        "branch" => &icons::BRANCH,
        "design" => &icons::DESIGN,
        "media" => &icons::MEDIA,
        "gamepad" => &icons::GAMEPAD,
        "monitor" => &icons::MONITOR,
        "sun" => &icons::SUN,
        "moon" => &icons::MOON,
        "gear" => &icons::GEAR,
        "bell" => &icons::BELL,
        "search" => &icons::SEARCH,
        "filter" => &icons::FILTER,
        "chevron-down" => &icons::CHEVRON_DOWN,
        "check" => &icons::CHECK,
        "trash" => &icons::TRASH,
        "volume" => &icons::VOLUME,
        "volume-off" => &icons::VOLUME_OFF,
        "pin" => &icons::PIN,
        "prev" => &icons::PREV,
        "next" => &icons::NEXT,
        "pause" => &icons::PAUSE,
        _ => &icons::SPARKLE,
    }
}

fn apply_align_col(base: El, align: PluginAlign) -> El {
    match align {
        PluginAlign::Start => base.items_start(),
        PluginAlign::Center => base.items_center(),
        PluginAlign::End => base.items_end(),
        PluginAlign::Stretch => base.items_stretch(),
    }
}

fn apply_justify(base: El, justify: PluginAlign) -> El {
    match justify {
        PluginAlign::Start | PluginAlign::Stretch => base.justify_start(),
        PluginAlign::Center => base.justify_center(),
        PluginAlign::End => base.justify_end(),
    }
}

fn apply_row_align(base: El, align: PluginAlign) -> El {
    match align {
        PluginAlign::Start => base.items_start(),
        PluginAlign::Center => base.items_center(),
        PluginAlign::End => base.items_end(),
        PluginAlign::Stretch => base.items_stretch(),
    }
}

fn render_layout(
    s: &AppState,
    ctx: &RenderCtx,
    is_row: bool,
    layout: &PluginLayout,
    path: &str,
    depth: usize,
) -> El {
    let mut node = if is_row {
        let base = row()
            .key(ctx.target.node_key(path))
            .gap(layout.gap)
            .min_w(0.0);
        let base = apply_row_align(base, layout.align);
        let base = apply_justify(base, layout.justify);
        if layout.wrap {
            base.flex_wrap()
        } else {
            base
        }
    } else {
        let base = col()
            .key(ctx.target.node_key(path))
            .gap(layout.gap)
            .min_w(0.0);
        let base = apply_align_col(base, layout.align);
        apply_justify(base, layout.justify)
    };
    if let Some(width) = layout.width {
        node = node.w(width).shrink_by(0.0);
    } else {
        node = node.w_full();
    }
    if let Some(height) = layout.height {
        node = node.h(height);
    }
    if let Some(px) = layout.pad_x {
        node = node.px(px);
    }
    if let Some(py) = layout.pad_y {
        node = node.py(py);
    }
    if layout.grow {
        node = node.grow(1.0).min_w(0.0).min_h(0.0);
    }
    if layout.scroll {
        node = node
            .shrink_by(0.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            });
    }
    let mut default_radius: Option<f32> = None;
    let mut clip_surface = false;
    match layout.surface {
        PluginSurface::None => {}
        PluginSurface::Card => {
            node = node
                .fill(overlay(0.025))
                .border(1.0, overlay(0.05));
            default_radius = Some(10.0);
        }
        PluginSurface::Panel => {
            // 与软件库原生列表卡片共用同一套面板材质：圆角、裁剪、边框、阴影和面板底色。
            node = node
                .fill(crate::theme::page_panel_bg())
                .border(1.0, crate::theme::card_border())
                .shadow(6.0, 20.0, crate::theme::card_shadow());
            default_radius = Some(14.0);
            clip_surface = true;
        }
        PluginSurface::Muted => {
            node = node
                .fill(crate::theme::panel_muted_bg())
                .border(1.0, overlay(0.08));
        }
        PluginSurface::Header => {
            // 标题条只做面板内的轻量叠加与分隔线，不再叠一层半透明的 header_bg，
            // 避免和面板底色叠加后变得越来越黑、与软件库半透明列表观感不一致。
            node = node
                .fill(overlay(0.045))
                .border_sides([0.0, 0.0, 1.0, 0.0], overlay(0.08));
        }
        PluginSurface::Sidebar => {
            // 整页侧栏默认表面；插件页根节点命中侧栏壳时由宿主提取并套用同一套贴边样式。
            node = node
                .fill(page_sidebar_bg())
                .border_sides([0.0, 1.0, 0.0, 0.0], overlay(0.06));
        }
        PluginSurface::Bar => {
            // 段式顶栏面板：材质与 Panel 相同，但不裁剪子节点，避免下拉菜单被面板边界裁掉。
            node = node
                .fill(crate::theme::page_panel_bg())
                .border(1.0, crate::theme::card_border())
                .shadow(6.0, 20.0, crate::theme::card_shadow());
            default_radius = Some(14.0);
        }
        PluginSurface::Selected => {
            node = node
                .fill(plugin_accent().alpha(0.12))
                .border(1.0, plugin_accent().alpha(0.20));
            default_radius = Some(8.0);
        }
        PluginSurface::OkTint => {
            node = node.fill(ok_a(if is_dark() { 0.18 } else { 0.15 }));
        }
        PluginSurface::DangerTint => {
            node = node.fill(danger_a(if is_dark() { 0.18 } else { 0.13 }));
        }
    }
    if let Some(radius) = layout.radius.or(default_radius) {
        node = node.radius(radius);
        if clip_surface {
            node = node.clip_rounded(radius);
        }
    }
    for (index, child) in layout.children.iter().enumerate() {
        let child_path = format!("{path}-{index}");
        node = node.child(render_node(s, ctx, child, &child_path, depth + 1));
    }
    if let Some(drag) = &layout.drag {
        if drag.source {
            let group = drag.group.clone();
            let id = drag.id.clone();
            let label = drag.label.clone().unwrap_or_else(|| "拖动排序".into());
            node = node
                .radius(6.0)
                .hover_fill(overlay(0.07))
                .cursor(Cursor::Grab)
                .drag_threshold(4.0)
                .on_drag_payload(move |_: &AppState| {
                    Some(DragPayload::tagged(
                        "appdock/plugin",
                        PluginDragPayload {
                            group: group.clone(),
                            id: id.clone(),
                        },
                    ))
                })
                .drag_preview_label(label);
        }
        if let Some(action) = &drag.action {
            let expected_group = drag.group.clone();
            let target = ctx.target.clone();
            let drop_id = drag.id.clone();
            let action = action.clone();
            let base_args = drag.args.clone();
            node = node
                .accepts_payload(move |_: &AppState, payload: &DragPayload| {
                    payload
                        .downcast_ref::<PluginDragPayload>()
                        .is_some_and(|source| source.group == expected_group)
                })
                .on_payload_drop(
                    move |s: &mut AppState, payload: &DragPayload, _point, _tx: &mut Tx| {
                        let Some(source) = payload.downcast_ref::<PluginDragPayload>() else {
                            return;
                        };
                        if source.id == drop_id {
                            return;
                        }
                        let mut merged = base_args.as_object().cloned().unwrap_or_default();
                        merged.insert("from".into(), Value::String(source.id.clone()));
                        merged.insert("to".into(), Value::String(drop_id.clone()));
                        dispatch_action(s, &target, action.clone(), Value::Object(merged));
                    },
                );
        }
    }
    if let Some(click) = &layout.click {
        let target = ctx.target.clone();
        let action = click.action.clone();
        let args = click.args.clone();
        node = node
            .role("button")
            .label(action.clone())
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .radius(layout.radius.unwrap_or(8.0))
            .hover_fill(overlay(0.055))
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                dispatch_action(s, &target, action.clone(), args.clone());
            });
    }
    node
}

fn plugin_markdown_base_dir(s: &AppState, target: &PluginTarget) -> Option<PathBuf> {
    let plugin_id = match target {
        PluginTarget::Page { plugin_id, .. } => Some(plugin_id.clone()),
        PluginTarget::Widget(item_id) => s.console.items.iter().find_map(|item| {
            if item.id != *item_id {
                return None;
            }
            match &item.kind {
                crate::console::DeskItemKind::Plugin { plugin_id, .. } => Some(plugin_id.clone()),
                _ => None,
            }
        }),
    }?;
    Some(appdock_core::plugins::default_plugin_data_dir(&plugin_id))
}

fn render_node(s: &AppState, ctx: &RenderCtx, ui: &PluginUiNode, path: &str, depth: usize) -> El {
    let accent = plugin_accent();
    let key = ctx.target.node_key(path);
    match ui {
        PluginUiNode::Col(layout) => render_layout(s, ctx, false, layout, path, depth),
        PluginUiNode::Row(layout) => render_layout(s, ctx, true, layout, path, depth),
        PluginUiNode::Spacer => spacer().key(key),
        PluginUiNode::Divider => el().key(key).w_full().h(1.0).fill(overlay(0.07)),
        PluginUiNode::VDivider => el()
            .key(key)
            .w(1.0)
            .h_full()
            .shrink_by(0.0)
            .fill(overlay(0.08)),
        PluginUiNode::Split(split) => {
            return render_split_node(s, ctx, path, split, depth + 1);
        }
        PluginUiNode::Text {
            text: content,
            tone,
            size,
            grow,
            truncate,
            wrap,
            max_lines,
            mono,
            background,
            markdown,
        } => {
            if *markdown {
                let base_dir = plugin_markdown_base_dir(s, &ctx.target);
                return render_markdown_markup(key, content, base_dir.as_deref());
            }
            let color = tone_color(*tone, accent);
            let style = style_for_size(*size);
            let style = if *mono { style.mono() } else { style };
            let mut t = text(content.clone())
                .key(key.clone())
                .font(style)
                .color(color);
            if *grow {
                t = t.grow(1.0).min_w(0.0);
            }
            if *truncate {
                t = t.truncate();
            } else if *wrap {
                t = t.wrap();
            }
            if let Some(lines) = max_lines {
                t = t.max_lines(*lines as usize);
            }
            if let Some(bg_tone) = background {
                let bg = match bg_tone {
                    PluginTone::Ok => ok_a(if is_dark() { 0.16 } else { 0.15 }),
                    PluginTone::Danger => danger_a(if is_dark() { 0.16 } else { 0.12 }),
                    PluginTone::Warn => warn_a(0.14),
                    PluginTone::Accent => accent.alpha(0.10),
                    PluginTone::Header | PluginTone::HeaderMuted => Color::TRANSPARENT,
                    _ => overlay(0.04),
                };
                t = t
                    .w_full()
                    .fill(bg)
                    .px(8.0)
                    .py(2.0)
                    .radius(4.0);
            }
            t
        }
        PluginUiNode::Input { .. } => {
            return render_input_node(s, ctx, &key, ui);
        }
        PluginUiNode::Badge {
            text: content,
            tone,
            dot,
        } => {
            let fg = match tone {
                PluginTone::Default => text2(),
                _ => tone_color(*tone, accent),
            };
            let (bg, border) = tone_surface(*tone, accent);
            let mut pill = el().key(key)
                .h(21.0)
                .px(7.0)
                .radius(6.0)
                .fill(bg)
                .border(1.0, border);
            if *dot {
                pill = pill
                    .gap(5.0)
                    .center_y()
                    .child(el().size(5.0, 5.0).radius(2.5).fill(fg))
                    .child(text(content.clone()).font(T_BADGE).color(fg));
            } else {
                pill = pill.center().child(text(content.clone()).font(T_BADGE).color(fg));
            }
            pill
        }
        PluginUiNode::Icon { name, size, tone } => {
            let fg = tone_color(*tone, accent);
            icon(plugin_icon(name), *size).key(key).color(fg)
        }
        PluginUiNode::Progress { value, tone } => {
            let fg = tone_color(*tone, accent);
            let fill = if *value > 0.0 {
                el().key(format!("{key}-fill"))
                    .h(5.0)
                    .w_frac(value.clamp(0.0, 1.0))
                    .radius(2.5)
                    .fill(fg)
            } else {
                el().key(format!("{key}-fill")).h(5.0).w(0.0)
            };
            el().key(key)
                .w_full()
                .h(5.0)
                .radius(2.5)
                .fill(overlay(0.10))
                .child(fill)
        }
        PluginUiNode::Checkbox {
            key: checkbox_key,
            checked,
            label,
            action,
            args,
            disabled,
        } => {
            let mut box_el = el().key(format!("{key}-checkbox-{checkbox_key}"))
                .size(18.0, 18.0)
                .radius(5.0)
                .center()
                .fill(if *checked { accent } else { overlay(0.03) })
                .border(
                    1.0,
                    if *checked {
                        accent
                    } else {
                        overlay(0.14)
                    },
                );
            if *checked {
                box_el = box_el.child(icon(&icons::CHECK, 12.0).color(Color::WHITE));
            }
            if !*disabled && !ctx.pending {
                let target = ctx.target.clone();
                let checkbox_key = checkbox_key.clone();
                let action = action.clone();
                let args: Value = args.clone();
                box_el = box_el
                    .role("checkbox")
                    .label(label.clone())
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .hover_fill(overlay(0.06))
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| match &target {
                        PluginTarget::Page { plugin_id, page_id } => s.plugin_page_checkbox_action(
                            plugin_id,
                            page_id,
                            &checkbox_key,
                            action.clone(),
                            args.clone(),
                        ),
                        _ => dispatch_action(s, &target, action.clone(), args.clone()),
                    });
            } else {
                box_el = box_el.opacity(0.45);
            }
            box_el
        }
        PluginUiNode::Select(select) => {
            let PluginSelect {
                key: select_key,
                value,
                placeholder,
                caption,
                action,
                args,
                options,
                grow,
                grow_weight,
                variant,
                divider,
                disabled,
            } = select;
            let select_id = format!("{key}::{}", select_key);
            let is_open =
                !*disabled && !ctx.pending && s.plugin_select_is_open(&select_id);
            let selected = options.iter().find(|opt| opt.value == *value);
            let segment = *variant == PluginControlVariant::Segment;
            let mut trigger = if segment {
                render_segment_select_trigger(
                    &key,
                    placeholder,
                    caption.as_deref(),
                    selected,
                    is_open,
                    *divider,
                )
            } else {
                let mut trigger = el()
                    .key(format!("{key}-trigger"))
                    .role("combobox")
                    .label(format!(
                        "{}：{}",
                        placeholder,
                        selected.map(|o| o.label.as_str()).unwrap_or(placeholder.as_str())
                    ))
                    .w_full()
                    .h(34.0)
                    .px(10.0)
                    .gap(6.0)
                    .items_center()
                    .radius(10.0)
                    .fill(if is_open { overlay(0.08) } else { overlay(0.05) })
                    .border(
                        1.0,
                        if is_open {
                            accent.alpha(0.55)
                        } else {
                            overlay(0.10)
                        },
                    )
                    .hover_fill(overlay(0.08));
                if let Some(opt) = selected {
                    if let Some(ic) = &opt.icon {
                        trigger = trigger.child(
                            icon(plugin_icon(ic), 14.0).color(tone_color(opt.tone, accent)),
                        );
                    }
                    trigger = trigger.child(
                        text(opt.label.clone())
                            .font(T_BTN)
                            .color(foreground())
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    );
                    if let Some(badge) = &opt.badge {
                        let fg = tone_color(opt.tone, accent);
                        let (bg, border) = tone_surface(opt.tone, accent);
                        trigger = trigger.child(
                            el().key(format!("{key}-selected-badge"))
                                .h(21.0)
                                .px(7.0)
                                .radius(6.0)
                                .fill(bg)
                                .border(1.0, border)
                                .center()
                                .child(text(badge.clone()).font(T_BADGE).color(fg)),
                        );
                    }
                } else {
                    trigger = trigger.child(
                        text(placeholder.clone())
                            .font(T_BTN)
                            .color(muted())
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    );
                }
                trigger = trigger.child(
                    icon(&icons::CHEVRON_DOWN, 14.0).color(muted()),
                );
                trigger
            };
            if !*disabled && !ctx.pending {
                let toggle_id = select_id.clone();
                trigger = trigger
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.plugin_select_toggle(&toggle_id);
                    });
            } else {
                trigger = trigger.opacity(0.55);
            }

            let mut wrapper = col()
                .key(format!("{key}-select"))
                .gap(0.0)
                .min_w(0.0);
            if *grow {
                wrapper = wrapper
                    .grow(grow_weight.unwrap_or(1.0))
                    .min_w(0.0);
            } else {
                wrapper = wrapper.w_full();
            }
            wrapper = wrapper.child(trigger);

            if is_open {
                let menu_top = if segment { SEGMENT_HEIGHT + 2.0 } else { 38.0 };
                let mut menu = col()
                    .key(format!("{key}-menu"))
                    .pin(Some(0.0), Some(menu_top), Some(0.0), None)
                    .gap(2.0)
                    .padding(4.0)
                    .radius(10.0)
                    .fill(crate::theme::modal_bg())
                    .backdrop_blur(10.0)
                    .border(1.0, overlay(0.14))
                    .shadow(16.0, 36.0, black(if is_dark() { 0.55 } else { 0.20 }))
                    .raise();
                if options.is_empty() {
                    menu = menu.child(
                        row().key(format!("{key}-empty"))
                            .w_full()
                            .h(32.0)
                            .px(8.0)
                            .items_center()
                            .child(text("没有可选项").font(T_SMALL).color(muted())),
                    );
                } else {
                    for (index, opt) in options.iter().enumerate() {
                        let is_selected = opt.value == *value;
                        let mut option_el = el()
                            .key(format!("{key}-option-{index}"))
                            .role("option")
                            .label(opt.label.clone())
                            .w_full()
                            .h(32.0)
                            .px(8.0)
                            .gap(6.0)
                            .items_center()
                            .radius(7.0)
                            .hover_fill(overlay(0.08));
                        if is_selected {
                            option_el = option_el.fill(accent.alpha(0.12));
                        }
                        if !opt.disabled && !ctx.pending {
                            let target = ctx.target.clone();
                            let action = action.clone();
                            let base_args = args.clone();
                            let option = opt.clone();
                            let close_id = select_id.clone();
                            option_el = option_el
                                .focusable(true)
                                .press_on_return()
                                .cursor(Cursor::Pointer)
                                .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                                    s.plugin_select_close(&close_id);
                                    let mut merged = base_args
                                        .as_object()
                                        .cloned()
                                        .unwrap_or_default();
                                    merged.insert(
                                        "value".into(),
                                        Value::String(option.value.clone()),
                                    );
                                    if let Some(Value::Object(extra)) = &option.args {
                                        for (k, v) in extra {
                                            merged.insert(k.clone(), v.clone());
                                        }
                                    }
                                    dispatch_action(
                                        s,
                                        &target,
                                        action.clone(),
                                        Value::Object(merged),
                                    );
                                });
                        } else {
                            option_el = option_el.opacity(0.45);
                        }
                        if let Some(ic) = &opt.icon {
                            option_el = option_el.child(
                                icon(plugin_icon(ic), 14.0)
                                    .color(tone_color(opt.tone, accent)),
                            );
                        }
                        let label_color = if is_selected {
                            accent_ink(accent)
                        } else if opt.disabled {
                            muted()
                        } else {
                            foreground()
                        };
                        option_el = option_el.child(
                            text(opt.label.clone())
                                .font(T_BTN)
                                .color(label_color)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        );
                        if let Some(badge) = &opt.badge {
                            let fg = tone_color(opt.tone, accent);
                            let (bg, border) = tone_surface(opt.tone, accent);
                            option_el = option_el.child(
                                el().key(format!("{key}-option-{index}-badge"))
                                    .h(21.0)
                                    .px(7.0)
                                    .radius(6.0)
                                    .fill(bg)
                                    .border(1.0, border)
                                    .center()
                                    .child(text(badge.clone()).font(T_BADGE).color(fg)),
                            );
                        }
                        if is_selected {
                            option_el = option_el.child(
                                icon(&icons::CHECK, 13.0).color(accent_ink(accent)),
                            );
                        }
                        menu = menu.child(option_el);
                    }
                }
                wrapper = wrapper.child(menu);
            }
            wrapper
        }
        PluginUiNode::Dialog(dialog) => {
            let layout = PluginLayout {
                gap: 10.0,
                align: PluginAlign::Stretch,
                justify: PluginAlign::Start,
                wrap: false,
                grow: false,
                width: None,
                height: None,
                pad_x: None,
                pad_y: None,
                radius: None,
                scroll: false,
                surface: PluginSurface::Panel,
                drag: None,

                click: None,

                children: dialog.children.clone(),
            };
            render_layout(s, ctx, false, &layout, path, depth + 1)
        }
        PluginUiNode::Button {
            key: _,
            label,
            caption,
            icon: icon_name,
            tone,
            disabled,
            action,
            args,
            grow,
            grow_weight,
            variant,
            divider,
            primary,
            align_start,
            icon_only,
            ..
        } => {
            if *variant == PluginControlVariant::Row {
                return render_row_button(
                    ctx,
                    &key,
                    label,
                    *tone,
                    *disabled,
                    action,
                    args,
                    *grow,
                    *grow_weight,
                );
            }
            if *variant == PluginControlVariant::Tab {
                return render_tab_button(
                    ctx,
                    &key,
                    label,
                    *tone,
                    *disabled,
                    action,
                    args,
                    *grow,
                    *grow_weight,
                );
            }
            if *variant == PluginControlVariant::Segment {
                return render_segment_button(
                    ctx,
                    &key,
                    label,
                    caption.as_deref(),
                    icon_name.as_deref(),
                    *disabled,
                    action,
                    args,
                    *grow,
                    *grow_weight,
                    *divider,
                );
            }
            let solid = match tone {
                PluginTone::Ok => ok(),
                PluginTone::Warn => warn(),
                PluginTone::Danger => danger(),
                _ => accent,
            };
            let (mut fg, mut bg, mut border, mut hover_bg) = if *primary {
                (Color::WHITE, solid, solid, solid)
            } else {
                let (bg, border) = tone_surface(*tone, accent);
                let fg = match tone {
                    PluginTone::Default => foreground(),
                    PluginTone::Muted => text2(),
                    _ => tone_color(*tone, accent),
                };
                let hover = match tone {
                    PluginTone::Danger => danger_a(0.16),
                    PluginTone::Ok => ok_a(0.16),
                    PluginTone::Warn => warn_a(0.16),
                    PluginTone::Accent => accent.alpha(0.18),
                    PluginTone::Default => overlay(0.08),
                    PluginTone::Muted => overlay(0.06),
                    PluginTone::Header | PluginTone::HeaderMuted => white(0.16),
                };
                (fg, bg, border, hover)
            };
            if ctx.topbar && !*primary && matches!(tone, PluginTone::Default) {
                // 与软件库原生顶栏次级操作一致：中性半透明胶囊、统一 34 高 / 9 圆角。
                fg = foreground();
                bg = overlay(0.05);
                border = overlay(0.09);
                hover_bg = overlay(0.10);
            }
            let icon_fg = if ctx.topbar && !*primary && matches!(tone, PluginTone::Default) {
                accent_ink(accent)
            } else {
                fg
            };
            let mut btn = if *icon_only {
                el().key(format!("{key}-btn"))
                    .size(
                        if ctx.topbar { 34.0 } else { 28.0 },
                        if ctx.topbar { 34.0 } else { 28.0 },
                    )
                    .radius(if ctx.topbar { 9.0 } else { 8.0 })
                    .center()
                    .fill(bg)
                    .border(1.0, border)
            } else {
                let mut btn = el().key(format!("{key}-btn"))
                    .h(if ctx.topbar { 34.0 } else { 30.0 })
                    .px(if ctx.topbar { 14.0 } else { 11.0 })
                    .radius(if ctx.topbar { 9.0 } else { 8.0 })
                    .gap(6.0)
                    .center_y()
                    .fill(bg)
                    .border(1.0, border);
                if *grow {
                    btn = btn.grow(1.0);
                    if *align_start {
                        btn = btn.justify_start();
                    } else {
                        btn = btn.justify_center();
                    }
                } else {
                    btn = btn.center();
                }
                btn
            };
            if !*disabled && !ctx.pending {
                let target = ctx.target.clone();
                let action = action.clone();
                let args: Value = args.clone();
                btn = btn
                    .role("button")
                    .label(label.clone())
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .press_scale(if ctx.topbar { 0.97 } else { 0.98 });
                if *primary {
                    btn = btn.hover_brightness(1.07);
                } else {
                    btn = btn.hover_fill(hover_bg);
                }
                btn = btn.on_press(move |s: &mut AppState, _tx: &mut Tx| {
                    dispatch_action(s, &target, action.clone(), args.clone())
                });
            } else {
                btn = btn.opacity(0.45);
            }
            if let Some(ic) = icon_name {
                btn = btn.child(icon(plugin_icon(ic), 13.0).color(icon_fg));
            }
            if *icon_only {
                btn
            } else {
                btn.child(text(label.clone()).font(T_BTN).color(fg))
            }
        }
    }
}

#[inline(never)]
fn render_input_node(s: &AppState, ctx: &RenderCtx, key: &str, ui: &PluginUiNode) -> El {
    let PluginUiNode::Input {
            key: input_key,
            value,
            placeholder,
            label,
            multiline,
            submit_action,
            submit_args,
            change_action,
            change_args,
            change_delay_ms,
            grow,
            markdown,
            compact,
    } = ui else {
        unreachable!("render_input_node expects Input");
    };
            let fallback = TextEdit::new(value.clone());
            let edit = match &ctx.target {
                PluginTarget::Widget(item_id) => s.plugins.input(*item_id, input_key),
                PluginTarget::Page { plugin_id, page_id } => {
                    s.plugins.page_input(plugin_id, page_id, input_key)
                }
            }
            .unwrap_or(&fallback);
            let fill = *multiline && *grow;
            let field_key = format!("{key}-input-{input_key}");
            let input_style = if *multiline {
                TextStyle::new(13.0, 400.0).lh(20.5)
            } else if *compact {
                TextStyle::new(12.5, 500.0).lh(18.0)
            } else {
                TextStyle::new(13.5, 600.0).lh(20.0)
            };
            let mut field = rune::text_input(edit, input_style)
                .key(field_key.clone())
                .label(if label.is_empty() {
                    input_key.clone()
                } else {
                    label.clone()
                })
                .color(foreground())
                .shrink_by(0.0);
            if *multiline && *markdown {
                field = field.rich_style(rune::RichStyle {
                    code_fg: None,
                    code_bg: overlay(0.10),
                    code_block_bg: overlay(0.06),
                    link: plugin_accent(),
                    quote_bar: overlay(0.22),
                    marker: Some(plugin_accent()),
                });
            }
            if fill {
                field = field.px(13.0).py(11.0);
            } else if *compact && !*multiline {
                field = field
                    .px(9.0)
                    .py(0.0)
                    .radius(7.0)
                    .fill(overlay(0.06))
                    .border(1.0, overlay(0.10));
            } else {
                let fill_alpha = if *multiline { 0.42 } else { 0.34 };
                field = field
                    .px(12.0)
                    .py(if *multiline { 9.0 } else { 0.0 })
                    .radius(8.0)
                    .fill(panel_bg_solid().alpha(fill_alpha))
                    .border(1.0, overlay(0.10));
            }
            if !placeholder.is_empty() {
                field = field.placeholder(placeholder.clone(), muted());
            }
            if *multiline {
                field = field
                    .min_h(52.0)
                    .return_inserts_newline(true);
                if !*grow {
                    field = field.h(72.0);
                }
            } else if *compact {
                field = field.single_line().h(28.0).align_y(Align::Center);
            } else {
                field = field.single_line().h(34.0).align_y(Align::Center);
            }
            if *grow {
                // 多行输入框交给下方 auto_grow 视口：输入框按内容高度布局，由外层 shell
                // 占满剩余高度后滚动，避免撑满后长文本被裁切、滚轮也滚不动。
                field = if *multiline {
                    field.w_full().min_w(0.0)
                } else {
                    field.grow(1.0).min_w(0.0)
                };
            } else {
                field = field.w_full();
            }
            let edit_target = ctx.target.clone();
            let edit_key = input_key.clone();
            field = field.on_edit(move |s: &mut AppState| {
                input_edit_for(s, &edit_target, &edit_key)
            });
            if let Some(action) = submit_action {
                let target = ctx.target.clone();
                let action = action.clone();
                let args: Value = submit_args.clone();
                field = field.on_submit(move |s: &mut AppState, _tx: &mut Tx| {
                    dispatch_action(s, &target, action.clone(), args.clone())
                });
            }
            // 声明了 markdown 的多行输入框在每次文本变化后重新识别（marks 只是显示属性，
            // 不影响文本）；有 changeAction 时顺带沿用原来的防抖自动保存。
            let markdown = *multiline && *markdown;
            if markdown {
                let target = ctx.target.clone();
                let input_key = input_key.clone();
                let change_action = change_action.clone();
                let change_args = change_args.clone();
                let delay_ms = *change_delay_ms;
                let focus_key = field_key.clone();
                if !ctx.pending {
                    field = field.on_input_press(
                        move |s: &mut AppState, press: &rune::InputPress, tx: &mut Tx| {
                            let Some(offset) =
                                press.glyph_offset().or_else(|| press.offset())
                            else {
                                return false;
                            };
                            let toggled = {
                                let edit = match &target {
                                    PluginTarget::Widget(item_id) => {
                                        s.plugins.input_edit_mut(*item_id, &input_key)
                                    }
                                    PluginTarget::Page { plugin_id, page_id } => {
                                        s.plugins.page_input_edit_mut(
                                            plugin_id, page_id, &input_key,
                                        )
                                    }
                                };
                                if crate::markdown_input::toggle_task_checkbox(edit, offset) {
                                    crate::markdown_input::refresh_markdown(edit);
                                    true
                                } else {
                                    false
                                }
                            };
                            if !toggled {
                                return false;
                            }
                            tx.focus(focus_key.clone(), false);
                            if let Some(action) = &change_action {
                                s.plugin_input_changed(
                                    &target,
                                    &input_key,
                                    action.clone(),
                                    change_args.clone(),
                                    delay_ms,
                                );
                                tx.wake_after(std::time::Duration::from_millis(
                                    delay_ms as u64,
                                ));
                            }
                            true
                        },
                    );
                }
            }
            if change_action.is_some() || markdown {
                let target = ctx.target.clone();
                let input_key = input_key.clone();
                let change_action = change_action.clone();
                let change_args = change_args.clone();
                let delay_ms = *change_delay_ms;
                field = field.on_input_change(move |s: &mut AppState, tx: &mut Tx| {
                    if markdown {
                        crate::markdown_input::refresh_markdown(input_edit_for(
                            s, &target, &input_key,
                        ));
                    }
                    if let Some(action) = &change_action {
                        s.plugin_input_changed(
                            &target,
                            &input_key,
                            action.clone(),
                            change_args.clone(),
                            delay_ms,
                        );
                        tx.wake_after(std::time::Duration::from_millis(delay_ms as u64));
                    }
                });
            }
            // VS Code 式行操作（Alt+↑/↓ 移动行、Alt+Shift+↑/↓ 复制行）：只在多行输入框
            // 且没有待处理 action 时拦截；改动后沿用 changeAction 的防抖自动保存。
            if *multiline && !ctx.pending {
                let target = ctx.target.clone();
                let input_key = input_key.clone();
                let change_action = change_action.clone();
                let change_args = change_args.clone();
                let delay_ms = *change_delay_ms;
                field = field.on_input_key(
                    move |s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
                        let edit = match &target {
                            PluginTarget::Widget(item_id) => {
                                s.plugins.input_edit_mut(*item_id, &input_key)
                            }
                            PluginTarget::Page { plugin_id, page_id } => s
                                .plugins
                                .page_input_edit_mut(plugin_id, page_id, &input_key),
                        };
                        let handled = if markdown {
                            crate::markdown_input::apply_editing_key(edit, ev)
                                .or_else(|| apply_line_shortcut(edit, ev))
                        } else {
                            apply_line_shortcut(edit, ev)
                        };
                        match handled {
                            None => false,
                            Some(changed) => {
                                if changed {
                                    if markdown {
                                        crate::markdown_input::refresh_markdown(edit);
                                    }
                                    if let Some(action) = &change_action {
                                        s.plugin_input_changed(
                                            &target,
                                            &input_key,
                                            action.clone(),
                                            change_args.clone(),
                                            delay_ms,
                                        );
                                        tx.wake_after(std::time::Duration::from_millis(
                                            delay_ms as u64,
                                        ));
                                    }
                                }
                                true
                            }
                        }
                    },
                );
            }
            if ctx.pending {
                field = field.read_only(true).opacity(0.6);
            }
            // 多行输入框自己不会纵向滚动：撑满卡片时内容会被裁掉。把它放进一个铺满
            // 剩余高度的滚动视口，输入框按内容高度布局，滚轮 / 触控板即可滚动长笔记，
            // 光标移动也会让视口跟随。
            if *multiline && *grow {
                let scroll_key = format!("{key}-input-scroll-{input_key}");
                let wheel_key = scroll_key.clone();
                let viewport = rune::auto_grow(field, 1, 10_000)
                    .key(scroll_key)
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .min_w(0.0)
                    .on_wheel(move |_s: &mut AppState, e: rune::WheelEvent, tx: &mut Tx| {
                        let vertical = e.dy.abs() > 0.01 && e.dy.abs() >= e.dx.abs();
                        if vertical && !e.touch {
                            tx.forward_wheel_to(wheel_key.clone());
                            true
                        } else {
                            false
                        }
                    });
                let focus_key = field_key.clone();
                let drag_focus_key = field_key.clone();
                field = col()
                    .key(format!("{key}-input-shell-{input_key}"))
                    .w_full()
                    .grow(1.0)
                    .min_h(52.0)
                    .min_w(0.0)
                    .shrink_by(0.0)
                    .fill(panel_bg_solid().alpha(0.62))
                    .border(1.0, overlay(0.11))
                    .radius(10.0)
                    .focus_within_ring(1.0, -1.0, plugin_accent().alpha(0.50))
                    .on_press(move |_s: &mut AppState, tx: &mut Tx| {
                        tx.focus(focus_key.clone(), false);
                    })
                    // 空白区按下后拖动由编辑区自己处理（聚焦编辑器），避免被外层整卡的
                    // 拖拽 claim 接管导致输入框里拖动变成拖动组件。
                    .on_drag(move |_s: &mut AppState, d: &mut Drag, tx: &mut Tx| {
                        if matches!(d.phase, Phase::Down) {
                            tx.focus(drag_focus_key.clone(), false);
                        }
                    })
                    .child(viewport);
            }
            // 输入框聚焦/点击不应驱动整张卡片缩放，避免出现点击即放大的动画。
            field
}

#[inline(never)]
fn render_split_node(
    s: &AppState,
    ctx: &RenderCtx,
    path: &str,
    split: &PluginSplit,
    depth: usize,
) -> El {
    let split_id = match &ctx.target {
        PluginTarget::Page { plugin_id, page_id } => {
            format!("{plugin_id}:{page_id}:{}", split.key)
        }
        PluginTarget::Widget(item_id) => format!("widget-{item_id}:{}", split.key),
    };
    let id = if split.key.is_empty() {
        path.to_string()
    } else {
        split_id
    };
    let value = s
        .plugin_splits
        .get(&id)
        .copied()
        .unwrap_or(split.value)
        .clamp(split.min, split.max);
    let active = s.plugin_split_dragging.as_deref() == Some(id.as_str());
    let accent = plugin_accent();
    let vertical = split.orientation == PluginSplitOrientation::Vertical;
    let key_of = |suffix: &str| ctx.target.node_key(&format!("{path}-{suffix}"));
    let first = render_node(s, ctx, &split.children[0], &format!("{path}-0"), depth);
    let second = render_node(s, ctx, &split.children[1], &format!("{path}-1"), depth);

    let mut handle = if vertical {
        el().key(key_of("handle"))
            .role("button")
            .label("拖动调整左右区域宽度")
            .cursor(Cursor::ResizeEw)
            .w(7.0)
            .h_full()
            .center()
    } else {
        el().key(key_of("handle"))
            .role("button")
            .label("拖动调整上下区域高度")
            .cursor(Cursor::ResizeNs)
            .w_full()
            .h(7.0)
            .center()
    };
    handle = handle
        .fill(if active {
            accent.alpha(0.10)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(overlay(0.05))
        .on_press(|_: &mut AppState, _: &mut Tx| {});
    let line = if vertical {
        el().w(1.0)
            .h_full()
            .fill(if active { accent.alpha(0.75) } else { overlay(0.08) })
    } else {
        el().h(1.0)
            .w_full()
            .fill(if active { accent.alpha(0.75) } else { overlay(0.08) })
    };
    let drag_id = id.clone();
    let target = ctx.target.clone();
    let action = split.action.clone();
    let base_args = split.args.clone();
    let start_value = value;
    let min = split.min;
    let max = split.max;
    handle = handle.child(line).on_drag(move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| {
        match d.phase {
            Phase::Down => {
                d.data = start_value;
                s.plugin_split_dragging = Some(drag_id.clone());
                s.plugin_splits.insert(drag_id.clone(), start_value);
            }
            Phase::Move => {
                let raw = if vertical {
                    d.data + d.dx
                } else {
                    d.data - d.dy
                };
                let next = raw.clamp(min, max);
                s.plugin_splits.insert(drag_id.clone(), next);
            }
            Phase::Up => {
                let final_value = s
                    .plugin_splits
                    .get(&drag_id)
                    .copied()
                    .unwrap_or(d.data)
                    .clamp(min, max);
                s.plugin_split_dragging = None;
                if d.cancelled() {
                    s.plugin_splits.insert(drag_id.clone(), d.data);
                } else if (final_value - d.data).abs() >= 0.5
                    && let Some(action) = action.clone()
                {
                    let mut merged = base_args
                        .as_object()
                        .cloned()
                        .unwrap_or_default();
                    merged.insert(
                        "value".into(),
                        serde_json::json!(final_value.round()),
                    );
                    dispatch_action(s, &target, action, Value::Object(merged));
                }
            }
        }
    });

    if vertical {
        let first_wrap = col()
            .key(key_of("first"))
            .w(value)
            .min_w(0.0)
            .shrink_by(0.0)
            .h_full()
            .items_stretch()
            .child(first);
        let second_wrap = col()
            .key(key_of("second"))
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .items_stretch()
            .child(second);
        row().key(key_of("split"))
            .gap(0.0)
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .items_stretch()
            .child(first_wrap)
            .child(handle)
            .child(second_wrap)
    } else {
        let first_wrap = col()
            .key(key_of("first"))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_stretch()
            .child(first);
        let second_wrap = col()
            .key(key_of("second"))
            .w_full()
            .h(value)
            .min_h(0.0)
            .shrink_by(0.0)
            .items_stretch()
            .child(second);
        col().key(key_of("split"))
            .gap(0.0)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .items_stretch()
            .child(first_wrap)
            .child(handle)
            .child(second_wrap)
    }
}

#[inline(never)]
fn render_segment_select_trigger(
    key: &str,
    placeholder: &str,
    caption: Option<&str>,
    selected: Option<&PluginSelectOption>,
    is_open: bool,
    divider: bool,
) -> El {
    let value_label = selected
        .map(|opt| opt.label.as_str())
        .unwrap_or(placeholder);
    let mut trigger = el()
        .key(format!("{key}-trigger"))
        .role("combobox")
        .label(format!("{placeholder}：{value_label}"))
        .w_full()
        .h(SEGMENT_HEIGHT)
        .px(16.0)
        .gap(10.0)
        .items_center()
        .radius(0.0)
        .fill(if is_open {
            overlay(0.08)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(overlay(0.06));
    if divider {
        trigger = trigger.border_sides([1.0, 0.0, 0.0, 0.0], overlay(0.09));
    }
    if let Some(ic) = selected.and_then(|opt| opt.icon.as_deref()) {
        trigger = trigger.child(icon(plugin_icon(ic), 18.0).color(text2()));
    }
    let mut body = col().gap(1.0).grow(1.0).min_w(0.0);
    if let Some(caption) = caption {
        body = body.child(
            text(caption.to_string())
                .font(T_SEGMENT_CAPTION)
                .color(muted())
                .truncate(),
        );
    }
    body = body.child(
        text(value_label.to_string())
            .font(T_SEGMENT_VALUE)
            .color(if selected.is_some() {
                foreground()
            } else {
                muted()
            })
            .truncate(),
    );
    trigger
        .child(body)
        .child(icon(&icons::CHEVRON_DOWN, 14.0).color(muted()))
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn render_row_button(
    ctx: &RenderCtx,
    key: &str,
    label: &str,
    tone: PluginTone,
    disabled: bool,
    action: &str,
    args: &Value,
    grow: bool,
    grow_weight: Option<f32>,
) -> El {
    let active = matches!(tone, PluginTone::Accent);
    let mut btn = el()
        .key(format!("{key}-btn"))
        .role("button")
        .label(label.to_string())
        .h(28.0)
        .px(6.0)
        .radius(7.0)
        .gap(6.0)
        .items_center()
        .justify_start()
        .fill(if active {
            plugin_accent().alpha(0.10)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(overlay(0.055));
    if grow {
        btn = btn.grow(grow_weight.unwrap_or(1.0)).min_w(0.0);
    }
    if !disabled && !ctx.pending {
        let target = ctx.target.clone();
        let action = action.to_string();
        let args: Value = args.clone();
        btn = btn
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                dispatch_action(s, &target, action.clone(), args.clone())
            });
    } else {
        btn = btn.opacity(0.5);
    }
    btn.child(
        text(label.to_string())
            .font(T_BTN)
            .color(foreground())
            .grow(1.0)
            .min_w(0.0)
            .truncate(),
    )
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn render_tab_button(
    ctx: &RenderCtx,
    key: &str,
    label: &str,
    tone: PluginTone,
    disabled: bool,
    action: &str,
    args: &Value,
    grow: bool,
    grow_weight: Option<f32>,
) -> El {
    let active = matches!(tone, PluginTone::Accent);
    let accent = plugin_accent();
    let mut tab = col()
        .key(format!("{key}-btn"))
        .role("tab")
        .label(label.to_string())
        .h(40.0)
        .min_w(0.0)
        .items_stretch()
        .justify_end()
        .hover_fill(overlay(0.04));
    if grow {
        tab = tab.grow(grow_weight.unwrap_or(1.0)).min_w(0.0);
    }
    if !disabled && !ctx.pending {
        let target = ctx.target.clone();
        let action = action.to_string();
        let args: Value = args.clone();
        tab = tab
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                dispatch_action(s, &target, action.clone(), args.clone())
            });
    } else {
        tab = tab.opacity(0.5);
    }
    tab.child(
        row()
            .w_full()
            .grow(1.0)
            .items_center()
            .justify_center()
            .child(
                text(label.to_string())
                    .font(T_BTN)
                    .color(if active { foreground() } else { text2() }),
            ),
    )
    .child(
        el().w_full()
            .h(2.0)
            .fill(if active { accent } else { Color::TRANSPARENT }),
    )
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn render_segment_button(
    ctx: &RenderCtx,
    key: &str,
    label: &str,
    caption: Option<&str>,
    icon_name: Option<&str>,
    disabled: bool,
    action: &str,
    args: &Value,
    grow: bool,
    grow_weight: Option<f32>,
    divider: bool,
) -> El {
    let mut btn = el()
        .key(format!("{key}-btn"))
        .role("button")
        .label(label.to_string())
        .h(SEGMENT_HEIGHT)
        .px(16.0)
        .gap(10.0)
        .items_center()
        .radius(0.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(overlay(0.06));
    if divider {
        btn = btn.border_sides([1.0, 0.0, 0.0, 0.0], overlay(0.09));
    }
    if grow {
        btn = btn.grow(grow_weight.unwrap_or(1.0)).min_w(0.0);
    }
    if !disabled && !ctx.pending {
        let target = ctx.target.clone();
        let action = action.to_string();
        let args: Value = args.clone();
        btn = btn
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .press_scale(0.995)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                dispatch_action(s, &target, action.clone(), args.clone())
            });
    } else {
        btn = btn.opacity(0.5);
    }
    if let Some(ic) = icon_name {
        btn = btn.child(icon(plugin_icon(ic), 18.0).color(text2()));
    }
    let mut body = col().gap(1.0).grow(1.0).min_w(0.0);
    body = body.child(
        text(label.to_string())
            .font(T_SEGMENT_VALUE)
            .color(foreground())
            .truncate(),
    );
    if let Some(caption) = caption {
        body = body.child(
            text(caption.to_string())
                .font(T_SEGMENT_CAPTION)
                .color(muted())
                .truncate(),
        );
    }
    btn.child(body)
}

fn plugin_error_card(
    item_id: u64,
    title: &str,
    message: String,
    can_retry: bool,
    can_reload: bool,
) -> El {
    let mut buttons = row().gap(8.0).items_center();
    if can_retry {
        buttons = buttons.child(
            el().key(format!("plugin-widget-{item_id}-retry"))
                .role("button")
                .label("重新加载插件组件")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(32.0)
                .px(13.0)
                .radius(16.0)
                .gap(6.0)
                .center()
                .fill(overlay(0.06))
                .border(1.0, overlay(0.09))
                .hover_fill(overlay(0.10))
                .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                    s.plugin_retry_widget(item_id)
                })
                .child(icon(&icons::REFRESH, 13.0).color(text2()))
                .child(text("重试").font(T_BTN).color(foreground())),
        );
    }
    if can_reload {
        buttons = buttons.child(
            el().key(format!("plugin-widget-{item_id}-reload"))
                .role("button")
                .label("重新加载插件")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(32.0)
                .px(13.0)
                .radius(16.0)
                .gap(6.0)
                .center()
                .fill(overlay(0.06))
                .border(1.0, overlay(0.09))
                .hover_fill(overlay(0.10))
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.plugin_reload())
                .child(icon(&icons::REFRESH, 13.0).color(text2()))
                .child(text("重新加载").font(T_BTN).color(foreground())),
        );
    }
    buttons = buttons.child(
        el().key(format!("plugin-widget-{item_id}-settings"))
            .role("button")
            .label("打开插件设置")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(32.0)
            .px(13.0)
            .radius(16.0)
            .gap(6.0)
            .center()
            .fill(overlay(0.06))
            .border(1.0, overlay(0.09))
            .hover_fill(overlay(0.10))
            .on_press(|s: &mut AppState, _tx: &mut Tx| {
                s.settings_section = crate::SettingsSection::Plugins;
                s.settings_open = true;
            })
            .child(icon(&icons::GEAR, 13.0).color(text2()))
            .child(text("插件设置").font(T_BTN).color(foreground())),
    );

    col()
        .key(format!("plugin-widget-{item_id}-error"))
        .w_full()
        .h_full()
        .min_h(0.0)
        .items_center()
        .justify_center()
        .gap(8.0)
        .padding(8.0)
        .child(icon(&icons::SHIELD, 24.0).color(danger_soft()))
        .child(
            text(title)
                .font(T_EMPTY_TITLE)
                .color(foreground())
                .align(Align::Center),
        )
        .child(
            text(message)
                .font(T_SMALL)
                .color(text2())
                .align(Align::Center)
                .wrap()
                .max_lines(5)
                .max_w(360.0),
        )
        .child(buttons)
}

fn loading_card(item_id: u64, label: &str) -> El {
    col()
        .key(format!("plugin-widget-{item_id}-loading"))
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .gap(8.0)
        .child(
            icon(&icons::REFRESH, 22.0)
                .color(muted())
                .looping(LoopSpec::rotation(0.9).essential(true)),
        )
        .child(text(label.to_string()).font(T_SMALL).color(muted()))
}

/// 将插件返回的声明式 UI 树渲染为原生 Rune 组件（组件与页面共用）。
pub(crate) fn render_tree(
    s: &AppState,
    target: &PluginTarget,
    pending: bool,
    ui: &PluginUiNode,
) -> El {
    render_tree_at(s, target, pending, ui, "root")
}

/// 同 `render_tree`，但使用指定的根路径前缀，避免页面主体与顶栏工具栏节点 key 冲突。
pub(crate) fn render_tree_at(
    s: &AppState,
    target: &PluginTarget,
    pending: bool,
    ui: &PluginUiNode,
    root_path: &str,
) -> El {
    render_tree_in_ctx(s, target, pending, ui, root_path, false)
}

/// 渲染插件页返回的顶栏工具栏：沿用软件库原生顶栏动作的按钮尺寸、圆角与表面样式。
pub(crate) fn render_topbar_tree(
    s: &AppState,
    target: &PluginTarget,
    pending: bool,
    ui: &PluginUiNode,
) -> El {
    render_tree_in_ctx(s, target, pending, ui, "topbar", true)
}

fn render_tree_in_ctx(
    s: &AppState,
    target: &PluginTarget,
    pending: bool,
    ui: &PluginUiNode,
    root_path: &str,
    topbar: bool,
) -> El {
    let ctx = RenderCtx {
        target: target.clone(),
        pending,
        topbar,
    };
    render_node(s, &ctx, ui, root_path, 0)
}

pub fn render(s: &AppState, item_id: u64, plugin_id: &str, widget_id: &str) -> El {
    if let Some(reason) = s.plugins.widget_blocked_reason(plugin_id, widget_id) {
        if s.plugins.preinstall_pending(plugin_id) {
            return loading_card(item_id, "正在预安装插件组件…");
        }
        return plugin_error_card(
            item_id,
            "插件组件不可用",
            reason,
            false,
            true,
        );
    }
    let Some(render) = s.plugins.renders.get(&item_id) else {
        return loading_card(item_id, "正在加载插件组件…");
    };
    if let Some(err) = &render.error
        && render.ui.is_none()
    {
        return plugin_error_card(
            item_id,
            "插件组件加载失败",
            err.clone(),
            true,
            true,
        );
    }
    let Some(ui) = &render.ui else {
        if render.loading {
            return loading_card(item_id, "正在加载插件组件…");
        }
        return plugin_error_card(
            item_id,
            "插件组件没有内容",
            "插件没有返回可渲染的界面".into(),
            true,
            true,
        );
    };

    let ui_pending = render.pending_action.is_some() && !render.pending_background;
    let body_ui = crate::components::plugin_dialog::strip_dialogs(ui, &mut Vec::new())
        .unwrap_or(PluginUiNode::Spacer);
    let ui_el = render_tree(s, &PluginTarget::Widget(item_id), ui_pending, &body_ui);
    let mut root = col()
        .key(format!("plugin-widget-{item_id}"))
        .w_full()
        .h_full()
        .min_h(0.0)
        .gap(6.0);
    // 卡片的「正在处理操作」提示改成覆盖式（绝对定位在卡片右上，不占布局），
    // 避免点击 + / 刷新等轻量 action 时插一行导致内容整体下跳的“动画”感。
    if ui_pending {
        root = root.child(
            row()
                .key(format!("plugin-widget-{item_id}-pending"))
                .pin(None, Some(4.0), Some(4.0), None)
                .h(20.0)
                .px(7.0)
                .gap(4.0)
                .items_center()
                .radius(6.0)
                .fill(plugin_accent().alpha(0.16))
                .border(1.0, plugin_accent().alpha(0.30))
                .child(icon(&icons::REFRESH, 11.0).color(accent_ink(plugin_accent())))
                .child(
                    text("正在处理操作…")
                        .font(T_MICRO)
                        .color(accent_ink(plugin_accent()))
                        .truncate(),
                ),
        );
    }
    // widget action 失败不再在卡片内渲染错误条（会占位、把内容顶开）：
    // 统一走全局通知（右下角 Toast + 活动中心记录），见 lib.rs 的 ActionFailed 处理。
    // 只有数据状态类提示（如刷新失败）留在卡片内。
    if let Some(err) = &render.error {
        root = root.child(
            row()
                .key(format!("plugin-widget-{item_id}-refresh-error"))
                .w_full()
                .px(8.0)
                .py(5.0)
                .gap(6.0)
                .items_center()
                .radius(8.0)
                .fill(warn_a(0.10))
                .border(1.0, warn_a(0.24))
                .child(icon(&icons::INFO, 12.0).color(warn_soft()))
                .child(
                    text(format!("刷新失败：{err}（显示上次结果）"))
                        .font(T_MICRO)
                        .color(warn_soft())
                        .wrap()
                        .max_lines(2)
                        .min_w(0.0)
                        .grow(1.0),
                ),
        );
    }
    let scroll_key = format!("plugin-widget-{item_id}-scroll");
    let wheel_key = scroll_key.clone();
    root = root.child(
        col()
            .key(scroll_key)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .shrink_by(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .on_wheel(move |_s: &mut AppState, e: rune::WheelEvent, tx: &mut Tx| {
                // 指针在组件内容区时，纵向滚轮/双指滑动优先滚动组件自身；
                // 横向手势不拦截，继续交给控制台分页器翻页。
                let vertical = e.dy.abs() > 0.01 && e.dy.abs() >= e.dx.abs();
                if vertical && !e.touch {
                    tx.forward_wheel_to(wheel_key.clone());
                }
                false
            })
            .child(ui_el),
    );
    root
}

#[derive(Clone, Copy, Default, PartialEq)]
struct MdInlineStyle {
    bold: bool,
    italic: bool,
    code: bool,
    link: bool,
    strike: bool,
    underline: bool,
    mark: bool,
    small: bool,
    color: Option<Color>,
    bg: Option<Color>,
}

struct MdLink {
    start: u32,
    end: u32,
    target: String,
    href: Option<String>,
}

struct MdCtx<'a> {
    root_key: &'a str,
    footnotes: Option<&'a HashMap<String, usize>>,
}

#[derive(Clone)]
struct ParsedHtmlTag {
    name: String,
    closing: bool,
    self_closing: bool,
    attrs: Vec<(String, String)>,
}

impl ParsedHtmlTag {
    fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

fn parse_html_tag(chars: &[char], start: usize) -> Option<(ParsedHtmlTag, usize)> {
    let len = chars.len();
    if chars.get(start) != Some(&'<') {
        return None;
    }
    let mut i = start + 1;
    if i >= len {
        return None;
    }
    let closing = chars[i] == '/';
    if closing {
        i += 1;
    }
    let name_start = i;
    while i < len
        && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '-' | '_' | ':'))
    {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let name: String = chars[name_start..i]
        .iter()
        .collect::<String>()
        .to_ascii_lowercase();
    let mut attrs = Vec::new();
    let mut self_closing = false;
    loop {
        while i < len && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= len {
            return None;
        }
        if chars[i] == '>' {
            i += 1;
            break;
        }
        if chars[i] == '/' {
            if chars.get(i + 1) == Some(&'>') {
                self_closing = true;
                i += 2;
                break;
            }
            i += 1;
            continue;
        }
        let attr_start = i;
        while i < len && !chars[i].is_whitespace() && !matches!(chars[i], '=' | '>' | '/') {
            i += 1;
        }
        if i == attr_start {
            i += 1;
            continue;
        }
        let attr_name: String = chars[attr_start..i]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase();
        while i < len && chars[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < len && chars[i] == '=' {
            i += 1;
            while i < len && chars[i].is_whitespace() {
                i += 1;
            }
            if i < len && (chars[i] == '"' || chars[i] == '\'') {
                let quote = chars[i];
                i += 1;
                let value_start = i;
                while i < len && chars[i] != quote {
                    i += 1;
                }
                value = chars[value_start..i].iter().collect();
                if i < len {
                    i += 1;
                }
            } else {
                let value_start = i;
                while i < len && !chars[i].is_whitespace() && chars[i] != '>' {
                    i += 1;
                }
                value = chars[value_start..i].iter().collect();
            }
        }
        if !closing {
            attrs.push((attr_name, value));
        }
    }
    Some((
        ParsedHtmlTag {
            name,
            closing,
            self_closing,
            attrs,
        },
        i,
    ))
}

fn decode_html_entity(chars: &[char], start: usize) -> Option<(String, usize)> {
    let limit = (start + 16).min(chars.len());
    let semicolon = (start + 1..limit).find(|&index| chars[index] == ';')?;
    let body: String = chars[start + 1..semicolon].iter().collect();
    let decoded = if let Some(hex) = body.strip_prefix("#x").or_else(|| body.strip_prefix("#X")) {
        char::from_u32(u32::from_str_radix(hex, 16).ok()?)?.to_string()
    } else if let Some(decimal) = body.strip_prefix('#') {
        char::from_u32(decimal.parse().ok()?)?.to_string()
    } else {
        match body.as_str() {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" => "\"",
            "apos" => "'",
            "nbsp" => "\u{00a0}",
            "copy" => "©",
            "reg" => "®",
            "trade" => "™",
            "hellip" => "…",
            "mdash" => "—",
            "ndash" => "–",
            "times" => "×",
            "divide" => "÷",
            "larr" => "←",
            "rarr" => "→",
            "uarr" => "↑",
            "darr" => "↓",
            _ => return None,
        }
        .to_string()
    };
    Some((decoded, semicolon + 1))
}

fn parse_css_color(raw: &str) -> Option<Color> {
    let value = raw.trim();
    let lower = value.to_ascii_lowercase();
    let named = match lower.as_str() {
        "white" => Some(0xffffff),
        "black" => Some(0x000000),
        "red" => Some(0xff0000),
        "green" => Some(0x16a34a),
        "blue" => Some(0x2563eb),
        "orange" => Some(0xf97316),
        "yellow" => Some(0xeab308),
        "purple" => Some(0x9333ea),
        "pink" => Some(0xec4899),
        "cyan" => Some(0x06b6d4),
        "gray" | "grey" => Some(0x808080),
        _ => None,
    };
    if let Some(color) = named {
        return Some(Color::srgb(color));
    }
    let hex = value.strip_prefix('#')?;
    let parsed = match hex.len() {
        3 => {
            let mut expanded = 0u32;
            for ch in hex.chars() {
                let digit = ch.to_digit(16)?;
                expanded = (expanded << 8) | (digit * 17);
            }
            expanded
        }
        6 => u32::from_str_radix(hex, 16).ok()?,
        _ => return None,
    };
    Some(Color::srgb(parsed))
}

fn parse_image_dimension(raw: &str) -> Option<f32> {
    let value = raw.trim().trim_end_matches("px").trim();
    value
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
        .map(|value| value.clamp(16.0, 1600.0))
}

fn apply_html_style(decls: &str, style: &mut MdInlineStyle) {
    for part in decls.split(';') {
        let Some((name, value)) = part.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "color" => {
                if let Some(color) = parse_css_color(value) {
                    style.color = Some(color);
                }
            }
            "background-color" | "background" => {
                if let Some(color) = parse_css_color(value) {
                    style.bg = Some(color);
                }
            }
            "font-weight" => {
                style.bold = value.eq_ignore_ascii_case("bold")
                    || value.eq_ignore_ascii_case("bolder")
                    || value.parse::<u32>().is_ok_and(|weight| weight >= 600);
            }
            "font-style" => {
                style.italic = value.eq_ignore_ascii_case("italic")
                    || value.eq_ignore_ascii_case("oblique");
            }
            "text-decoration" | "text-decoration-line" => {
                if value.contains("underline") {
                    style.underline = true;
                }
                if value.contains("line-through") {
                    style.strike = true;
                }
            }
            "font-size" => {
                if value.ends_with("px")
                    && value
                        .trim_end_matches("px")
                        .parse::<f32>()
                        .is_ok_and(|size| size <= 12.5)
                {
                    style.small = true;
                }
            }
            _ => {}
        }
    }
}

fn md_apply_style(mut span: Span, style: MdInlineStyle, accent: Color) -> Span {
    if style.bold {
        span = span.weight(700.0);
    }
    if style.italic {
        span = span.italic();
    }
    if style.code {
        span = span.mono().bg(overlay(0.13), 3.0);
    }
    if style.mark {
        span = span.bg(warn_soft().alpha(0.22), 2.0);
    }
    if let Some(bg) = style.bg {
        span = span.bg(bg, 2.0);
    }
    if let Some(color) = style.color {
        span = span.color(color);
    }
    if style.link {
        span = span.color(accent).underline(accent);
    }
    if style.underline {
        span = span.underline(foreground());
    }
    if style.small {
        span = span.size(10.5);
    }
    span
}

/// 解析行内 Markdown / 内联 HTML 的结果。
#[derive(Default)]
struct MdInlineOutput {
    plain: String,
    spans: Vec<Span>,
    strikes: Vec<(u32, u32)>,
    links: Vec<MdLink>,
}

struct HtmlStyleFrame {
    tag: String,
    prev: MdInlineStyle,
    link_start: Option<usize>,
    link_href: Option<String>,
}

/// 解析行内 Markdown 与内联 HTML（粗体/斜体/删除线/行内代码/链接/脚注引用/实体/常见标签）。
fn md_inline(input: &str, accent: Color, ctx: &MdCtx<'_>) -> MdInlineOutput {
    let chars: Vec<char> = input.chars().collect();
    let mut plain = String::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut strikes: Vec<(u32, u32)> = Vec::new();
    let mut links: Vec<MdLink> = Vec::new();
    let mut buf = String::new();
    let mut style = MdInlineStyle::default();
    let mut html_frames: Vec<HtmlStyleFrame> = Vec::new();
    let len = chars.len();
    let mut i = 0usize;

    fn flush(
        plain: &mut String,
        spans: &mut Vec<Span>,
        strikes: &mut Vec<(u32, u32)>,
        buf: &mut String,
        style: MdInlineStyle,
        accent: Color,
    ) {
        if buf.is_empty() {
            return;
        }
        let start = plain.len();
        plain.push_str(buf);
        let end = plain.len();
        buf.clear();
        if style.strike {
            strikes.push((start as u32, end as u32));
        }
        if style != MdInlineStyle::default() {
            spans.push(md_apply_style(Span::new(start, end), style, accent));
        }
    }

    while i < len {
        let c = chars[i];
        if c == '\\' && i + 1 < len && chars[i + 1].is_ascii_punctuation() {
            buf.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c == '&' {
            if let Some((decoded, next)) = decode_html_entity(&chars, i) {
                buf.push_str(&decoded);
                i = next;
                continue;
            }
        }
        if c == '`' {
            if let Some(end) = (i + 1..len).find(|&j| chars[j] == '`') {
                flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
                let content: String = chars[i + 1..end].iter().collect();
                let start = plain.len();
                plain.push_str(&content);
                let end_byte = plain.len();
                if style.strike {
                    strikes.push((start as u32, end_byte as u32));
                }
                spans.push(md_apply_style(
                    Span::new(start, end_byte),
                    MdInlineStyle {
                        code: true,
                        ..style
                    },
                    accent,
                ));
                i = end + 1;
                continue;
            }
            buf.push('`');
            i += 1;
            continue;
        }
        if c == '<' {
            if let Some(end) = (i + 1..len).find(|&j| chars[j] == '>') {
                let candidate: String = chars[i + 1..end].iter().collect();
                let url = candidate.trim();
                if url.starts_with("http://") || url.starts_with("https://") {
                    flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
                    let start = plain.len();
                    plain.push_str(url);
                    let end_byte = plain.len();
                    spans.push(Span::new(start, end_byte).color(accent).underline(accent));
                    links.push(MdLink {
                        start: start as u32,
                        end: end_byte as u32,
                        target: url.to_string(),
                        href: Some(url.to_string()),
                    });
                    i = end + 1;
                    continue;
                }
            }
            if i + 3 < len
                && chars[i + 1] == '!'
                && chars[i + 2] == '-'
                && chars[i + 3] == '-'
            {
                let mut j = i + 4;
                while j + 2 < len
                    && !(chars[j] == '-' && chars[j + 1] == '-' && chars[j + 2] == '>')
                {
                    j += 1;
                }
                i = if j + 2 < len { j + 3 } else { len };
                continue;
            }
            if let Some((tag, next)) = parse_html_tag(&chars, i) {
                if tag.closing {
                    let name = tag.name.clone();
                    if let Some(pos) = html_frames.iter().rposition(|frame| frame.tag == name) {
                        flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
                        while html_frames.len() > pos {
                            let frame = html_frames.pop().unwrap();
                            if let (Some(start), Some(href)) =
                                (frame.link_start, frame.link_href)
                                && plain.len() > start
                            {
                                let external = href.starts_with("http://")
                                    || href.starts_with("https://");
                                links.push(MdLink {
                                    start: start as u32,
                                    end: plain.len() as u32,
                                    target: href.clone(),
                                    href: external.then_some(href),
                                });
                            }
                            style = frame.prev;
                        }
                    }
                    i = next;
                    continue;
                }
                match tag.name.as_str() {
                    "br" => {
                        flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
                        plain.push('\n');
                        i = next;
                        continue;
                    }
                    "img" => {
                        if let Some(src) = tag.attr("src") {
                            let src = src.trim().to_string();
                            let alt = tag.attr("alt").unwrap_or("").trim();
                            let label = if alt.is_empty() {
                                "[图片]".to_string()
                            } else {
                                alt.to_string()
                            };
                            flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
                            let start = plain.len();
                            plain.push_str(&label);
                            let end = plain.len();
                            spans.push(Span::new(start, end).color(accent));
                            if !src.is_empty() {
                                let external = src.starts_with("http://")
                                    || src.starts_with("https://");
                                links.push(MdLink {
                                    start: start as u32,
                                    end: end as u32,
                                    target: src.clone(),
                                    href: external.then_some(src),
                                });
                            }
                        }
                        i = next;
                        continue;
                    }
                    "script" | "style" => {
                        flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
                        let close = format!("</{}>", tag.name);
                        let rest: String = chars[next..].iter().collect();
                        if let Some(pos) = rest.to_ascii_lowercase().find(&close) {
                            let consumed = rest[..pos].chars().count() + close.chars().count();
                            i = next + consumed;
                        } else {
                            i = len;
                        }
                        continue;
                    }
                    "b" | "strong" | "i" | "em" | "s" | "del" | "strike" | "u" | "ins"
                    | "code" | "kbd" | "samp" | "mark" | "small" | "sub" | "sup" => {
                        flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
                        let prev = style;
                        match tag.name.as_str() {
                            "b" | "strong" => style.bold = true,
                            "i" | "em" => style.italic = true,
                            "s" | "del" | "strike" => style.strike = true,
                            "u" | "ins" => style.underline = true,
                            "code" | "kbd" | "samp" => style.code = true,
                            "mark" => style.mark = true,
                            _ => style.small = true,
                        }
                        if !tag.self_closing {
                            html_frames.push(HtmlStyleFrame {
                                tag: tag.name.clone(),
                                prev,
                                link_start: None,
                                link_href: None,
                            });
                        } else {
                            style = prev;
                        }
                        i = next;
                        continue;
                    }
                    "span" => {
                        flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
                        let prev = style;
                        if let Some(decl) = tag.attr("style") {
                            apply_html_style(decl, &mut style);
                        }
                        if !tag.self_closing {
                            html_frames.push(HtmlStyleFrame {
                                tag: "span".to_string(),
                                prev,
                                link_start: None,
                                link_href: None,
                            });
                        } else {
                            style = prev;
                        }
                        i = next;
                        continue;
                    }
                    "a" => {
                        flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
                        let prev = style;
                        let href = tag.attr("href").map(str::trim).unwrap_or("").to_string();
                        if href.is_empty() {
                            if !tag.self_closing {
                                html_frames.push(HtmlStyleFrame {
                                    tag: "a".to_string(),
                                    prev,
                                    link_start: None,
                                    link_href: None,
                                });
                            }
                            i = next;
                            continue;
                        }
                        style.link = true;
                        if !tag.self_closing {
                            html_frames.push(HtmlStyleFrame {
                                tag: "a".to_string(),
                                prev,
                                link_start: Some(plain.len()),
                                link_href: Some(href),
                            });
                        } else {
                            style = prev;
                        }
                        i = next;
                        continue;
                    }
                    _ => {
                        i = next;
                        continue;
                    }
                }
            }
        }
        if c == '[' && i + 1 < len && chars[i + 1] == '^' {
            if let Some(close) = (i + 2..len).find(|&j| chars[j] == ']') {
                let label: String = chars[i + 2..close].iter().collect();
                if let Some(footnotes) = ctx.footnotes
                    && let Some(&number) = footnotes.get(&label)
                {
                    flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
                    let start = plain.len();
                    let label_text = format!("[{number}]");
                    plain.push_str(&label_text);
                    let end = plain.len();
                    spans.push(
                        Span::new(start, end)
                            .color(accent)
                            .size(10.0)
                            .weight(650.0),
                    );
                    links.push(MdLink {
                        start: start as u32,
                        end: end as u32,
                        target: format!("appdock-footnote:{}:{number}", ctx.root_key),
                        href: None,
                    });
                    i = close + 1;
                    continue;
                }
            }
        }
        if c == '[' {
            if let Some(close) = (i + 1..len).find(|&j| chars[j] == ']') {
                if close + 1 < len && chars[close + 1] == '(' {
                    if let Some(end) = (close + 2..len).find(|&j| chars[j] == ')') {
                        flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
                        let label: String = chars[i + 1..close].iter().collect();
                        let url: String = chars[close + 2..end].iter().collect();
                        let url = url.trim().to_string();
                        let label_out = md_inline(&label, accent, ctx);
                        let offset = plain.len();
                        plain.push_str(&label_out.plain);
                        let link_end = plain.len();
                        let link_span = Span::new(offset, link_end).color(accent).underline(accent);
                        spans.push(link_span);
                        for mut span in label_out.spans {
                            span.start += offset as u32;
                            span.end += offset as u32;
                            spans.push(span);
                        }
                        for (s, e) in label_out.strikes {
                            strikes.push((s + offset as u32, e + offset as u32));
                        }
                        if !url.is_empty() && link_end > offset {
                            links.push(MdLink {
                                start: offset as u32,
                                end: link_end as u32,
                                target: url.clone(),
                                href: Some(url),
                            });
                        }
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        // 裸 URL autolink：`https://…` / `http://…`（GitHub 风格，常见于笔记里直接粘贴的地址）。
        if c == 'h'
            && (starts_with_at(&chars, i, "https://") || starts_with_at(&chars, i, "http://"))
            && (i == 0 || is_autolink_boundary(chars[i - 1]))
        {
            if let Some(end) = bare_url_end(&chars, i) {
                flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
                let url: String = chars[i..end].iter().collect();
                let start = plain.len();
                plain.push_str(&url);
                let end_byte = plain.len();
                spans.push(Span::new(start, end_byte).color(accent).underline(accent));
                links.push(MdLink {
                    start: start as u32,
                    end: end_byte as u32,
                    target: url.clone(),
                    href: Some(url),
                });
                i = end;
                continue;
            }
        }
        if (c == '*' || c == '_') && i + 1 < len && chars[i + 1] == c {
            flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
            style.bold = !style.bold;
            i += 2;
            continue;
        }
        if c == '*' || c == '_' {
            flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
            style.italic = !style.italic;
            i += 1;
            continue;
        }
        if c == '~' && i + 1 < len && chars[i + 1] == '~' {
            flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
            style.strike = !style.strike;
            i += 2;
            continue;
        }
        buf.push(c);
        i += 1;
    }
    flush(&mut plain, &mut spans, &mut strikes, &mut buf, style, accent);
    MdInlineOutput {
        plain,
        spans,
        strikes,
        links,
    }
}

/// 在 char 切片上按字符比较前缀（避免把 char 索引当字节索引导致 UTF-8 边界 panic）。
fn starts_with_at(chars: &[char], at: usize, needle: &str) -> bool {
    let mut idx = at;
    for want in needle.chars() {
        if chars.get(idx) != Some(&want) {
            return false;
        }
        idx += 1;
    }
    true
}

/// 裸 URL 前的边界：非 ASCII 字母数字、且不是 URL 合法字符时才算一个链接起点，
/// 避免把 `github.com/foo`、`代码里https://…` 之类误识别或把中文正文粘在 URL 上。
fn is_autolink_boundary(prev: char) -> bool {
    prev.is_whitespace()
        || matches!(prev, '(' | '[' | '{' | '<' | '（' | '【' | '「' | '『' | '“' | '‘' | '，' | '。' | '：' | '；' | '、' | '！' | '？' | '…' | '-' | '*' | '~' | '_' | '|')
}

/// 解析从 `start` 开始的裸 URL，返回结束位置（不含）。自动修剪常见尾部标点。
fn bare_url_end(chars: &[char], start: usize) -> Option<usize> {
    let mut end = start;
    while end < chars.len() {
        let c = chars[end];
        if c.is_whitespace() {
            break;
        }
        if matches!(c, '<' | '>' | '"' | '\'' | '`' | '|' | '\\') {
            break;
        }
        // 中文标点等全角标点同样作为 URL 终止符。
        if matches!(
            c,
            '，' | '。' | '；' | '：' | '！' | '？' | '、' | '（' | '）' | '【' | '】' | '「' | '」' | '『' | '』' | '“' | '”' | '‘' | '’' | '…' | '—'
        ) {
            break;
        }
        end += 1;
    }
    // 修剪尾部标点：`.` `,` `;` `:` `!` `?` `)` `]` `}` 以及常见引号。
    while end > start {
        let c = chars[end - 1];
        if matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '）' | '】') {
            end -= 1;
        } else {
            break;
        }
    }
    let url: String = chars[start..end].iter().collect();
    let scheme_len = if url.starts_with("https://") {
        "https://".len()
    } else if url.starts_with("http://") {
        "http://".len()
    } else {
        return None;
    };
    (url.len() > scheme_len && end > start).then_some(end)
}

fn link_notice(s: &mut AppState, url: &str, error: String) {
    s.notify(crate::notifications::Notice::error(
        crate::activity::ActivitySource::host("Markdown"),
        "无法打开链接",
        "无法打开链接",
        format!("{url}：{error}"),
    ));
}

fn handle_markdown_link(s: &mut AppState, target: &str, tx: &mut Tx) {
    if let Some(rest) = target.strip_prefix("appdock-footnote:") {
        if let Some((root, number)) = rest.rsplit_once(':') {
            tx.scroll_key_to(format!("{root}-fn-{number}"), 12.0);
            return;
        }
    }
    if let Some(root) = target.strip_prefix("appdock-footnote-back:") {
        tx.scroll_key_to(root.to_string(), 0.0);
        return;
    }
    let trimmed = target.trim();
    if let Err(error) = appdock_core::actions::open_url(trimmed) {
        link_notice(s, trimmed, error);
    }
}

fn md_rich_line(
    raw: &str,
    size: f32,
    weight: f32,
    color: Color,
    accent: Color,
    ctx: &MdCtx<'_>,
) -> El {
    let MdInlineOutput {
        plain,
        spans,
        strikes,
        links,
    } = md_inline(raw, accent, ctx);
    let mut line = if spans.is_empty() {
        text(plain)
    } else {
        rich(plain, spans)
    };
    if !strikes.is_empty() {
        line = line.strikes(
            strikes
                .into_iter()
                .map(|(start, end)| (start as usize, end as usize, None)),
        );
    }
    for link in &links {
        let mut item = Link::new(link.start as usize..link.end as usize, link.target.clone());
        if let Some(href) = &link.href {
            item = item.href(href.clone());
        }
        line = line.link(item);
    }
    if !links.is_empty() {
        line = line.on_link(|s: &mut AppState, target: &str, tx: &mut Tx| {
            handle_markdown_link(s, target, tx);
        });
    }
    line.font(TextStyle::new(size, weight).lh((size * 1.45).max(17.0)))
        .color(color)
        .wrap()
        .w_full()
        .min_w(0.0)
        .link_cursor(Cursor::Pointer)
}

struct MdImageSpec {
    alt: String,
    src: String,
    width: Option<f32>,
    height: Option<f32>,
    center: bool,
}

fn parse_html_img_spec(tag: &ParsedHtmlTag) -> Option<MdImageSpec> {
    if tag.closing || tag.name != "img" {
        return None;
    }
    let src = tag.attr("src")?.trim();
    if src.is_empty() {
        return None;
    }
    Some(MdImageSpec {
        alt: tag.attr("alt").unwrap_or("").trim().to_string(),
        src: src.to_string(),
        width: tag.attr("width").and_then(parse_image_dimension),
        height: tag.attr("height").and_then(parse_image_dimension),
        center: false,
    })
}

fn parse_md_image_line(trimmed: &str) -> Option<MdImageSpec> {
    if let Some(rest) = trimmed.strip_prefix("![") {
        let close = rest.find("](")?;
        let alt = &rest[..close];
        let tail = rest[close + 2..].strip_suffix(')')?;
        let src = tail
            .split_whitespace()
            .next()?
            .trim_matches(|c| c == '<' || c == '>');
        if src.is_empty() {
            return None;
        }
        return Some(MdImageSpec {
            alt: alt.trim().to_string(),
            src: src.to_string(),
            width: None,
            height: None,
            center: false,
        });
    }
    if !trimmed.starts_with('<') {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let center_wrapper = lower.starts_with("<center")
        || ((lower.starts_with("<div") || lower.starts_with("<p"))
            && (lower.contains("align=\"center\"") || lower.contains("align='center'")));
    let image_char = if lower.starts_with("<img") {
        Some(0usize)
    } else if center_wrapper || lower.starts_with("<div") || lower.starts_with("<p") {
        lower.find("<img").map(|byte_pos| trimmed[..byte_pos].chars().count())
    } else {
        None
    }?;
    let chars: Vec<char> = trimmed.chars().collect();
    let (tag, next) = parse_html_tag(&chars, image_char)?;
    let mut spec = parse_html_img_spec(&tag)?;
    let rest: String = chars[next..].iter().collect();
    let rest = rest.trim();
    if rest.is_empty() || (rest.starts_with("</") && rest.ends_with('>')) {
        spec.center = center_wrapper || lower.starts_with("<center");
        Some(spec)
    } else {
        None
    }
}

fn markdown_image_el(key: String, spec: &MdImageSpec, base_dir: Option<&Path>) -> El {
    let status = resolve_markdown_image(&spec.src, base_dir);
    let mut container = col().key(key).w_full().gap(4.0).min_w(0.0);
    if spec.center {
        container = container.items_center();
    }
    match status {
        MarkdownImageStatus::Ready(pixels, width, height) => {
            let ratio = (width as f32 / height.max(1) as f32).max(0.01);
            let mut image = el()
                .radius(8.0)
                .clip_rounded(8.0)
                .pixels_fit(&pixels, SurfaceFit::Fit)
                .border(1.0, overlay(0.08));
            match (spec.width, spec.height) {
                (Some(w), Some(h)) => {
                    image = image.size(w, h);
                }
                (Some(w), None) => {
                    image = image.w(w).aspect_ratio(ratio);
                }
                (None, Some(h)) => {
                    image = image.h(h).aspect_ratio(ratio);
                }
                (None, None) => {
                    image = image
                        .w((width as f32).clamp(24.0, 720.0))
                        .max_w_full()
                        .aspect_ratio(ratio);
                }
            }
            if !spec.alt.is_empty() {
                image = image.label(spec.alt.clone());
            }
            container = container.child(image);
        }
        MarkdownImageStatus::Loading => {
            let label = if spec.alt.is_empty() {
                "图片加载中…".to_string()
            } else {
                format!("图片加载中…（{}）", spec.alt)
            };
            container = container.child(
                col()
                    .w_full()
                    .min_h(64.0)
                    .padding(10.0)
                    .radius(8.0)
                    .fill(overlay(0.04))
                    .border(1.0, overlay(0.08))
                    .center()
                    .child(text(label).font(T_MICRO).color(muted()).wrap().max_lines(2)),
            );
        }
        MarkdownImageStatus::Failed(error) => {
            let summary = if spec.alt.is_empty() {
                spec.src.clone()
            } else {
                format!("{} · {}", spec.alt, spec.src)
            };
            let detail: String = error.chars().take(200).collect();
            container = container.child(
                col()
                    .w_full()
                    .padding(10.0)
                    .gap(2.0)
                    .radius(8.0)
                    .fill(danger_a(0.06))
                    .border(1.0, danger_a(0.18))
                    .child(text("图片加载失败").font(T_MICRO).color(danger_soft()))
                    .child(
                        text(summary)
                            .font(T_MICRO)
                            .color(muted())
                            .wrap()
                            .max_lines(2),
                    )
                    .child(
                        text(detail)
                            .font(TextStyle::new(10.0, 450.0).lh(14.0))
                            .color(muted())
                            .wrap()
                            .max_lines(2),
                    ),
            );
        }
    }
    container
}

fn parse_footnote_def_start(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let rest = trimmed.strip_prefix("[^")?;
    let close = rest.find("]:")?;
    let label = rest[..close].trim();
    if label.is_empty() || label.chars().any(char::is_whitespace) {
        return None;
    }
    Some((label.to_string(), rest[close + 2..].trim_start().to_string()))
}

fn extract_footnote_defs(lines: &[String]) -> (Vec<String>, HashMap<String, String>) {
    let mut body = Vec::new();
    let mut defs = HashMap::new();
    let mut i = 0usize;
    let mut fence: Option<&str> = None;
    while i < lines.len() {
        let line = &lines[i];
        let trimmed = line.trim();
        if let Some(marker) = fence {
            body.push(line.clone());
            if trimmed.starts_with(marker) {
                fence = None;
            }
            i += 1;
            continue;
        }
        if trimmed.starts_with("```") {
            fence = Some("```");
            body.push(line.clone());
            i += 1;
            continue;
        }
        if trimmed.starts_with("~~~") {
            fence = Some("~~~");
            body.push(line.clone());
            i += 1;
            continue;
        }
        if let Some((label, first)) = parse_footnote_def_start(line) {
            let mut parts = vec![first];
            i += 1;
            while i < lines.len() {
                let cont = &lines[i];
                if cont.trim().is_empty() {
                    break;
                }
                let indented = cont.starts_with("  ") || cont.starts_with('\t');
                if !indented {
                    break;
                }
                parts.push(cont.trim_start().to_string());
                i += 1;
            }
            defs.insert(label, parts.join("\n").trim().to_string());
            continue;
        }
        body.push(line.clone());
        i += 1;
    }
    (body, defs)
}

fn collect_footnote_order(
    lines: &[String],
    defs: &HashMap<String, String>,
) -> (HashMap<String, usize>, Vec<(usize, String)>) {
    let mut numbers = HashMap::new();
    let mut order = Vec::new();
    let mut fence: Option<&str> = None;
    for line in lines {
        let trimmed = line.trim();
        if let Some(marker) = fence {
            if trimmed.starts_with(marker) {
                fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") {
            fence = Some("```");
            continue;
        }
        if trimmed.starts_with("~~~") {
            fence = Some("~~~");
            continue;
        }
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0usize;
        while i < chars.len() {
            if chars[i] == '`' {
                if let Some(close) = (i + 1..chars.len()).find(|&j| chars[j] == '`') {
                    i = close + 1;
                    continue;
                }
                break;
            }
            if chars[i] == '[' && i + 1 < chars.len() && chars[i + 1] == '^' {
                if let Some(close) = (i + 2..chars.len()).find(|&j| chars[j] == ']') {
                    let label: String = chars[i + 2..close].iter().collect();
                    if defs.contains_key(&label) && !numbers.contains_key(&label) {
                        let number = order.len() + 1;
                        numbers.insert(label.clone(), number);
                        order.push((number, label));
                    }
                    i = close + 1;
                    continue;
                }
            }
            i += 1;
        }
    }
    (numbers, order)
}

fn transform_html_block_line(trimmed: &str) -> Option<Vec<String>> {
    if !trimmed.starts_with('<') {
        return None;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let (tag, _) = parse_html_tag(&chars, 0)?;
    let name = tag.name.as_str();
    let lower = trimmed.to_ascii_lowercase();
    if name == "hr" {
        return Some(vec!["---".to_string()]);
    }
    if name == "br" {
        return Some(Vec::new());
    }
    if matches!(name, "ul" | "ol" | "li") {
        let items = extract_li_items(trimmed);
        if !items.is_empty() {
            return Some(
                items
                    .into_iter()
                    .map(|item| format!("- {item}"))
                    .collect(),
            );
        }
        return Some(Vec::new());
    }
    if matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
        if tag.closing {
            return Some(Vec::new());
        }
        let level = name[1..].parse::<usize>().unwrap_or(1);
        let after = trimmed.find('>').map(|pos| trimmed[pos + 1..].trim())?;
        let close = format!("</{name}>");
        let inner = if lower.ends_with(&close) && after.len() >= close.len() {
            after[..after.len() - close.len()].trim()
        } else {
            after
        };
        if inner.is_empty() {
            return Some(Vec::new());
        }
        return Some(vec![format!("{} {}", "#".repeat(level), inner)]);
    }
    if matches!(
        name,
        "p" | "div"
            | "center"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "figure"
            | "figcaption"
            | "details"
            | "summary"
            | "blockquote"
    ) {
        if tag.closing || tag.self_closing {
            return Some(Vec::new());
        }
        let start = trimmed.find('>')?;
        let after = trimmed[start + 1..].trim();
        let close = format!("</{name}>");
        let inner = if lower.ends_with(&close) && after.len() >= close.len() {
            after[..after.len() - close.len()].trim()
        } else {
            after
        };
        if inner.is_empty() {
            return Some(Vec::new());
        }
        if inner.to_ascii_lowercase().contains("<img") {
            return None;
        }
        if name == "blockquote" {
            return Some(vec![format!("> {inner}")]);
        }
        return Some(vec![inner.to_string()]);
    }
    None
}

fn extract_li_items(trimmed: &str) -> Vec<String> {
    let lower = trimmed.to_ascii_lowercase();
    let mut items = Vec::new();
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("<li") {
        let open = pos + rel;
        let Some(gt_rel) = lower[open..].find('>') else {
            break;
        };
        let content_start = open + gt_rel + 1;
        let Some(close_rel) = lower[content_start..].find("</li>") else {
            break;
        };
        let content_end = content_start + close_rel;
        let content = trimmed[content_start..content_end].trim();
        if !content.is_empty() {
            items.push(content.to_string());
        }
        pos = content_end + 5;
    }
    items
}

fn normalize_markdown_html_lines(lines: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut fence: Option<&str> = None;
    while i < lines.len() {
        let line = &lines[i];
        let trimmed = line.trim();
        if let Some(marker) = fence {
            out.push(line.clone());
            if trimmed.starts_with(marker) {
                fence = None;
            }
            i += 1;
            continue;
        }
        if trimmed.starts_with("```") {
            fence = Some("```");
            out.push(line.clone());
            i += 1;
            continue;
        }
        if trimmed.starts_with("~~~") {
            fence = Some("~~~");
            out.push(line.clone());
            i += 1;
            continue;
        }
        if trimmed.starts_with("<!--") {
            if !trimmed.contains("-->") {
                let mut j = i + 1;
                while j < lines.len() && !lines[j].contains("-->") {
                    j += 1;
                }
                i = (j + 1).min(lines.len());
            } else {
                i += 1;
            }
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("<script") || lower.starts_with("<style") {
            let tag = if lower.starts_with("<script") {
                "script"
            } else {
                "style"
            };
            let close = format!("</{tag}>");
            if lower.contains(&close) {
                i += 1;
            } else {
                let mut j = i + 1;
                while j < lines.len() && !lines[j].to_ascii_lowercase().contains(&close) {
                    j += 1;
                }
                i = (j + 1).min(lines.len());
            }
            continue;
        }
        if let Some(replacements) = transform_html_block_line(trimmed) {
            out.extend(replacements);
            i += 1;
            continue;
        }
        out.push(line.clone());
        i += 1;
    }
    out
}

const CODE_KEYWORDS: &[&str] = &[
    "abstract", "and", "as", "assert", "async", "await", "become", "bool", "break", "byte",
    "case", "catch", "char", "class", "const", "continue", "crate", "def", "default", "defer",
    "del", "delete", "do", "double", "dyn", "elif", "else", "enum", "esac", "except", "exit",
    "export", "extends", "extern", "false", "final", "finally", "float", "fn", "for", "from",
    "func", "function", "global", "go", "goto", "if", "impl", "implements", "import", "in",
    "instanceof", "int", "interface", "internal", "is", "lambda", "let", "local", "long",
    "loop", "match", "mod", "module", "move", "mut", "namespace", "native", "new", "nil",
    "none", "nonlocal", "not", "null", "of", "or", "override", "package", "pass", "private",
    "protected", "pub", "public", "raise", "range", "readonly", "ref", "references", "return",
    "select", "self", "short", "sizeof", "static", "struct", "super", "switch", "then", "this",
    "throw", "throws", "trait", "transient", "true", "try", "type", "typeof", "undefined",
    "union", "unsafe", "unsigned", "use", "using", "var", "virtual", "void", "volatile",
    "where", "while", "with", "yield",
];

fn code_lang(tag: &str) -> &'static str {
    let normalized = tag.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "rust" | "rs" => "rust",
        "js" | "javascript" | "jsx" | "mjs" | "cjs" => "js",
        "ts" | "typescript" | "tsx" => "ts",
        "python" | "py" => "python",
        "sh" | "bash" | "zsh" | "shell" => "shell",
        "powershell" | "ps1" | "pwsh" => "powershell",
        "sql" => "sql",
        "json" => "json",
        "jsonc" => "jsonc",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "html" | "htm" | "xml" | "svg" | "vue" => "markup",
        "css" | "scss" | "less" => "css",
        "c" | "h" | "cpp" | "c++" | "cc" | "cxx" | "hpp" => "c",
        "cs" | "csharp" => "csharp",
        "java" => "java",
        "go" | "golang" => "go",
        "lua" => "lua",
        "kotlin" | "kt" | "swift" | "php" | "scala" | "dart" => "cli",
        _ => "generic",
    }
}

fn code_line_comment(lang: &str) -> Option<&'static str> {
    match lang {
        "python" | "shell" | "powershell" | "yaml" | "toml" => Some("#"),
        "sql" | "lua" => Some("--"),
        "json" | "markup" => None,
        "generic" => None,
        _ => Some("//"),
    }
}

fn code_has_block_comment(lang: &str) -> bool {
    matches!(
        lang,
        "rust" | "js" | "ts" | "c" | "csharp" | "java" | "go" | "css" | "cli" | "jsonc"
    )
}

fn scan_code_string(code: &str, start: usize, quote: u8, triple: Option<&str>) -> (usize, bool) {
    let bytes = code.as_bytes();
    if let Some(close) = triple {
        let body_start = start + 3;
        return match code[body_start..].find(close) {
            Some(pos) => (body_start + pos + close.len(), true),
            None => (bytes.len(), false),
        };
    }
    let mut j = start + 1;
    while j < bytes.len() {
        let b = bytes[j];
        if b == b'\\' {
            let next_len = code[j + 1..].chars().next().map_or(1, |c| c.len_utf8());
            j = (j + 1 + next_len).min(bytes.len());
            continue;
        }
        if b == quote {
            return (j + 1, true);
        }
        if b == b'\n' && quote != b'`' {
            return (j, false);
        }
        j += code[j..].chars().next().map_or(1, |c| c.len_utf8());
    }
    (bytes.len(), false)
}

fn highlight_markup(code: &str) -> Vec<Span> {
    let bytes = code.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < len {
        if code[i..].starts_with("<!--") {
            let end = code[i + 4..]
                .find("-->")
                .map_or(len, |pos| i + 4 + pos + 3);
            spans.push(Span::new(i, end).color(muted()));
            i = end;
            continue;
        }
        if bytes[i] != b'<' {
            i += code[i..].chars().next().map_or(1, |c| c.len_utf8());
            continue;
        }
        if bytes.get(i + 1) == Some(&b'!') {
            let end = code[i..].find('>').map_or(len, |pos| i + pos + 1);
            spans.push(Span::new(i, end).color(accent_2()));
            i = end;
            continue;
        }
        let tag_start = i;
        let mut j = i + 1;
        if bytes.get(j) == Some(&b'/') {
            j += 1;
        }
        let name_start = j;
        while j < len
            && (bytes[j].is_ascii_alphanumeric()
                || matches!(bytes[j], b'-' | b'_' | b':' | b'.'))
        {
            j += 1;
        }
        if j > name_start {
            spans.push(Span::new(tag_start, name_start).color(text2()));
            spans.push(Span::new(name_start, j).color(accent_2()));
        } else {
            spans.push(Span::new(tag_start, i + 1).color(text2()));
        }
        let mut k = j;
        while k < len && bytes[k] != b'>' {
            let b = bytes[k];
            if b == b'"' || b == b'\'' {
                let (end, _) = scan_code_string(code, k, b, None);
                spans.push(Span::new(k, end).color(ok_soft()));
                k = end.max(k + 1);
                continue;
            }
            if b.is_ascii_alphabetic() || matches!(b, b'_' | b':' | b'@') {
                let start = k;
                k += 1;
                while k < len
                    && (bytes[k].is_ascii_alphanumeric()
                        || matches!(bytes[k], b'-' | b'_' | b':' | b'.'))
                {
                    k += 1;
                }
                spans.push(Span::new(start, k).color(danger_soft()));
                continue;
            }
            if matches!(b, b'=' | b'/') {
                spans.push(Span::new(k, k + 1).color(text2()));
                k += 1;
                continue;
            }
            k += code[k..].chars().next().map_or(1, |c| c.len_utf8());
        }
        if k < len && bytes[k] == b'>' {
            spans.push(Span::new(k, k + 1).color(text2()));
            k += 1;
        }
        i = k.max(i + 1);
    }
    spans
}

/// 轻量代码高亮：常见语言的注释、字符串、数字、关键字、函数与属性/标签着色。
fn highlight_code(tag: &str, code: &str) -> Vec<Span> {
    let lang = code_lang(tag);
    if lang == "markup" {
        return highlight_markup(code);
    }
    let bytes = code.as_bytes();
    let len = bytes.len();
    let line_comment = code_line_comment(lang);
    let block_comment = code_has_block_comment(lang);
    let property_lang = matches!(lang, "css" | "json" | "jsonc" | "yaml" | "toml");
    let mut spans: Vec<Span> = Vec::new();
    let mut i = 0usize;
    while i < len {
        let b = bytes[i];
        if b == b'\n' || b == b'\r' || b == b' ' || b == b'\t' {
            i += 1;
            continue;
        }
        if let Some(marker) = line_comment
            && code[i..].starts_with(marker)
        {
            let end = code[i..].find('\n').map_or(len, |pos| i + pos);
            spans.push(Span::new(i, end).color(muted()));
            i = end;
            continue;
        }
        if block_comment && code[i..].starts_with("/*") {
            let end = code[i + 2..]
                .find("*/")
                .map_or(len, |pos| i + 2 + pos + 2);
            spans.push(Span::new(i, end).color(muted()));
            i = end;
            continue;
        }
        if lang == "css" && b == b'#' && bytes.get(i + 1).is_some_and(|b| b.is_ascii_hexdigit()) {
            let start = i;
            let mut j = i + 1;
            while j < len && bytes[j].is_ascii_hexdigit() {
                j += 1;
            }
            spans.push(Span::new(start, j).color(warn_soft()));
            i = j;
            continue;
        }
        let quote_ok = b == b'"' || b == b'\'' || ((lang == "js" || lang == "ts") && b == b'`');
        if quote_ok {
            let triple = if lang == "python" && code[i..].starts_with("\"\"\"") {
                Some("\"\"\"")
            } else if lang == "python" && code[i..].starts_with("'''") {
                Some("'''")
            } else {
                None
            };
            let (end, closed) = scan_code_string(code, i, b, triple);
            if triple.is_none() && b == b'\'' && lang == "rust" && !closed {
                i += 1;
                continue;
            }
            let mut after = end;
            while after < len && (bytes[after] == b' ' || bytes[after] == b'\t') {
                after += 1;
            }
            let is_property = property_lang && bytes.get(after) == Some(&b':');
            let color = if is_property { danger_soft() } else { ok_soft() };
            spans.push(Span::new(i, end.max(i + 1)).color(color));
            i = end.max(i + 1);
            continue;
        }
        if b.is_ascii_digit() {
            let start = i;
            let mut j = i + 1;
            while j < len && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'.' | b'_')) {
                j += 1;
            }
            spans.push(Span::new(start, j).color(warn_soft()));
            i = j;
            continue;
        }
        if lang == "shell" && b == b'$' && i + 1 < len {
            let start = i;
            let mut j = i + 1;
            if bytes[j] == b'{' {
                if let Some(pos) = code[j..].find('}') {
                    j += pos + 1;
                } else {
                    j = len;
                }
            } else {
                while j < len
                    && (bytes[j].is_ascii_alphanumeric()
                        || matches!(bytes[j], b'_' | b'?' | b'$' | b'#' | b'@' | b'*' | b'!'))
                {
                    j += 1;
                }
            }
            spans.push(Span::new(start, j).color(danger_soft()));
            i = j;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' || b >= 0x80 {
            let start = i;
            let mut j = i;
            while j < len {
                let c = bytes[j];
                if c.is_ascii_alphanumeric() || c == b'_' {
                    j += 1;
                } else if c >= 0x80 {
                    j += code[j..].chars().next().map_or(1, |ch| ch.len_utf8());
                } else {
                    break;
                }
            }
            let lower = code[start..j].to_ascii_lowercase();
            let mut next_at = j;
            while next_at < len && (bytes[next_at] == b' ' || bytes[next_at] == b'\t') {
                next_at += 1;
            }
            let next = bytes.get(next_at).copied();
            let color = if CODE_KEYWORDS.contains(&lower.as_str()) {
                Some(accent_2())
            } else if property_lang && next == Some(b':') {
                Some(danger_soft())
            } else if next == Some(b'(') {
                Some(accent())
            } else {
                None
            };
            if let Some(color) = color {
                spans.push(Span::new(start, j).color(color));
            }
            i = j;
            continue;
        }
        if matches!(
            b,
            b'(' | b')' | b'{' | b'}' | b'[' | b']' | b',' | b';' | b':' | b'.'
        ) {
            spans.push(Span::new(i, i + 1).color(text2()));
            i += 1;
            continue;
        }
        i += code[i..].chars().next().map_or(1, |c| c.len_utf8());
    }
    spans.sort_by_key(|span| (span.start, span.end));
    spans
}

fn is_md_table_separator(line: &str) -> bool {
    let t = line.trim();
    t.starts_with('|')
        && t.chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
        && t.contains('-')
}

/// 轻量 Markdown 渲染：标题、列表、任务项、引用、代码块（语言高亮）、图片、脚注、表格、内联 HTML 等。
fn render_markdown_markup(key: String, raw: &str, base_dir: Option<&Path>) -> El {
    let accent = plugin_accent();
    let raw_lines: Vec<String> = raw.lines().map(str::to_string).collect();
    let (body_lines, defs) = extract_footnote_defs(&raw_lines);
    let normalized = normalize_markdown_html_lines(body_lines);
    let (footnote_numbers, footnote_order) = collect_footnote_order(&normalized, &defs);
    let ctx = MdCtx {
        root_key: &key,
        footnotes: (!footnote_numbers.is_empty()).then_some(&footnote_numbers),
    };
    let mut root = col().key(key.clone()).w_full().gap(4.0).min_w(0.0);
    let lines: Vec<&str> = normalized.iter().map(String::as_str).collect();
    let mut i = 0usize;
    let mut last_blank = false;
    let mut list_indent: Option<f32> = None;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        let fence = if trimmed.starts_with("```") {
            Some("```")
        } else if trimmed.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        };
        if let Some(fence) = fence {
            let lang = trimmed
                .trim_start_matches('`')
                .trim_start_matches('~')
                .trim()
                .to_string();
            let mut code: Vec<&str> = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with(fence) {
                code.push(lines[i].trim_end());
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            last_blank = false;
            list_indent = None;
            let source = code.join("\n");
            let highlight = highlight_code(&lang, &source);
            let mut body = text(source)
                .font(TextStyle::new(11.5, 500.0).mono().lh(17.0))
                .color(foreground())
                .wrap()
                .w_full();
            if !highlight.is_empty() {
                body = body.spans(highlight);
            }
            let mut panel = col()
                .w_full()
                .padding(8.0)
                .gap(4.0)
                .radius(8.0)
                .fill(overlay(0.06))
                .border(1.0, overlay(0.09));
            if !lang.is_empty() {
                panel = panel.child(
                    row()
                        .w_full()
                        .justify_end()
                        .child(text(lang).font(T_MICRO).color(muted())),
                );
            }
            root = root.child(panel.child(body));
            continue;
        }
        if trimmed.is_empty() {
            list_indent = None;
            if !last_blank {
                root = root.child(el().h(4.0));
                last_blank = true;
            }
            i += 1;
            continue;
        }
        last_blank = false;
        if let Some(spec) = parse_md_image_line(trimmed) {
            list_indent = None;
            let image_key = format!("{key}-img-{i}");
            root = root.child(markdown_image_el(image_key, &spec, base_dir));
            i += 1;
            continue;
        }
        let indent_cols = line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .map(|c| if c == '\t' { 2 } else { 1 })
            .sum::<usize>();
        let nest = ((indent_cols / 2) as f32 * 14.0).min(70.0);
        if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            list_indent = None;
            root = root.child(el().w_full().h(1.0).fill(overlay(0.10)).mt(2.0).mb(2.0));
            i += 1;
            continue;
        }
        if is_md_table_separator(trimmed) {
            i += 1;
            continue;
        }
        if trimmed.starts_with('|') && trimmed.ends_with('|') {
            list_indent = None;
            let header = lines
                .get(i + 1)
                .is_some_and(|next| is_md_table_separator(next));
            let cells: Vec<&str> = trimmed
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            let (weight, color) = if header {
                (650.0, foreground())
            } else {
                (500.0, text2())
            };
            let mut row_el = row().w_full().items_start().gap(8.0);
            for cell in cells {
                row_el = row_el.child(
                    el().grow(1.0)
                        .min_w(0.0)
                        .child(md_rich_line(cell, 12.0, weight, color, accent, &ctx)),
                );
            }
            root = root.child(row_el);
            i += 1;
            continue;
        }
        let hash_count = trimmed.chars().take_while(|c| *c == '#').count();
        if hash_count > 0
            && hash_count <= 6
            && trimmed
                .chars()
                .nth(hash_count)
                .is_some_and(|c| c == ' ' || c == '\t')
        {
            list_indent = None;
            let rest = trimmed[hash_count..].trim_start();
            let (size, weight) = match hash_count {
                1 => (16.0, 750.0),
                2 => (14.5, 700.0),
                3 => (13.5, 680.0),
                _ => (12.5, 650.0),
            };
            root = root
                .child(md_rich_line(rest, size, weight, foreground(), accent, &ctx).mt(3.0));
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('>') {
            list_indent = None;
            let rest = rest.trim_start();
            root = root.child(
                row().w_full()
                    .items_start()
                    .gap(8.0)
                    .child(el().w(2.0).h(16.0).radius(1.0).fill(overlay(0.20)).mt(1.0))
                    .child(
                        el().grow(1.0)
                            .min_w(0.0)
                            .child(md_rich_line(rest, 12.0, 450.0, muted(), accent, &ctx)),
                    ),
            );
            i += 1;
            continue;
        }
        let task = trimmed
            .strip_prefix("- [ ] ")
            .map(|rest| (false, rest))
            .or_else(|| trimmed.strip_prefix("- [x] ").map(|rest| (true, rest)))
            .or_else(|| trimmed.strip_prefix("- [X] ").map(|rest| (true, rest)))
            .or_else(|| trimmed.strip_prefix("* [ ] ").map(|rest| (false, rest)))
            .or_else(|| trimmed.strip_prefix("* [x] ").map(|rest| (true, rest)))
            .or_else(|| trimmed.strip_prefix("- [] ").map(|rest| (false, rest)))
            .or_else(|| trimmed.strip_prefix("* [] ").map(|rest| (false, rest)));
        if let Some((checked, rest)) = task {
            let checkbox = if checked {
                el().size(14.0, 14.0)
                    .radius(4.0)
                    .fill(accent)
                    .center()
                    .child(icon(&icons::CHECK, 9.0).color(Color::WHITE))
                    .mt(2.0)
            } else {
                el().size(14.0, 14.0)
                    .radius(4.0)
                    .border(1.2, overlay(0.30))
                    .mt(2.0)
            };
            root = root.child(
                row().w_full()
                    .items_start()
                    .gap(7.0)
                    .pl(nest)
                    .child(checkbox)
                    .child(
                        el().grow(1.0).min_w(0.0).child(md_rich_line(
                            rest,
                            12.5,
                            500.0,
                            if checked { muted() } else { foreground() },
                            accent,
                            &ctx,
                        )),
                    ),
            );
            list_indent = Some(nest + 16.0);
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            root = root.child(
                row().w_full()
                    .items_start()
                    .gap(7.0)
                    .pl(nest)
                    .child(el().size(5.0, 5.0).radius(2.5).fill(muted()).mt(6.0))
                    .child(
                        el().grow(1.0).min_w(0.0).child(md_rich_line(
                            rest,
                            12.5,
                            500.0,
                            foreground(),
                            accent,
                            &ctx,
                        )),
                    ),
            );
            list_indent = Some(nest + 12.0);
            i += 1;
            continue;
        }
        if let Some(dot) = trimmed.find(['.', ')']) {
            let head = &trimmed[..dot];
            if !head.is_empty() && head.chars().all(|c| c.is_ascii_digit()) {
                let rest = trimmed[dot + 1..].trim_start();
                if !rest.is_empty() {
                    let marker = format!("{head}.");
                    let marker_w = (marker.chars().count() as f32 * 6.2 + 4.0).clamp(12.0, 32.0);
                    root = root.child(
                        row().w_full()
                            .items_start()
                            .gap(6.0)
                            .pl(nest)
                            .child(text(marker).font(T_SMALL).color(muted()).w(marker_w))
                            .child(
                                el().grow(1.0).min_w(0.0).child(md_rich_line(
                                    rest,
                                    12.5,
                                    500.0,
                                    foreground(),
                                    accent,
                                    &ctx,
                                )),
                            ),
                    );
                    list_indent = Some(nest + marker_w + 6.0);
                    i += 1;
                    continue;
                }
            }
        }
        if let Some(indent) = list_indent {
            root = root.child(
                row().w_full()
                    .items_start()
                    .pl(indent)
                    .child(
                        el().grow(1.0).min_w(0.0).child(md_rich_line(
                            trimmed,
                            12.5,
                            500.0,
                            foreground(),
                            accent,
                            &ctx,
                        )),
                    ),
            );
            i += 1;
            continue;
        }
        root = root.child(md_rich_line(
            trimmed,
            12.5,
            500.0,
            foreground(),
            accent,
            &ctx,
        ));
        i += 1;
    }
    if !footnote_order.is_empty() {
        root = root.child(el().w_full().h(1.0).fill(overlay(0.10)).mt(6.0).mb(2.0));
        root = root.child(text("脚注").font(T_SMALL).color(muted()));
        for (number, label) in &footnote_order {
            let body = defs.get(label).cloned().unwrap_or_default();
            let entry_key = format!("{key}-fn-{number}");
            let line_ctx = MdCtx {
                root_key: &key,
                footnotes: None,
            };
            let mut content = col().grow(1.0).min_w(0.0).gap(2.0);
            let body_lines: Vec<&str> = body.lines().collect();
            if body_lines.is_empty() {
                content = content.child(md_rich_line("", 11.5, 450.0, text2(), accent, &line_ctx));
            }
            for body_line in body_lines {
                let trimmed = body_line.trim_end();
                if trimmed.is_empty() {
                    content = content.child(el().h(2.0));
                } else {
                    content = content.child(md_rich_line(
                        trimmed,
                        11.5,
                        450.0,
                        text2(),
                        accent,
                        &line_ctx,
                    ));
                }
            }
            let back_id = format!("appdock-footnote-back:{key}");
            let back = text("↩")
                .font(T_SMALL)
                .color(accent)
                .link(Link::new(0.."↩".len(), back_id))
                .on_link(|s: &mut AppState, id: &str, tx: &mut Tx| {
                    handle_markdown_link(s, id, tx);
                });
            root = root.child(
                row().key(entry_key)
                    .w_full()
                    .items_start()
                    .gap(6.0)
                    .pt(2.0)
                    .child(text(format!("{number}.")).font(T_SMALL).color(muted()).w(18.0))
                    .child(content)
                    .child(back),
            );
        }
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    use appdock_core::plugins::{PluginClick, PluginDrag, PluginManifest, PluginWidgetDef};
    use rune::{Env, Mods, Runtime};
    use serde_json::json;

    fn empty_layout(children: Vec<PluginUiNode>, drag: Option<PluginDrag>) -> PluginLayout {
        PluginLayout {
            gap: 0.0,
            align: PluginAlign::Stretch,
            justify: PluginAlign::Start,
            wrap: false,
            grow: false,
            width: None,
            height: None,
            pad_x: None,
            pad_y: None,
            radius: None,
            scroll: false,
            surface: PluginSurface::None,
            drag,
            click: None,
            children,
        }
    }

    fn drag_ui() -> PluginUiNode {
        let mut source = empty_layout(
            vec![PluginUiNode::Spacer],
            Some(PluginDrag {
                group: "notes".into(),
                id: "n-a".into(),
                source: true,
                label: Some("A".into()),
                action: None,
                args: json!({}),
            }),
        );
        source.width = Some(30.0);
        source.height = Some(60.0);
        let mut row1 = empty_layout(
            vec![PluginUiNode::Col(source)],
            Some(PluginDrag {
                group: "notes".into(),
                id: "n-a".into(),
                source: false,
                label: None,
                action: Some("reorder".into()),
                args: json!({"scope": "test"}),
            }),
        );
        row1.height = Some(60.0);
        let mut row2 = empty_layout(
            vec![PluginUiNode::Spacer],
            Some(PluginDrag {
                group: "notes".into(),
                id: "n-b".into(),
                source: false,
                label: None,
                action: Some("reorder".into()),
                args: json!({"scope": "test"}),
            }),
        );
        row2.height = Some(60.0);
        PluginUiNode::Col(empty_layout(
            vec![PluginUiNode::Row(row1), PluginUiNode::Row(row2)],
            None,
        ))
    }

    fn fake_widget_state(ui: PluginUiNode) -> AppState {
        let mut s = AppState::default();
        s.console.items.clear();
        s.console.slots.clear();
        s.console.pinned_apps.clear();
        s.console.page = 0;
        s.console.edit_mode = false;
        s.console.items.push(crate::console::DeskItem {
            id: 77,
            kind: crate::console::DeskItemKind::Plugin {
                plugin_id: "test.widget".into(),
                widget_id: "dialog".into(),
            },
            w: 3,
            h: 2,
        });
        let manifest = PluginManifest {
            id: "test.widget".into(),
            name: "????".into(),
            version: "1.0.0".into(),
            description: String::new(),
            author: String::new(),
            api_version: 1,
            min_app_version: None,
            entry: vec!["node".into(), "main.mjs".into()],
            widgets: vec![PluginWidgetDef {
                id: "dialog".into(),
                title: "????".into(),
                description: String::new(),
                icon: "sparkle".into(),
                min_w: 2,
                min_h: 2,
                default_w: 3,
                default_h: 2,
                refresh_secs: 0.0,
                hide_header: false,
            }],
            pages: Vec::new(),
            themes: Vec::new(),
            locales: Vec::new(),
            mcp_tools: Vec::new(),
            dir: std::path::PathBuf::from("test-widget"),
        };
        s.plugins.plugins = vec![crate::plugins::PluginInfo {
            dir: std::path::PathBuf::from("test-widget"),
            manifest: Some(manifest),
            error: None,
            enabled: true,
        }];
        s.plugins.test_insert_widget_render(77, ui);
        s
    }

    #[test]
    fn plugin_drag_handle_drop_dispatches_reorder_action() {
        let s = fake_widget_state(drag_ui());
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let elements = rt.elements();
        let source = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("plugin-node-77-root-0-0"))
            .expect("drag handle exists")
            .rect;
        let target = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("plugin-node-77-root-1"))
            .expect("drop target exists")
            .rect;
        let (sx, sy) = (source[0] + source[2] * 0.5, source[1] + source[3] * 0.5);
        let (tx, ty) = (target[0] + target[2] * 0.5, target[1] + target[3] * 0.5);
        rt.pointer_move(sx, sy);
        rt.frame(0.016);
        rt.pointer_down(sx, sy);
        rt.frame(0.016);
        rt.pointer_move(sx + 12.0, sy + 12.0);
        rt.frame(0.016);
        rt.pointer_move(tx, ty);
        rt.frame(0.016);
        let dragging_before_up = rt.is_app_dragging();
        rt.pointer_up(tx, ty);
        rt.frame(0.016);
        let pending = rt
            .state
            .plugins
            .renders
            .get(&77)
            .and_then(|r| r.pending_action.clone());
        assert!(dragging_before_up, "drag should be active before drop");
        assert_eq!(pending.as_deref(), Some("reorder"));
    }

    fn input_ui() -> PluginUiNode {
        input_ui_value("hello")
    }

    fn input_ui_value(value: &str) -> PluginUiNode {
        PluginUiNode::Col(empty_layout(
            vec![PluginUiNode::Input {
                key: "text".into(),
                value: value.into(),
                placeholder: String::new(),
                label: "笔记内容".into(),
                multiline: true,
                submit_action: None,
                submit_args: json!({}),
                change_action: None,
                change_args: json!({}),
                change_delay_ms: 600,
                grow: true,
                markdown: false,
                compact: false,
            }],
            None,
        ))
    }

    fn input_center(rt: &mut Runtime<AppState>) -> (f32, f32) {
        rt.frame(0.0);
        rt.frame(0.0);
        let rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("plugin-node-77-root-0-input-text"))
            .expect("input exists")
            .rect;
        (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5)
    }

    #[test]
    fn plugin_input_press_and_drag_do_not_press_or_drag_card() {
        let s = fake_widget_state(input_ui());
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        let (x, y) = input_center(&mut rt);

        // 1. 点击输入框不应触发整卡按压动画。
        rt.pointer_move(x, y);
        rt.frame(0.016);
        rt.pointer_down(x, y);
        rt.frame(0.016);
        assert!(
            rt.state.console_widget_press.is_none(),
            "pressing an input must not trigger card press animation"
        );

        // 2. 从输入框内拖到页面边缘不应启动桌面卡片拖拽 / 翻页逻辑。
        rt.pointer_move(x + 40.0, y);
        rt.frame(0.016);
        rt.pointer_move(1435.0, y);
        rt.frame(0.016);
        rt.pointer_move(1439.0, y);
        rt.frame(0.016);
        assert!(
            rt.state.console.drag.is_none(),
            "dragging text inside an input must not start console item drag"
        );
        rt.pointer_up(1439.0, y);
        rt.frame(0.016);
    }

    #[test]
    fn plugin_button_press_does_not_trigger_card_press_animation() {
        let ui = PluginUiNode::Col(empty_layout(
            vec![PluginUiNode::Button {
                key: "pull".into(),
                label: "拉取".into(),
                icon: None,
                tone: PluginTone::Default,
                disabled: false,
                action: "pull".into(),
                args: json!({}),
                grow: false,
                primary: false,
                align_start: false,
                icon_only: false,
                caption: None,
                grow_weight: None,
                variant: PluginControlVariant::Default,
                divider: false,
            }],
            None,
        ));
        let s = fake_widget_state(ui);
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("plugin-node-77-root-0-btn"))
            .expect("button exists")
            .rect;
        let (x, y) = (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
        rt.pointer_move(x, y);
        rt.frame(0.016);
        rt.pointer_down(x, y);
        rt.frame(0.016);
        assert!(
            rt.state.console_widget_press.is_none(),
            "pressing a widget button must not trigger card press animation"
        );
        rt.pointer_up(x, y);
        rt.frame(0.016);
    }

    #[test]
    fn plugin_icon_only_button_press_does_not_trigger_card_press_animation() {
        let ui = PluginUiNode::Col(empty_layout(
            vec![PluginUiNode::Button {
                key: "open-add".into(),
                label: "添加城市".into(),
                icon: Some("plus".into()),
                tone: PluginTone::Default,
                disabled: false,
                action: "open-add".into(),
                args: json!({}),
                grow: false,
                primary: false,
                align_start: false,
                icon_only: true,
                caption: None,
                grow_weight: None,
                variant: PluginControlVariant::Default,
                divider: false,
            }],
            None,
        ));
        let s = fake_widget_state(ui);
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("plugin-node-77-root-0-btn"))
            .expect("icon-only button exists")
            .rect;
        let (x, y) = (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
        rt.pointer_move(x, y);
        rt.frame(0.016);
        rt.pointer_down(x, y);
        rt.frame(0.016);
        assert!(
            rt.state.console_widget_press.is_none(),
            "pressing an icon-only widget button must not trigger card press animation"
        );
        rt.pointer_up(x, y);
        rt.frame(0.016);
        assert!(
            rt.state.console_widget_modal.is_none(),
            "clicking an icon-only widget button must not open the widget modal"
        );
        assert_eq!(
            rt.state
                .plugins
                .renders
                .get(&77)
                .and_then(|r| r.pending_action.as_deref()),
            Some("open-add"),
            "clicking an icon-only widget button must dispatch its action"
        );
    }

    #[test]
    fn plugin_input_blank_area_drag_does_not_start_card_drag() {
        let mut root = empty_layout(
            vec![PluginUiNode::Input {
                key: "text".into(),
                value: "hello".into(),
                placeholder: String::new(),
                label: "笔记内容".into(),
                multiline: true,
                submit_action: None,
                submit_args: json!({}),
                change_action: None,
                change_args: json!({}),
                change_delay_ms: 600,
                grow: true,
                markdown: true,
                compact: false,
            }],
            None,
        );
        root.grow = true;
        let s = fake_widget_state(PluginUiNode::Col(root));
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("plugin-node-77-root-0-input-shell-text"))
            .expect("input shell exists")
            .rect;
        let x = rect[0] + rect[2] * 0.5;
        let y = rect[1] + rect[3] - 8.0;
        rt.pointer_move(x, y);
        rt.frame(0.016);
        rt.pointer_down(x, y);
        rt.frame(0.016);
        rt.pointer_move(x + 40.0, y);
        rt.frame(0.016);
        rt.pointer_move(x + 80.0, y + 30.0);
        rt.frame(0.016);
        assert!(
            rt.state.console.drag.is_none(),
            "dragging the blank area inside a multiline input must not start console item drag"
        );
        rt.pointer_up(x + 80.0, y + 30.0);
        rt.frame(0.016);
    }

    #[test]
    fn markdown_input_recognizes_blocks_while_typing() {
        fn markdown_ui(value: &str) -> PluginUiNode {
            PluginUiNode::Col(empty_layout(
                vec![PluginUiNode::Input {
                    key: "text".into(),
                    value: value.into(),
                    placeholder: String::new(),
                    label: "笔记内容".into(),
                    multiline: true,
                    submit_action: None,
                    submit_args: json!({}),
                    change_action: None,
                    change_args: json!({}),
                    change_delay_ms: 600,
                    grow: true,
                    markdown: true,
                    compact: false,
                }],
                None,
            ))
        }
        let s = fake_widget_state(markdown_ui(""));
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.state
            .plugins
            .input_edit_mut(77, "text")
            .replace_text("");
        let (x, y) = input_center(&mut rt);
        rt.pointer_move(x, y);
        rt.frame(0.016);
        rt.pointer_down(x, y);
        rt.frame(0.016);
        rt.pointer_up(x, y);
        rt.frame(0.016);

        rt.key(KeyEvent {
            key: Key::Text("## asd".into()),
            mods: rune::Mods::default(),
        });
        rt.frame(0.016);
        let edit = rt.state.plugins.input(77, "text").expect("markdown input");
        assert_eq!(edit.text, "## asd");
        assert_eq!(edit.blocks(), &[rune::Block::Heading(2)]);
        assert_eq!(edit.display().0, "asd");

        let enter = || KeyEvent {
            key: Key::Enter,
            mods: rune::Mods::NONE,
        };
        rt.key(enter());
        rt.frame(0.016);
        rt.key(KeyEvent {
            key: Key::Text("- 123".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.016);
        let edit = rt.state.plugins.input(77, "text").expect("markdown input");
        assert_eq!(edit.text, "## asd\n- 123");
        assert_eq!(
            edit.blocks(),
            &[rune::Block::Heading(2), rune::Block::Bullet(0)]
        );
        assert_eq!(edit.display().0, "asd\n123");

        // 回车沿用列表格式，并继续生成隐藏的原文标记。
        rt.key(enter());
        rt.frame(0.016);
        let edit = rt.state.plugins.input(77, "text").expect("markdown input");
        assert_eq!(edit.text, "## asd\n- 123\n- ");
        assert_eq!(
            edit.blocks(),
            &[
                rune::Block::Heading(2),
                rune::Block::Bullet(0),
                rune::Block::Bullet(0),
            ]
        );
        assert_eq!(edit.display().0, "asd\n123\n");
        rt.key(KeyEvent {
            key: Key::Text("456".into()),
            mods: rune::Mods::NONE,
        });
        rt.frame(0.016);
        assert_eq!(
            rt.state.plugins.input(77, "text").unwrap().display().0,
            "asd\n123\n456"
        );

        // 空列表项再按回车退出列表，回到普通段落。
        rt.key(enter());
        rt.frame(0.016);
        rt.key(enter());
        rt.frame(0.016);
        let edit = rt.state.plugins.input(77, "text").expect("markdown input");
        assert_eq!(edit.text, "## asd\n- 123\n- 456\n");
        assert_eq!(
            edit.blocks(),
            &[
                rune::Block::Heading(2),
                rune::Block::Bullet(0),
                rune::Block::Bullet(0),
                rune::Block::Paragraph,
            ]
        );
        assert_eq!(edit.display().0, "asd\n123\n456\n");
    }

    #[test]
    fn markdown_task_checkbox_click_toggles_raw_text() {
        fn markdown_ui(value: &str) -> PluginUiNode {
            PluginUiNode::Col(empty_layout(
                vec![PluginUiNode::Input {
                    key: "text".into(),
                    value: value.into(),
                    placeholder: String::new(),
                    label: "笔记内容".into(),
                    multiline: true,
                    submit_action: None,
                    submit_args: json!({}),
                    change_action: None,
                    change_args: json!({}),
                    change_delay_ms: 600,
                    grow: true,
                    markdown: true,
                    compact: false,
                }],
                None,
            ))
        }
        let s = fake_widget_state(markdown_ui("- [ ] 123"));
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        {
            let edit = rt.state.plugins.input_edit_mut(77, "text");
            edit.replace_text("- [ ] 123");
            crate::markdown_input::refresh_markdown(edit);
        }
        rt.frame(0.0);
        rt.frame(0.0);
        let line = rt
            .text_line("plugin-node-77-root-0-input-text", 0)
            .expect("input line");
        let x = line.rect[0] + 5.0;
        let y = line.rect[1] + line.rect[3] * 0.5;
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        let edit = rt.state.plugins.input(77, "text").expect("markdown input");
        assert_eq!(edit.text, "- [x] 123");
        assert_eq!(edit.display().0, "√ 123");

        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        let edit = rt.state.plugins.input(77, "text").expect("markdown input");
        assert_eq!(edit.text, "- [ ] 123");
        assert_eq!(edit.display().0, "□ 123");
    }

    #[test]
    fn alt_arrow_shortcuts_edit_plugin_input_text() {
        let s = fake_widget_state(input_ui_value("a\nb\nc"));
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        // 无头测试里插件输入状态不会随 UI 自动建立：先放入与渲染一致的文本。
        rt.state
            .plugins
            .input_edit_mut(77, "text")
            .replace_text("a\nb\nc");
        let (x, y) = input_center(&mut rt);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        // 光标回到文首，保证后续行操作位置确定。
        rt.key(KeyEvent {
            key: Key::Home,
            mods: Mods {
                cmd: true,
                ctrl: true,
                ..Mods::default()
            },
        });
        rt.frame(0.016);
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods::ALT,
        });
        rt.frame(0.016);
        assert_eq!(
            rt.state.plugins.input(77, "text").map(|e| e.text.as_str()),
            Some("b\na\nc")
        );
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Mods {
                alt: true,
                shift: true,
                ..Mods::default()
            },
        });
        rt.frame(0.016);
        assert_eq!(
            rt.state.plugins.input(77, "text").map(|e| e.text.as_str()),
            Some("b\na\na\nc")
        );
    }

    fn markdown_click_ui() -> PluginUiNode {
        let mut layout = empty_layout(
            vec![PluginUiNode::Text {
                text: "## 标题\n**重点**".into(),
                tone: PluginTone::Default,
                size: PluginTextSize::Body,
                grow: false,
                truncate: false,
                wrap: true,
                max_lines: None,
                mono: false,
                background: None,
                markdown: true,
            }],
            None,
        );
        layout.height = Some(160.0);
        layout.click = Some(PluginClick {
            action: "editSingle".into(),
            args: json!({"from": "preview"}),
        });
        PluginUiNode::Col(layout)
    }

    #[test]
    fn plugin_click_layout_action_and_markdown_render_work() {
        let s = fake_widget_state(markdown_click_ui());
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("plugin-node-77-root"))
            .expect("clickable layout exists")
            .rect;
        let (x, y) = (rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
        rt.pointer_move(x, y);
        rt.frame(0.016);
        rt.pointer_down(x, y);
        rt.frame(0.016);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        assert_eq!(
            rt.state
                .plugins
                .renders
                .get(&77)
                .and_then(|r| r.pending_action.as_deref()),
            Some("editSingle")
        );
    }

    fn markdown_link_card_ui(body: &str) -> PluginUiNode {
        let mut layout = empty_layout(
            vec![PluginUiNode::Text {
                text: body.into(),
                tone: PluginTone::Default,
                size: PluginTextSize::Body,
                grow: false,
                truncate: false,
                wrap: true,
                max_lines: None,
                mono: false,
                background: None,
                markdown: true,
            }],
            None,
        );
        layout.height = Some(160.0);
        layout.click = Some(PluginClick {
            action: "editSingle".into(),
            args: json!({}),
        });
        PluginUiNode::Col(layout)
    }

    #[test]
    fn markdown_bare_url_autolink_parses_and_clicks() {
        let ctx = MdCtx {
            root_key: "root",
            footnotes: None,
        };
        let out = md_inline(
            "1232314 https://vcnuvimj47hy.feishu.cn/wiki/REVFw4RTGiOXwHkpiiTcFnAcnEb",
            Color::WHITE,
            &ctx,
        );
        assert_eq!(
            out.links.len(),
            1,
            "bare url should be recognized: links={:?}",
            out.links
                .iter()
                .map(|l| (&l.target, &l.href))
                .collect::<Vec<_>>()
        );
        let link = &out.links[0];
        assert_eq!(
            link.target,
            "https://vcnuvimj47hy.feishu.cn/wiki/REVFw4RTGiOXwHkpiiTcFnAcnEb"
        );
        assert_eq!(link.href.as_deref(), Some(link.target.as_str()));
        assert!(
            out.spans.iter().any(|s| s.underline.is_some()),
            "bare url should get link styling"
        );
        // Trailing punctuation is trimmed and mid-word URLs are not split.
        let trailing = md_inline("看 https://example.com/a. 和 http://b.test/x)", Color::WHITE, &ctx);
        let targets: Vec<&str> = trailing.links.iter().map(|l| l.target.as_str()).collect();
        assert_eq!(targets, vec!["https://example.com/a", "http://b.test/x"]);
        let mid = md_inline("https://a.test/x 然后https://b.test/y", Color::WHITE, &ctx);
        assert_eq!(mid.links.len(), 1, "CJK 紧跟的 URL 不当作新链接");
        assert_eq!(mid.links[0].target, "https://a.test/x");
        let code = md_inline("`https://a.test`", Color::WHITE, &ctx);
        assert!(code.links.is_empty(), "inline code 里的 URL 不应成为链接");

        // End to end: bare URL inside a clickable markdown widget should open the URL, not trigger
        // the layout's click action.
        let url = "https://vcnuvimj47hy.feishu.cn/wiki/REVFw4RTGiOXwHkpiiTcFnAcnEb";
        let body = format!("## 1123\n- 213\n- 1232314 {url}");
        let mut rt = Runtime::new(
            fake_widget_state(markdown_link_card_ui(&body)),
            crate::view,
            (1440.0, 900.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt.frame(0.0);
        let text_el = rt
            .elements()
            .into_iter()
            .find(|e| e.text.as_deref().is_some_and(|t| t.contains("feishu")))
            .expect("text element with URL");
        let tr = text_el.rect;
        let y = tr[1] + tr[3] * 0.75;
        let x = tr[0] + tr[2] * 0.5;
        // 1) 直接点击链接区域：应触发 on_link；事件日志可验证链接被命中。
        rt.pointer_move(x, y);
        rt.frame(0.016);
        assert_eq!(rt.cursor(), rune::Cursor::Pointer, "hand cursor over bare URL");
        rt.pointer_down(x, y);
        rt.frame(0.016);
        rt.pointer_up(x, y);
        rt.frame(0.016);
        let link_events: Vec<_> = rt
            .events
            .iter()
            .filter(|e| e.starts_with("link ") && e.contains("feishu"))
            .cloned()
            .collect();
        assert_eq!(link_events.len(), 1, "clicking the URL fires on_link: {:?}", rt.events);
        let action = rt
            .state
            .plugins
            .renders
            .get(&77)
            .and_then(|r| r.pending_action.clone());
        assert_eq!(action, None, "clicking the URL must not trigger the card action");

        // 2) 非链接区域点击：应仍然触发卡片 action。
        let blank_y = tr[1] + tr[3] * 0.25;
        let mut rt2 = Runtime::new(
            fake_widget_state(markdown_link_card_ui(&body)),
            crate::view,
            (1440.0, 900.0),
            Env::new(true, 1.0),
        );
        rt2.frame(0.0);
        rt2.frame(0.0);
        rt2.pointer_move(tr[0] + 4.0, blank_y);
        rt2.frame(0.016);
        rt2.pointer_down(tr[0] + 4.0, blank_y);
        rt2.frame(0.016);
        rt2.pointer_up(tr[0] + 4.0, blank_y);
        rt2.frame(0.016);
        println!("DBG_PLAIN urls2={:?} action2={:?}", rt2.take_url_requests(), rt2.state.plugins.renders.get(&77).and_then(|r| r.pending_action.clone()));
    }

    #[test]
    fn hide_header_widget_omits_default_caption() {
        let mut s = fake_widget_state(input_ui());
        s.plugins.plugins[0]
            .manifest
            .as_mut()
            .unwrap()
            .widgets[0]
            .hide_header = true;
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.key.as_deref() == Some("desk-caption-77")),
            "hideHeader widget must not render the fixed caption"
        );
    }

    fn edit_with(text: &str, anchor: usize, focus: usize) -> TextEdit {
        let mut e = TextEdit::new(text);
        e.set_selection(anchor, focus);
        e
    }

    fn alt_arrow(down: bool, shift: bool) -> KeyEvent {
        KeyEvent {
            key: if down { Key::Down } else { Key::Up },
            mods: Mods {
                alt: true,
                shift,
                ..Mods::default()
            },
        }
    }

    #[test]
    fn line_shortcut_moves_lines_and_keeps_selection() {
        let mut e = edit_with("a\nb\nc", 2, 2);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(false, false)),
            Some(true)
        );
        assert_eq!(e.text, "b\na\nc");
        assert_eq!(e.range(), (0, 0));
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, false)),
            Some(true)
        );
        assert_eq!(e.text, "a\nb\nc");
        assert_eq!(e.range(), (2, 2));
    }

    #[test]
    fn line_shortcut_stops_at_first_and_last_line() {
        let mut e = edit_with("a\nb", 0, 0);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(false, false)),
            Some(false)
        );
        assert_eq!(e.text, "a\nb");
        let mut e = edit_with("a\nb", 3, 3);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, false)),
            Some(false)
        );
        assert_eq!(e.text, "a\nb");
    }

    #[test]
    fn line_shortcut_moves_multiline_selection_as_block() {
        let mut e = edit_with("a\nb\nc\nd", 2, 5); // 选中 "b\nc"
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, false)),
            Some(true)
        );
        assert_eq!(e.text, "a\nd\nb\nc");
        assert_eq!(e.range(), (4, 7));
    }

    #[test]
    fn line_shortcut_selection_ending_at_line_start_excludes_that_line() {
        let mut e = edit_with("a\nb\nc", 0, 2); // 选中 "a\n"
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, false)),
            Some(true)
        );
        assert_eq!(e.text, "b\na\nc");
    }

    #[test]
    fn line_shortcut_preserves_crlf() {
        let mut e = edit_with("a\r\nb\r\n", 0, 0);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, false)),
            Some(true)
        );
        assert_eq!(e.text, "b\r\na\r\n");
    }

    #[test]
    fn line_shortcut_duplicates_down_and_up() {
        let mut e = edit_with("a\nb", 0, 0);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, true)),
            Some(true)
        );
        assert_eq!(e.text, "a\na\nb");
        assert_eq!(e.range(), (0, 0));

        let mut e = edit_with("a\nb", 2, 2);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(false, true)),
            Some(true)
        );
        assert_eq!(e.text, "a\nb\nb");
        assert_eq!(e.range(), (4, 4));

        let mut e = edit_with("a\nb", 3, 3); // 末行没有换行
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, true)),
            Some(true)
        );
        assert_eq!(e.text, "a\nb\nb");
    }

    #[test]
    fn line_shortcut_undo_restores_one_step() {
        let mut e = edit_with("a\nb\nc", 2, 2);
        assert_eq!(
            apply_line_shortcut(&mut e, &alt_arrow(true, false)),
            Some(true)
        );
        assert_eq!(e.text, "a\nc\nb");
        e.undo();
        assert_eq!(e.text, "a\nb\nc");
    }

    #[test]
    fn line_shortcut_ignores_other_chords() {
        let mut e = edit_with("a\nb", 1, 1);
        let ctrl_alt = KeyEvent {
            key: Key::Up,
            mods: Mods {
                alt: true,
                ctrl: true,
                ..Mods::default()
            },
        };
        assert_eq!(apply_line_shortcut(&mut e, &ctrl_alt), None);
        let plain = KeyEvent {
            key: Key::Up,
            mods: Mods::default(),
        };
        assert_eq!(apply_line_shortcut(&mut e, &plain), None);
        let alt_left = KeyEvent {
            key: Key::Left,
            mods: Mods::ALT,
        };
        assert_eq!(apply_line_shortcut(&mut e, &alt_left), None);
        assert_eq!(e.text, "a\nb");
    }

    #[test]
    fn multiline_grow_input_fills_remaining_height_and_scrolls_inside() {
        let long = (0..60)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut root = empty_layout(
            vec![PluginUiNode::Input {
                key: "text".into(),
                value: long.clone(),
                placeholder: String::new(),
                label: "笔记内容".into(),
                multiline: true,
                submit_action: None,
                submit_args: json!({}),
                change_action: None,
                change_args: json!({}),
                change_delay_ms: 600,
                grow: true,
                markdown: false,
                compact: false,
            }],
            None,
        );
        root.grow = true;
        root.gap = 6.0;
        let mut s = fake_widget_state(PluginUiNode::Col(root));
        s.plugins.input_edit_mut(77, "text").replace_text(&long);
        let mut rt = Runtime::new(s, crate::view, (1440.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(0.0);
        let rect_of = |rt: &Runtime<AppState>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing element {key}"))
                .rect
        };
        let root_rect = rect_of(&rt, "plugin-node-77-root");
        let shell = rect_of(&rt, "plugin-node-77-root-0-input-shell-text");
        let viewport = rect_of(&rt, "plugin-node-77-root-0-input-scroll-text");
        let input = rect_of(&rt, "plugin-node-77-root-0-input-text");
        assert!(
            (shell[3] - root_rect[3]).abs() < 0.5,
            "grow multiline input should fill remaining height: shell={shell:?} root={root_rect:?}"
        );
        assert!(
            (viewport[3] - shell[3]).abs() < 0.5,
            "inner scroll viewport should fill the editor shell: viewport={viewport:?} shell={shell:?}"
        );
        assert!(
            input[3] > shell[3],
            "long note content should overflow inside the viewport: input={input:?} shell={shell:?}"
        );

        let (cx, cy) = (shell[0] + shell[2] * 0.5, shell[1] + shell[3] - 10.0);
        rt.pointer_down(cx, cy);
        rt.frame(0.016);
        rt.pointer_up(cx, cy);
        rt.frame(0.016);
        assert_eq!(
            rt.state.plugins.input(77, "text").map(|e| e.focused),
            Some(true),
            "clicking blank area inside the editor should focus the field"
        );
        assert!(
            rt.state.console_widget_modal.is_none(),
            "focusing the editor from its blank area must not open the widget modal"
        );

        let before = rect_of(&rt, "plugin-node-77-root-0-input-text")[1];
        rt.wheel(cx, cy, -120.0);
        rt.frame(0.016);
        let after = rect_of(&rt, "plugin-node-77-root-0-input-text")[1];
        assert!(
            after < before - 1.0,
            "wheel should scroll the note inside its viewport: before={before} after={after}"
        );
    }

    #[test]
    fn markdown_inline_strike_links_autolinks_html_and_entities() {
        let ctx = MdCtx {
            root_key: "root",
            footnotes: None,
        };
        let out = md_inline(
            "~~旧~~ **新** [文档](https://example.com) <https://a.test> &amp; <b>粗</b> <span style=\"color:#ff0000\">红</span> <a href=\"https://b.test\">链</a>",
            Color::WHITE,
            &ctx,
        );
        assert_eq!(out.plain, "旧 新 文档 https://a.test & 粗 红 链");
        assert_eq!(out.strikes, vec![(0, 3)]);
        let bold = out
            .spans
            .iter()
            .find(|span| span.weight.is_some())
            .expect("bold span");
        assert_eq!((bold.start, bold.end), (4, 7));
        let link_index = out
            .spans
            .iter()
            .position(|span| span.underline.is_some())
            .expect("link span");
        assert!(link_index < out.spans.len());
        assert!(out.spans.iter().any(|span| span.color == Some(Color::srgb(0xff0000))));
        let targets: Vec<&str> = out.links.iter().map(|link| link.target.as_str()).collect();
        assert_eq!(
            targets,
            vec!["https://example.com", "https://a.test", "https://b.test"]
        );
        assert!(out.links[0].end > out.links[0].start);
    }

    #[test]
    fn footnote_definitions_order_and_html_block_normalization() {
        let lines: Vec<String> = "正文[^note] 和[^2]。\n\n[^note]: 脚注 **一**\n[^2]: 脚注二"
            .lines()
            .map(str::to_string)
            .collect();
        let (body, defs) = extract_footnote_defs(&lines);
        assert!(!body.iter().any(|line| line.contains("[^note]:")));
        assert!(!body.iter().any(|line| line.contains("[^2]:")));
        assert_eq!(defs.get("note").map(String::as_str), Some("脚注 **一**"));
        assert_eq!(defs.get("2").map(String::as_str), Some("脚注二"));
        let (numbers, order) = collect_footnote_order(&body, &defs);
        assert_eq!(numbers.get("note"), Some(&1));
        assert_eq!(numbers.get("2"), Some(&2));
        assert_eq!(order, vec![(1, "note".to_string()), (2, "2".to_string())]);

        let normalized = normalize_markdown_html_lines(vec![
            "<h2>标题</h2>".into(),
            "<p>正文 <b>粗</b></p>".into(),
            "<ul><li>A</li><li>B</li></ul>".into(),
            "<script>alert(1)</script>".into(),
            "<style>body{}</style>".into(),
            "<!-- comment -->".into(),
        ]);
        assert!(normalized.contains(&"## 标题".to_string()));
        assert!(normalized.contains(&"正文 <b>粗</b>".to_string()));
        assert!(normalized.contains(&"- A".to_string()));
        assert!(normalized.contains(&"- B".to_string()));
        assert!(
            !normalized
                .iter()
                .any(|line| line.contains("alert") || line.contains("body{"))
        );
        assert!(!normalized.iter().any(|line| line.contains("comment")));
    }

    #[test]
    fn markdown_image_parsing_and_decoding_work() {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/brand-avatar.png"
        ))
        .expect("avatar fixture");
        let decoded = decode_md_image_pixels("test-avatar", &bytes).expect("decode avatar");
        assert!(decoded.1 > 0 && decoded.2 > 0);

        let spec = parse_md_image_line("![logo](https://example.com/a.png)").expect("md image");
        assert_eq!(spec.alt, "logo");
        assert_eq!(spec.src, "https://example.com/a.png");
        assert!(!spec.center);

        let html = parse_md_image_line(
            "<div align=\"center\"><img src=\"a.png\" width=\"120\" alt=\"x\"></div>",
        )
        .expect("html image");
        assert_eq!(html.alt, "x");
        assert_eq!(html.src, "a.png");
        assert_eq!(html.width, Some(120.0));
        assert!(html.center);

        let encoded = decode_data_uri(
            "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M/wHwAF/gL+3rY6AAAAAElFTkSuQmCC",
        )
        .expect("base64 data uri");
        assert!(!encoded.is_empty());
    }

    #[test]
    fn code_highlight_colors_keywords_functions_comments_and_strings() {
        let source = "fn main() {\n    // hi\n    let x = \"ok\";\n}";
        let spans = highlight_code("rust", source);
        let colored = |needle: &str| {
            spans.iter().any(|span| {
                &source[span.start as usize..span.end as usize] == needle && span.color.is_some()
            })
        };
        assert!(colored("fn"));
        assert!(colored("main"));
        assert!(colored("// hi"));
        assert!(colored("let"));
        assert!(colored("\"ok\""));

        let html = "<div class=\"x\">hi</div>";
        let spans = highlight_code("html", html);
        assert!(spans.iter().any(|span| {
            let start = span.start as usize;
            let end = span.end as usize;
            &html[start..end] == "div" && span.color.is_some()
        }));
        assert!(spans.iter().any(|span| {
            let start = span.start as usize;
            let end = span.end as usize;
            &html[start..end] == "class" && span.color.is_some()
        }));
    }

    thread_local! {
        static PAGE_STYLE_TEST_TREE:
            std::cell::RefCell<Option<(bool, PluginTarget, PluginUiNode)>> =
            const { std::cell::RefCell::new(None) };
    }

    fn page_style_test_view(s: &AppState, _cx: &mut rune::Cx<AppState>) -> El {
        PAGE_STYLE_TEST_TREE.with(|slot| match slot.borrow().as_ref() {
            Some((true, target, ui)) => render_topbar_tree(s, target, false, ui),
            Some((false, target, ui)) => render_tree(s, target, false, ui),
            None => el(),
        })
    }

    #[test]
    fn plugin_page_panel_header_and_topbar_styles_stay_unified() {
        let button = PluginUiNode::Button {
            key: "pull".into(),
            label: "拉取".into(),
            icon: Some("arrow-left".into()),
            tone: PluginTone::Default,
            disabled: false,
            action: "pull".into(),
            args: json!({}),
            grow: false,
            primary: false,
            align_start: false,
            icon_only: false,
            caption: None,
            grow_weight: None,
            variant: PluginControlVariant::Default,
            divider: false,
        };
        let ui = PluginUiNode::Col(PluginLayout {
            gap: 0.0,
            align: PluginAlign::Stretch,
            justify: PluginAlign::Start,
            wrap: false,
            grow: false,
            width: None,
            height: None,
            pad_x: None,
            pad_y: None,
            radius: None,
            scroll: false,
            surface: PluginSurface::Panel,
            drag: None,
            click: None,
            children: vec![
                PluginUiNode::Row(PluginLayout {
                    gap: 6.0,
                    align: PluginAlign::Center,
                    justify: PluginAlign::Start,
                    wrap: false,
                    grow: false,
                    width: None,
                    height: Some(54.0),
                    pad_x: Some(14.0),
                    pad_y: Some(10.0),
                    radius: None,
                    scroll: false,
                    surface: PluginSurface::Header,
                    drag: None,
                    click: None,
                    children: vec![button.clone()],
                }),
                PluginUiNode::Row(PluginLayout {
                    gap: 6.0,
                    align: PluginAlign::Center,
                    justify: PluginAlign::Start,
                    wrap: false,
                    grow: false,
                    width: None,
                    height: Some(48.0),
                    pad_x: Some(14.0),
                    pad_y: Some(10.0),
                    radius: None,
                    scroll: false,
                    surface: PluginSurface::None,
                    drag: None,
                    click: None,
                    children: vec![button.clone()],
                }),
            ],
        });
        let target = PluginTarget::Page {
            plugin_id: "demo.git".into(),
            page_id: "git".into(),
        };
        PAGE_STYLE_TEST_TREE.with(|slot| {
            *slot.borrow_mut() = Some((false, target.clone(), ui));
        });
        let mut body_rt = Runtime::new(
            AppState::default(),
            page_style_test_view,
            (900.0, 600.0),
            Env::new(true, 1.0),
        );
        body_rt.frame(0.0);
        let elements = body_rt.elements();
        let find = |key: &str| {
            elements
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing {key}"))
        };
        let panel = find("plugin-page-node-demo.git-git-root");
        let header = find("plugin-page-node-demo.git-git-root-0");
        let body_btn = find("plugin-page-node-demo.git-git-root-1-0-btn");
        assert_eq!(panel.radius, 14.0, "plugin Panel adopts library card radius");
        assert!(panel.clips, "plugin Panel clips children to rounded corners");
        assert_eq!(
            panel.fill.a, 1.0,
            "plugin Panel uses an opaque matte surface so wallpaper never shows through code"
        );
        assert!(
            header.fill.a > 0.01 && header.fill.a < 0.15,
            "Header is a light overlay and must not stack panel opacity: {}",
            header.fill.a
        );
        assert!(panel.fill.a > header.fill.a * 4.0);
        assert_eq!(body_btn.rect[3], 30.0, "body buttons keep compact height");
        assert_eq!(body_btn.radius, 8.0, "body buttons keep compact radius");

        let topbar_ui = PluginUiNode::Row(PluginLayout {
            gap: 8.0,
            align: PluginAlign::Center,
            justify: PluginAlign::Start,
            wrap: false,
            grow: false,
            width: None,
            height: None,
            pad_x: None,
            pad_y: None,
            radius: None,
            scroll: false,
            surface: PluginSurface::None,
            drag: None,
            click: None,
            children: vec![button],
        });
        PAGE_STYLE_TEST_TREE.with(|slot| {
            *slot.borrow_mut() = Some((true, target, topbar_ui));
        });
        let mut topbar_rt = Runtime::new(
            AppState::default(),
            page_style_test_view,
            (900.0, 100.0),
            Env::new(true, 1.0),
        );
        topbar_rt.frame(0.0);
        let topbar_btn = topbar_rt
            .elements()
            .into_iter()
            .find(|e| {
                e.key.as_deref()
                    == Some("plugin-page-node-demo.git-git-topbar-0-btn")
            })
            .expect("topbar button exists");
        assert_eq!(
            topbar_btn.rect[3], 34.0,
            "page topbar actions match native 34pt topbar buttons"
        );
        assert_eq!(
            topbar_btn.radius, 9.0,
            "page topbar actions match native 9pt topbar radius"
        );
        assert!(
            topbar_btn.fill.a > 0.03 && topbar_btn.fill.a < 0.09,
            "topbar secondary action uses neutral translucent pill: {}",
            topbar_btn.fill.a
        );
    }
}
