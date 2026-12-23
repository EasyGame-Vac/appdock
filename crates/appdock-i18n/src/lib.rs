//! AppDock 宿主侧多语言运行时：内置 zh-CN / en-US 词条，支持外部数据型语言包。
//!
//! 界面文案默认使用中文源文：`tr("中文源文")` 会自动查当前语言表，缺失时回退英文或源文；
//! 新增/动态文案使用语义 key：`t("settings.language")` / `tf("key {} {}", &[a, b])`。
//! 外部语言包是纯数据 JSON，不执行任何代码，放在：
//! - `%APPDATA%\AppDock\locales\<locale>.json`
//! - `%APPDATA%\AppDock\plugins\<plugin>\locales\<locale>.json`
//!
//! 结构：`{ "locale": "ja-JP", "name": "日本語", "messages": { "源文或 key": "译文" } }`。
//! 值为空字符串的条目会被忽略，以便模板未填完时回退到英文 / 中文源文。

use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

const ZH_CN_JSON: &str = include_str!("../locales/zh-CN.json");
const EN_US_JSON: &str = include_str!("../locales/en-US.json");
const DEFAULT_LOCALE: &str = "zh-CN";

#[derive(Clone, Debug)]
pub struct LocaleInfo {
    pub code: String,
    pub name: String,
    pub builtin: bool,
}

#[derive(Clone, Debug)]
struct Catalog {
    code: String,
    name: String,
    messages: HashMap<String, String>,
    builtin: bool,
}

#[derive(Debug)]
struct Runtime {
    locale: String,
    catalogs: Vec<Catalog>,
    messages: HashMap<String, String>,
    extra_dir: Option<PathBuf>,
    plugins_root: Option<PathBuf>,
}

static RUNTIME: OnceLock<RwLock<Runtime>> = OnceLock::new();

fn runtime() -> &'static RwLock<Runtime> {
    RUNTIME.get_or_init(|| {
        let catalogs = builtin_catalogs();
        let messages = catalogs
            .iter()
            .find(|c| c.code == DEFAULT_LOCALE)
            .map(|c| c.messages.clone())
            .unwrap_or_default();
        RwLock::new(Runtime {
            locale: DEFAULT_LOCALE.to_string(),
            catalogs,
            messages,
            extra_dir: None,
            plugins_root: None,
        })
    })
}

