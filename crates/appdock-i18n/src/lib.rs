//! AppDock 轻量国际化：内置 zh-CN / en-US 文案表，支持外部数据型语言包。
//!
//! 现有界面大量使用中文源文，`tr("中文源文")` 会自动查当前语言表，缺失时回退中文源文；
//! 新增/动态文案可使用语义 key（`t("settings.language")` / `tf("key {} {}", &[a, b])`）。
//! 外部语言包放在 `%APPDATA%\AppDock\locales\<locale>.json`，结构为：
//! `{ "locale": "ja-JP", "name": "日本語", "messages": { "源文或 key": "译文" } }`。

use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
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
        })
    })
}

fn parse_catalog(text: &str, builtin: bool) -> Result<Catalog, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("不是合法 JSON：{e}"))?;
    let code = value
        .get("locale")
        .or_else(|| value.get("code"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少 locale 字段".to_string())?
        .to_string();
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
            if let Some(text) = val.as_str() {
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

/// 初始化内置文案并加载 `extra_dir` 下的外部数据型语言包；可重复调用。
pub fn init(extra_dir: &Path) {
    let mut catalogs = builtin_catalogs();
    if let Ok(entries) = fs::read_dir(extra_dir) {
        let mut paths: Vec<_> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect();
        paths.sort();
        for path in paths {
            let parsed = fs::read_to_string(&path)
                .map_err(|e| format!("无法读取 {}：{e}", path.display()))
                .and_then(|text| parse_catalog(&text, false));
            match parsed {
                Ok(cat) => {
                    if catalogs.iter().any(|c| normalize_tag(&c.code) == normalize_tag(&cat.code)) {
                        eprintln!("AppDock: 忽略重复的语言包 {}", cat.code);
                    } else {
                        catalogs.push(cat);
                    }
                }
                Err(e) => eprintln!("AppDock: 语言包 {} 无效：{e}", path.display()),
            }
        }
    }
    let current_locale = {
        let guard = runtime().read().unwrap_or_else(|e| e.into_inner());
        guard.locale.clone()
    };
    let mut guard = runtime().write().unwrap_or_else(|e| e.into_inner());
    guard.catalogs = catalogs;
    let code = resolve_catalog_code(&guard.catalogs, &current_locale)
        .unwrap_or_else(|| DEFAULT_LOCALE.to_string());
    guard.messages = guard
        .catalogs
        .iter()
        .find(|c| c.code == code)
        .map(|c| c.messages.clone())
        .unwrap_or_default();
    guard.locale = code;
}

/// 加载插件目录下的数据型语言包：`<plugins_root>/<plugin>/locales/*.json`。
///
/// 文件格式与内置语言表一致（`locale`、`name`、`messages`），不启动任何进程；
/// 与已加载 locale 重复时忽略，保证内置表不被外部覆盖。
pub fn load_plugin_locale_packs(plugins_root: &Path) {
    let Ok(entries) = fs::read_dir(plugins_root) else {
        return;
    };
    let mut dirs: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for plugin_dir in dirs {
        let locale_dir = plugin_dir.join("locales");
        let Ok(files) = fs::read_dir(&locale_dir) else {
            continue;
        };
        let mut paths: Vec<_> = files
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
            .collect();
        paths.sort();
        for path in paths {
            let parsed = fs::read_to_string(&path)
                .map_err(|e| format!("无法读取 {}：{e}", path.display()))
                .and_then(|text| parse_catalog(&text, false));
            match parsed {
                Ok(mut cat) => {
                    cat.builtin = false;
                    let mut guard = runtime().write().unwrap_or_else(|e| e.into_inner());
                    if guard
                        .catalogs
                        .iter()
                        .any(|c| normalize_tag(&c.code) == normalize_tag(&cat.code))
                    {
                        eprintln!("AppDock: 忽略重复的插件语言包 {}", cat.code);
                    } else {
                        guard.catalogs.push(cat);
                    }
                }
                Err(e) => eprintln!("AppDock: 插件语言包 {} 无效：{e}", path.display()),
            }
        }
    }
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

/// 按 `pref` 设置语言：`system` / 空字符串表示跟随系统，否则按 locale 标签匹配。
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

/// 当前语言是否使用中文源文（中文表不需要查找译文）。
pub fn is_source_locale() -> bool {
    let guard = runtime().read().unwrap_or_else(|e| e.into_inner());
    locale_primary(&normalize_tag(&guard.locale)) == "zh"
}

/// 语义 key 翻译（缺失时回退 `key` 本身）。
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

/// 中文源文翻译：当前为中文时原样返回；否则按当前语言表、en-US、源文依次回退。
pub fn tr(source: &str) -> String {
    {
        let guard = runtime().read().unwrap_or_else(|e| e.into_inner());
        if locale_primary(&normalize_tag(&guard.locale)) == "zh" {
            return source.to_string();
        }
        if let Some(v) = guard.messages.get(source) {
            return v.clone();
        }
        if let Some(v) = guard
            .catalogs
            .iter()
            .find(|c| c.code == "en-US")
            .and_then(|c| c.messages.get(source))
        {
            return v.clone();
        }
    }
    source.to_string()
}

pub fn tr_owned(source: String) -> String {
    tr(&source)
}

/// 中文源文模板翻译并按顺序替换 `{}`。
pub fn trf(template: &str, args: &[&str]) -> String {
    fill_placeholders(tr(template), args)
}

/// 把任意 locale 解析成当前可用语言（用于界面显示）。
pub fn locale_display_name(code: &str) -> String {
    let guard = runtime().read().unwrap_or_else(|e| e.into_inner());
    let resolved = resolve_catalog_code(&guard.catalogs, code);
    resolved
        .and_then(|c| guard.catalogs.iter().find(|x| x.code == c).map(|x| x.name.clone()))
        .unwrap_or_else(|| code.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_isolated_runtime<T>(f: impl FnOnce() -> T) -> T {
        // 测试只依赖内置表，不读取系统外部语言包。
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
            assert!(available_locales().iter().any(|l| l.code == current_locale()));
        });
    }
}