fn parse_catalog_value(value: &Value, builtin: bool) -> Result<Catalog, String> {
    let code = value
        .get("locale")
        .or_else(|| value.get("code"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少 locale 字段".to_string())?
        .to_string();
    if !valid_locale_tag(&code) {
        return Err(format!("locale 字段不是有效语言标签：{code}"));
    }
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&code)
        .to_string();
    let mut messages = HashMap::new();
    if let Some(map) = value.get("messages").and_then(Value::as_object) {
        for (key, val) in map {
            if let Some(text) = val.as_str()
                && !text.trim().is_empty()
            {
                messages.insert(key.clone(), text.to_string());
            }
        }
    }
    Ok(Catalog {
        code,
        name,
        messages,
        builtin,
    })
}

fn parse_catalog(text: &str, builtin: bool) -> Result<Catalog, String> {
    let text = text.trim_start_matches('\u{feff}');
    let value: Value = serde_json::from_str(text).map_err(|e| format!("不是合法 JSON：{e}"))?;
    parse_catalog_value(&value, builtin)
}

fn builtin_catalogs() -> Vec<Catalog> {
    let mut out = Vec::new();
    for (source, builtin) in [(ZH_CN_JSON, true), (EN_US_JSON, true)] {
        match parse_catalog(source, builtin) {
            Ok(cat) => out.push(cat),
            Err(e) => eprintln!("AppDock: 内置语言表解析失败：{e}"),
        }
    }
    out
}

pub fn normalize_tag(tag: &str) -> String {
    tag.trim().replace('_', "-").to_ascii_lowercase()
}

/// 校验简化的 BCP 47 语言标签，例如 `zh-CN`、`ja-JP`、`pt-BR`、`zh-Hant-TW`。
///
/// 主语言为 2..=3 个 ASCII 字母，后续子标签为 1..=8 个 ASCII 字母或数字；
/// 允许 `-` 或 `_` 分隔。`locale` 文件、插件清单和索引共用同一校验。
pub fn valid_locale_tag(tag: &str) -> bool {
    let trimmed = tag.trim();
    if trimmed.is_empty() || trimmed.len() > 35 {
        return false;
    }
    let mut parts = trimmed.split(['-', '_']);
    let Some(primary) = parts.next() else {
        return false;
    };
    if !(2..=3).contains(&primary.len()) || !primary.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    for part in parts {
        if part.is_empty()
            || part.len() > 8
            || !part.chars().all(|c| c.is_ascii_alphanumeric())
        {
            return false;
        }
    }
    true
}

fn locale_primary(tag: &str) -> &str {
    tag.split(['-', '_']).next().unwrap_or(tag)
}

fn resolve_catalog_code(catalogs: &[Catalog], raw: &str) -> Option<String> {
    let wanted = normalize_tag(raw);
    if wanted.is_empty() {
        return None;
    }
    if let Some(c) = catalogs.iter().find(|c| normalize_tag(&c.code) == wanted) {
        return Some(c.code.clone());
    }
    if let Some(c) = catalogs
        .iter()
        .find(|c| normalize_tag(&c.code).starts_with(&(wanted.clone() + "-")))
    {
        return Some(c.code.clone());
    }
    let primary = locale_primary(&wanted);
    if let Some(c) = catalogs
        .iter()
        .find(|c| locale_primary(&normalize_tag(&c.code)) == primary)
    {
        return Some(c.code.clone());
    }
    None
}

fn native_locale() -> String {
    if let Ok(v) = std::env::var("APPDOCK_LOCALE")
        && !v.trim().is_empty()
    {
        return v;
    }
    sys_locale::get_locale().unwrap_or_else(|| DEFAULT_LOCALE.to_string())
}

fn load_catalog_file(path: &Path) -> Option<Catalog> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) => {
            eprintln!("AppDock: 无法读取语言包 {}：{e}", path.display());
            return None;
        }
    };
    let value: Value = match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(value) => value,
        Err(e) => {
            eprintln!("AppDock: 语言包 {} 无效：{e}", path.display());
            return None;
        }
    };
    // 导出的模板带 `_template: true`，在填写并删除该字段前不会被加载。
    if value.get("_template").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    match parse_catalog_value(&value, false) {
        Ok(cat) => Some(cat),
        Err(e) => {
            eprintln!("AppDock: 语言包 {} 无效：{e}", path.display());
            None
        }
    }
}

/// 校验单个数据语言包文件并返回其 locale 元信息，不加载进运行时。
///
/// 插件安装/清单校验和 CI/工具可复用此函数；模板文件（`_template: true`）视为未启用。
pub fn validate_locale_pack_file(path: &Path) -> Result<LocaleInfo, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("无法读取 {}：{e}", path.display()))?;
    let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("不是合法 JSON：{e}"))?;
    if value.get("_template").and_then(Value::as_bool) == Some(true) {
        return Err("仍是未启用的模板文件（_template: true）".to_string());
    }
    let cat = parse_catalog_value(&value, false)?;
    if cat.messages.is_empty() {
        return Err("messages 为空或没有有效译文".to_string());
    }
    Ok(LocaleInfo {
        code: cat.code,
        name: cat.name,
        builtin: false,
    })
}

fn push_catalog(catalogs: &mut Vec<Catalog>, cat: Catalog, origin: &str) {
    if catalogs
        .iter()
        .any(|c| normalize_tag(&c.code) == normalize_tag(&cat.code))
    {
        eprintln!(
            "AppDock: 忽略重复的语言包 {}（来自 {origin}；内置或先加载的语言包优先）",
            cat.code
        );
        return;
    }
    catalogs.push(cat);
}

fn append_dir_catalogs(catalogs: &mut Vec<Catalog>, dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    paths.sort();
    for path in paths {
        if let Some(cat) = load_catalog_file(&path) {
            push_catalog(catalogs, cat, &path.display().to_string());
        }
    }
}

fn append_plugin_catalogs(catalogs: &mut Vec<Catalog>, plugins_root: &Path) {
    let Ok(entries) = fs::read_dir(plugins_root) else {
        return;
    };
    let mut dirs: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for plugin_dir in dirs {
        append_dir_catalogs(catalogs, &plugin_dir.join("locales"));
    }
}

fn rebuild_catalogs(extra_dir: Option<&Path>, plugins_root: Option<&Path>) -> Vec<Catalog> {
    let mut catalogs = builtin_catalogs();
    if let Some(dir) = extra_dir {
        append_dir_catalogs(&mut catalogs, dir);
    }
    if let Some(root) = plugins_root {
        append_plugin_catalogs(&mut catalogs, root);
    }
    catalogs
}

fn apply_catalog_set(
    guard: &mut Runtime,
    catalogs: Vec<Catalog>,
    extra_dir: Option<PathBuf>,
    plugins_root: Option<PathBuf>,
) {
    let previous_locale = guard.locale.clone();
    guard.catalogs = catalogs;
    guard.extra_dir = extra_dir;
    guard.plugins_root = plugins_root;
    let code = resolve_catalog_code(&guard.catalogs, &previous_locale)
        .unwrap_or_else(|| DEFAULT_LOCALE.to_string());
    guard.messages = guard
        .catalogs
        .iter()
        .find(|c| c.code == code)
        .map(|c| c.messages.clone())
        .unwrap_or_default();
    guard.locale = code;
}

/// 初始化内置语言表并加载 `extra_dir` 下的外部语言包；可重复调用。
pub fn init(extra_dir: &Path) {
    let mut guard = runtime().write().unwrap_or_else(|e| e.into_inner());
    let extra = Some(extra_dir.to_path_buf());
    let plugins_root = guard.plugins_root.clone();
    let catalogs = rebuild_catalogs(extra.as_deref(), plugins_root.as_deref());
    apply_catalog_set(&mut guard, catalogs, extra, plugins_root);
}

/// 加载插件目录下的数据语言包：`<plugins_root>/<plugin>/locales/*.json`。
///
/// 文件格式与外部语言包一致（`locale` / `name` / `messages`），不执行任何进程；
/// 已存在 locale 重复时忽略，保证内置与外部优先级稳定。
pub fn load_plugin_locale_packs(plugins_root: &Path) {
    let mut guard = runtime().write().unwrap_or_else(|e| e.into_inner());
    let extra_dir = guard.extra_dir.clone();
    let plugins = Some(plugins_root.to_path_buf());
    let catalogs = rebuild_catalogs(extra_dir.as_deref(), plugins.as_deref());
    apply_catalog_set(&mut guard, catalogs, extra_dir, plugins);
}

/// 重新扫描已登记的外部语言包目录与插件目录，保留当前语言（若仍可用）。
///
/// 界面在展开语言下拉框时调用，因此用户新增/修改语言包后无需重启。
pub fn reload_external() {
    let mut guard = runtime().write().unwrap_or_else(|e| e.into_inner());
    let extra_dir = guard.extra_dir.clone();
    let plugins_root = guard.plugins_root.clone();
    let catalogs = rebuild_catalogs(extra_dir.as_deref(), plugins_root.as_deref());
    apply_catalog_set(&mut guard, catalogs, extra_dir, plugins_root);
}

/// 导出包含全部内置文案 key 的语言包模板到 `dir`。
///
/// 模板带有 `_template: true`，不会被加载；`messages` 的值预填英文参考，
/// 译者替换为目标语言并删除 `_template` 字段后，保存为 `dir/<locale>.json` 即可生效。
pub fn export_template(dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("无法创建目录 {}：{e}", dir.display()))?;
    let mut keys = BTreeSet::new();
    let mut english: HashMap<String, String> = HashMap::new();
    let mut chinese: HashMap<String, String> = HashMap::new();
    {
        let guard = runtime().read().unwrap_or_else(|e| e.into_inner());
        for cat in guard.catalogs.iter().filter(|c| c.builtin) {
            keys.extend(cat.messages.keys().cloned());
            let normalized = normalize_tag(&cat.code);
            if normalized == "en-us" {
                english.extend(cat.messages.iter().map(|(k, v)| (k.clone(), v.clone())));
            } else if locale_primary(&normalized) == "zh" {
                chinese.extend(cat.messages.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
        }
    }
    let mut messages = Map::new();
    for key in keys {
        let reference = english
            .get(&key)
            .or_else(|| chinese.get(&key))
            .cloned()
            .unwrap_or_else(|| key.clone());
        messages.insert(key, Value::String(reference));
    }
    let template = serde_json::json!({
        "_template": true,
        "_instructions": "messages 的值已填入英文参考：把需要翻译的条目替换为目标语言，未替换的条目会显示英文。修改 locale 与 name，删除 _template 行并保存为 <locale>.json，然后重新打开语言下拉框加载。",
        "locale": "xx-XX",
        "name": "Language name",
        "messages": Value::Object(messages),
    });
    let mut path = dir.join("language-template.json");
    let mut index = 2;
    while path.exists() {
        path = dir.join(format!("language-template-{index}.json"));
        index += 1;
    }
    let text = serde_json::to_string_pretty(&template)
        .map_err(|e| format!("无法序列化语言包模板：{e}"))?;
    fs::write(&path, format!("{text}\n"))
        .map_err(|e| format!("无法写入 {}：{e}", path.display()))?;
    Ok(path)
}

pub fn available_locales() -> Vec<LocaleInfo> {
    runtime()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .catalogs
        .iter()
        .map(|c| LocaleInfo {
            code: c.code.clone(),
            name: c.name.clone(),
            builtin: c.builtin,
        })
        .collect()
}

pub fn current_locale() -> String {
    runtime()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .locale
        .clone()
}

/// 按 `pref` 切换语言：`system` / 空值跟随系统，其余按 locale 标签匹配。
pub fn apply_language_pref(pref: &str) -> Result<String, String> {
    let raw = pref.trim();
    let wanted = if raw.is_empty() || raw.eq_ignore_ascii_case("system") {
        native_locale()
    } else {
        raw.to_string()
    };
    let mut guard = runtime().write().unwrap_or_else(|e| e.into_inner());
    let code = resolve_catalog_code(&guard.catalogs, &wanted)
        .or_else(|| resolve_catalog_code(&guard.catalogs, DEFAULT_LOCALE))
        .ok_or_else(|| "没有可用的语言表".to_string())?;
    guard.messages = guard
        .catalogs
        .iter()
        .find(|c| c.code == code)
        .map(|c| c.messages.clone())
        .unwrap_or_default();
    guard.locale = code.clone();
    Ok(code)
}

/// 当前语言是否使用中文源文（用于需要原文直出的场景）。
pub fn is_source_locale() -> bool {
    let guard = runtime().read().unwrap_or_else(|e| e.into_inner());
    locale_primary(&normalize_tag(&guard.locale)) == "zh"
}

/// 语义 key 翻译（缺失时回退 en-US，再回退 key 本身）。
pub fn t(key: &str) -> String {
    let guard = runtime().read().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = guard.messages.get(key) {
        return v.clone();
    }
    if let Some(v) = guard
        .catalogs
        .iter()
        .find(|c| c.code == "en-US")
        .and_then(|c| c.messages.get(key))
    {
        return v.clone();
    }
    key.to_string()
}

/// 语义 key 翻译并按顺序替换 `{}` 占位符。
pub fn tf(key: &str, args: &[&str]) -> String {
    fill_placeholders(t(key), args)
}

fn fill_placeholders(mut template: String, args: &[&str]) -> String {
    for value in args {
        if let Some(pos) = template.find("{}") {
            template.replace_range(pos..pos + 2, value);
        } else {
            break;
        }
    }
    template
}

/// 源文翻译：中文语言直接返回源文；其他语言查当前语言表，缺失时回退 en-US / 源文。
pub fn tr(source: &str) -> String {
    let guard = runtime().read().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = guard.messages.get(source) {
        return v.clone();
    }
    if locale_primary(&normalize_tag(&guard.locale)) == "zh" {
        return source.to_string();
    }
    if let Some(v) = guard
        .catalogs
        .iter()
        .find(|c| c.code == "en-US")
        .and_then(|c| c.messages.get(source))
    {
        return v.clone();
    }
    source.to_string()
}

pub fn tr_owned(source: String) -> String {
    tr(&source)
}

/// 源文模板翻译并顺序替换 `{}`。
pub fn trf(template: &str, args: &[&str]) -> String {
    fill_placeholders(tr(template), args)
}

/// 将 locale 代码解析为当前语言表中显示的名称。
pub fn locale_display_name(code: &str) -> String {
    let guard = runtime().read().unwrap_or_else(|e| e.into_inner());
    let resolved = resolve_catalog_code(&guard.catalogs, code);
    resolved
        .and_then(|c| {
            guard
                .catalogs
                .iter()
                .find(|x| x.code == c)
                .map(|x| x.name.clone())
        })
        .unwrap_or_else(|| code.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn with_isolated_runtime<T>(f: impl FnOnce() -> T) -> T {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // 测试只使用独立目录，避免读取系统外部语言包。
        init(Path::new("__appdock_i18n_no_such_dir__"));
        let out = f();
        let _ = apply_language_pref("zh-CN");
        out
    }

    #[test]
    fn builtin_languages_available() {
        with_isolated_runtime(|| {
            let locales = available_locales();
            assert!(locales.iter().any(|l| l.code == "zh-CN"));
            assert!(locales.iter().any(|l| l.code == "en-US"));
        });
    }

    #[test]
    fn switches_between_chinese_source_and_english() {
        with_isolated_runtime(|| {
            let _ = apply_language_pref("zh-CN");
            assert_eq!(tr("设置"), "设置");
            let code = apply_language_pref("en-US").unwrap();
            assert_eq!(code, "en-US");
            assert_eq!(tr("设置"), "Settings");
            assert_eq!(t("settings.language"), "Language");
        });
    }

    #[test]
    fn system_pref_never_fails_and_unknown_locale_falls_back() {
        with_isolated_runtime(|| {
            let _ = apply_language_pref("system");
            assert!(!current_locale().is_empty());
            let _ = apply_language_pref("xx-YY");
            assert!(
                available_locales()
                    .iter()
                    .any(|l| l.code == current_locale())
            );
        });
    }

    #[test]
    fn external_pack_template_and_reload() {
        with_isolated_runtime(|| {
            let dir =
                std::env::temp_dir().join(format!("appdock-i18n-pack-test-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();

            let template = export_template(&dir).unwrap();
            assert!(template.exists());
            let template_value: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(&template).unwrap()).unwrap();
            assert_eq!(template_value["_template"], true);
            assert_eq!(template_value["messages"]["设置"], "Settings");
            assert_eq!(template_value["messages"]["settings.language"], "Language");
            init(&dir);
            assert!(
                !available_locales().iter().any(|l| l.code == "xx-XX"),
                "template must not be loaded as a language"
            );

            let pack = serde_json::json!({
                "locale": "ja-JP",
                "name": "日本語",
                "messages": {
                    "设置": "設定",
                    "语言": "",
                }
            });
            // 记事本等 Windows 工具可能写入 UTF-8 BOM，加载器应容忍。
            fs::write(
                dir.join("ja-JP.json"),
                format!("\u{feff}{}", serde_json::to_string_pretty(&pack).unwrap()),
            )
            .unwrap();
            init(&dir);
            assert_eq!(apply_language_pref("ja-JP").unwrap(), "ja-JP");
            assert_eq!(tr("设置"), "設定");
            // 空译文视为未翻译，回退英文。
            assert_eq!(tr("语言"), "Language");
            assert_eq!(tr("主题"), "Theme");

            let info = validate_locale_pack_file(&dir.join("ja-JP.json")).unwrap();
            assert_eq!((info.code.as_str(), info.name.as_str()), ("ja-JP", "日本語"));
            assert!(valid_locale_tag("zh-Hant-TW"));
            assert!(!valid_locale_tag("x"));
            assert!(!valid_locale_tag("en--US"));
            assert!(
                validate_locale_pack_file(&template)
                    .unwrap_err()
                    .contains("_template")
            );

            let pack2 = serde_json::json!({
                "locale": "ko-KR",
                "name": "한국어",
                "messages": { "设置": "설정" }
            });
            fs::write(
                dir.join("ko-KR.json"),
                serde_json::to_string_pretty(&pack2).unwrap(),
            )
            .unwrap();
            reload_external();
            assert!(available_locales().iter().any(|l| l.code == "ko-KR"));

            // 插件目录语言包：<plugins_root>/<plugin>/locales/*.json。
            let plugin_locales = dir.join("plugins").join("locale.fr").join("locales");
            fs::create_dir_all(&plugin_locales).unwrap();
            let plugin_pack = serde_json::json!({
                "locale": "fr-FR",
                "name": "Français",
                "messages": { "设置": "Paramètres" }
            });
            fs::write(
                plugin_locales.join("fr-FR.json"),
                serde_json::to_string_pretty(&plugin_pack).unwrap(),
            )
            .unwrap();
            load_plugin_locale_packs(&dir.join("plugins"));
            assert_eq!(apply_language_pref("fr-FR").unwrap(), "fr-FR");
            assert_eq!(tr("设置"), "Paramètres");

            let _ = fs::remove_dir_all(&dir);
        });
    }
}
