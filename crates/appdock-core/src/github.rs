//! GitHub 插件发现与安装：解析仓库地址、读取官方索引、拉取 plugin.json、
//! 下载仓库 zip 并安全安装到本地插件目录。
//!
//! 网络请求使用系统自带 `curl.exe`（Windows 10/11 自带），解压使用 `tar.exe`，
//! 不额外引入 HTTP / TLS / ZIP 依赖。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::plugins::{ALLOWED_ICONS, PluginManifest, load_manifest_from_dir, parse_manifest};

pub const DEFAULT_INDEX_URL: &str =
    "https://raw.githubusercontent.com/EasyGame-Vac/appdock-plugins/main/index.json";

/// 多插件仓库根目录的集合清单：列出仓库内每个子插件的相对目录。
pub const COLLECTION_MANIFEST_FILE: &str = "appdock-plugins.json";
/// GitHub 插件仓库约定使用的 topic，用于「GitHub 探索」发现。
pub const PLUGIN_SEARCH_TOPIC: &str = "appdock-plugin";
const COLLECTION_MAX_PLUGINS: usize = 64;
const INDEX_MAX_TAGS: usize = 8;
const SEARCH_PER_PAGE_MAX: u32 = 50;

/// 官方插件索引地址，可用环境变量 `APPDOCK_PLUGIN_INDEX_URL` 覆盖（也支持本地文件路径）。
pub fn index_url() -> String {
    std::env::var("APPDOCK_PLUGIN_INDEX_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_INDEX_URL.to_string())
}

fn valid_part(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !s.starts_with('.')
}

fn valid_relative_path(s: &str) -> bool {
    if s.is_empty() || s.len() > 256 || s.starts_with('/') || s.starts_with('\\') {
        return false;
    }
    s.split(['/', '\\'])
        .all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(':'))
}

fn valid_ref(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && !s.contains("..")
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '?' | '#' | '@'))
}

fn valid_plugin_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        && !s.starts_with('.')
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubSource {
    pub owner: String,
    pub repo: String,
    pub ref_: Option<String>,
    pub subdir: Option<String>,
}

impl GitHubSource {
    /// 解析 `owner/repo`、`owner/repo@ref`、`https://github.com/owner/repo`、
    /// `https://github.com/owner/repo/tree/<ref>/<subdir>`。
    pub fn parse(input: &str) -> Result<Self, String> {
        let trimmed = input.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return Err("请输入 GitHub 仓库地址，例如 owner/repo 或 https://github.com/owner/repo".into());
        }
        let mut text = trimmed.to_string();
        for prefix in [
            "https://github.com/",
            "http://github.com/",
            "https://www.github.com/",
            "github.com/",
        ] {
            if let Some(rest) = text.strip_prefix(prefix) {
                text = rest.to_string();
                break;
            }
        }
        if text.starts_with("http://") || text.starts_with("https://") {
            return Err("只支持 github.com 上的仓库地址".into());
        }
        let mut parts = text.split('/').filter(|p| !p.is_empty());
        let owner = parts.next().unwrap_or_default().to_string();
        let mut repo = parts.next().unwrap_or_default().to_string();
        if let Some(stripped) = repo.strip_suffix(".git") {
            repo = stripped.to_string();
        }
        let mut ref_: Option<String> = None;
        let mut subdir: Option<String> = None;
        if let Some((r, tail)) = repo.clone().split_once('@') {
            repo = r.to_string();
            if !tail.is_empty() {
                ref_ = Some(tail.to_string());
            }
        }
        let rest: Vec<&str> = parts.collect();
        if !rest.is_empty() {
            if rest[0] == "tree" && rest.len() >= 3 {
                ref_ = Some(rest[1].to_string());
                subdir = Some(rest[2..].join("/"));
            } else {
                return Err(format!(
                    "无法识别的 GitHub 地址：{trimmed}（支持 owner/repo、仓库首页或 /tree/<分支>/<子目录>）"
                ));
            }
        }
        if !valid_part(&owner) {
            return Err(format!("GitHub owner 不合法：{owner}"));
        }
        if !valid_part(&repo) {
            return Err(format!("GitHub 仓库名不合法：{repo}"));
        }
        if let Some(r) = &ref_
            && !valid_ref(r)
        {
            return Err(format!("GitHub ref 不合法：{r}"));
        }
        if let Some(sub) = &subdir
            && !valid_relative_path(sub)
        {
            return Err(format!("GitHub 子目录不合法：{sub}"));
        }
        Ok(Self {
            owner,
            repo,
            ref_,
            subdir,
        })
    }

    pub fn repo_label(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }

    pub fn display(&self) -> String {
        let mut s = self.repo_label();
        if let Some(r) = &self.ref_ {
            s.push('@');
            s.push_str(r);
        }
        if let Some(sub) = &self.subdir {
            s.push(':');
            s.push_str(sub);
        }
        s
    }

    pub fn raw_url(&self, file: &str) -> String {
        let ref_name = self.ref_.as_deref().unwrap_or("HEAD");
        let path = match &self.subdir {
            Some(sub) => format!("{}/{}", sub.trim_matches('/'), file),
            None => file.to_string(),
        };
        format!(
            "https://raw.githubusercontent.com/{}/{}/{}/{}",
            self.owner, self.repo, ref_name, path
        )
    }

    pub fn archive_url(&self) -> String {
        let ref_name = self.ref_.as_deref().unwrap_or("HEAD");
        format!(
            "https://github.com/{}/{}/archive/{}.zip",
            self.owner, self.repo, ref_name
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub source: GitHubSource,
    pub version: Option<String>,
    pub icon: Option<String>,
    pub api_version: u32,
    pub min_app_version: Option<String>,
    pub tags: Vec<String>,
    /// 语言包条目的目标语言标签（如 `ja-JP` / `zh-TW`）；普通插件为 None。
    pub locale: Option<String>,
}

impl IndexEntry {
    pub fn repo_label(&self) -> String {
        self.source.repo_label()
    }
}

/// 多插件仓库集合清单中的一项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionPluginRef {
    pub path: String,
    pub name: Option<String>,
    pub description: Option<String>,
}

/// `appdock-plugins.json` 的解析结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoCollection {
    pub schema_version: u32,
    pub plugins: Vec<CollectionPluginRef>,
}

fn parse_relative_subdir(raw: &str, context: &str) -> Result<String, String> {
    let normalized = raw.trim().replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("{context} 必须是仓库内相对路径：{raw}"));
    }
    let trimmed = normalized.trim_end_matches('/');
    if !valid_relative_path(trimmed) {
        return Err(format!("{context} 不合法：{raw}"));
    }
    Ok(trimmed.to_string())
}

/// 解析仓库根目录的 `appdock-plugins.json`：一个仓库可以同时提供多个子插件。
pub fn parse_collection(text: &str) -> Result<RepoCollection, String> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| format!("{COLLECTION_MANIFEST_FILE} 不是合法 JSON：{e}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| format!("{COLLECTION_MANIFEST_FILE} 必须是 JSON 对象"))?;
    let schema_version = match obj.get("schemaVersion") {
        None | Some(Value::Null) => 1,
        Some(v) => v
            .as_u64()
            .ok_or_else(|| format!("{COLLECTION_MANIFEST_FILE} 的 schemaVersion 必须是整数"))?,
    };
    if schema_version != 1 {
        return Err(format!(
            "不支持的仓库插件集合版本 {schema_version}（当前支持 1）"
        ));
    }
    let arr = obj
        .get("plugins")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{COLLECTION_MANIFEST_FILE} 缺少 plugins 数组"))?;
    if arr.is_empty() {
        return Err(format!("{COLLECTION_MANIFEST_FILE} 至少需要声明一个插件"));
    }
    if arr.len() > COLLECTION_MAX_PLUGINS {
        return Err(format!(
            "{COLLECTION_MANIFEST_FILE} 插件数量超过上限（最多 {COLLECTION_MAX_PLUGINS} 个）"
        ));
    }
    let mut plugins = Vec::with_capacity(arr.len());
    let mut seen = std::collections::HashSet::new();
    for (idx, item) in arr.iter().enumerate() {
        let pos = idx + 1;
        let obj = item
            .as_object()
            .ok_or_else(|| format!("{COLLECTION_MANIFEST_FILE} 第 {pos} 项必须是对象"))?;
        let raw_path = obj
            .get("path")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{COLLECTION_MANIFEST_FILE} 第 {pos} 项缺少 path"))?;
        let path = parse_relative_subdir(raw_path, &format!("第 {pos} 项 path"))?;
        if !seen.insert(path.clone()) {
            return Err(format!(
                "{COLLECTION_MANIFEST_FILE} 存在重复的插件目录：{path}"
            ));
        }
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let description = obj
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        plugins.push(CollectionPluginRef {
            path,
            name,
            description,
        });
    }
    Ok(RepoCollection {
        schema_version: schema_version as u32,
        plugins,
    })
}

/// 单个已从仓库读取并校验通过的插件。
#[derive(Clone, Debug, PartialEq)]
pub struct DiscoveredPlugin {
    pub source: GitHubSource,
    pub manifest: PluginManifest,
}

/// 仓库内插件发现结果：`errors` 记录部分子插件加载失败的原因，成功项仍可选择。
#[derive(Clone, Debug, PartialEq)]
pub struct RepoDiscovery {
    pub plugins: Vec<DiscoveredPlugin>,
    pub errors: Vec<String>,
}

fn parse_index_tags(item: &Value, pos: usize) -> Result<Vec<String>, String> {
    let Some(raw) = item.get("tags") else {
        return Ok(Vec::new());
    };
    if raw.is_null() {
        return Ok(Vec::new());
    }
    let arr = raw
        .as_array()
        .ok_or_else(|| format!("索引第 {pos} 项 tags 必须是字符串数组"))?;
    if arr.len() > INDEX_MAX_TAGS {
        return Err(format!(
            "索引第 {pos} 项 tags 最多 {INDEX_MAX_TAGS} 个"
        ));
    }
    let mut tags = Vec::new();
    for tag in arr {
        let text = tag
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("索引第 {pos} 项 tags 只能包含非空字符串"))?;
        if text.chars().count() > 24 {
            return Err(format!("索引第 {pos} 项 tag 过长（最多 24 字符）：{text}"));
        }
        if !tags.iter().any(|existing| existing == text) {
            tags.push(text.to_string());
        }
    }
    Ok(tags)
}

pub fn parse_index(text: &str) -> Result<Vec<IndexEntry>, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("插件索引不是合法 JSON：{e}"))?;
    if let Some(obj) = value.as_object()
        && let Some(schema) = obj.get("schemaVersion")
        && !schema.is_null()
    {
        let schema = schema
            .as_u64()
            .ok_or_else(|| "插件索引 schemaVersion 必须是整数".to_string())?;
        if schema != 1 {
            return Err(format!("不支持的插件索引版本 {schema}（当前支持 1）"));
        }
    }
    let arr = if let Some(arr) = value.get("plugins").and_then(Value::as_array) {
        arr
    } else if let Some(arr) = value.as_array() {
        arr
    } else {
        return Err("插件索引缺少 plugins 数组".into());
    };
    let mut entries: Vec<IndexEntry> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (idx, item) in arr.iter().enumerate() {
        let pos = idx + 1;
        if !item.is_object() {
            return Err(format!("索引第 {pos} 项必须是对象"));
        }
        let repo_text = item
            .get("repo")
            .and_then(Value::as_str)
            .or_else(|| item.get("repository").and_then(Value::as_str))
            .ok_or_else(|| format!("索引第 {pos} 项缺少 repo"))?;
        let mut source = GitHubSource::parse(repo_text)
            .map_err(|e| format!("索引第 {pos} 项 repo 无效：{e}"))?;
        if let Some(r) = item.get("ref") {
            if !r.is_null() {
                let r = r
                    .as_str()
                    .ok_or_else(|| format!("索引第 {pos} 项 ref 必须是字符串"))?;
                let r = r.trim();
                if !r.is_empty() {
                    if !valid_ref(r) {
                        return Err(format!("索引第 {pos} 项 ref 不合法：{r}"));
                    }
                    source.ref_ = Some(r.to_string());
                }
            }
        }
        if let Some(sub) = item.get("subdir") {
            if !sub.is_null() {
                let sub = sub
                    .as_str()
                    .ok_or_else(|| format!("索引第 {pos} 项 subdir 必须是字符串"))?;
                if !sub.trim().is_empty() {
                    source.subdir = Some(parse_relative_subdir(
                        sub,
                        &format!("索引第 {pos} 项 subdir"),
                    )?);
                }
            }
        }
        let name = match item.get("name") {
            None | Some(Value::Null) => String::new(),
            Some(v) => v
                .as_str()
                .ok_or_else(|| format!("索引第 {pos} 项 name 必须是字符串"))?
                .trim()
                .to_string(),
        };
        let mut id = match item.get("id") {
            None | Some(Value::Null) => String::new(),
            Some(v) => v
                .as_str()
                .ok_or_else(|| format!("索引第 {pos} 项 id 必须是字符串"))?
                .trim()
                .to_string(),
        };
        if id.is_empty() {
            id = format!("{}-{}", source.owner, source.repo);
        }
        if !valid_plugin_id(&id) {
            return Err(format!(
                "索引第 {pos} 项 id 不合法：{id}（只允许字母数字、点、下划线、中划线，且最多 64 字符）"
            ));
        }
        if id.starts_with("core.") {
            return Err(format!(
                "索引第 {pos} 项 id 不能使用保留前缀 core.：{id}"
            ));
        }
        if !seen.insert(id.clone()) {
            return Err(format!("索引中存在重复插件 id：{id}"));
        }
        let api_version = match item.get("apiVersion") {
            None | Some(Value::Null) => crate::plugins::PLUGIN_API_VERSION,
            Some(v) => v
                .as_u64()
                .filter(|v| *v > 0 && *v <= u32::MAX as u64)
                .ok_or_else(|| format!("索引第 {pos} 项 apiVersion 必须是正整数"))?
                as u32,
        };
        let min_app_version = match item.get("minAppVersion") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let s = v
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| format!("索引第 {pos} 项 minAppVersion 必须是非空字符串"))?;
                Some(s.trim_start_matches('v').to_string())
            }
        };
        let icon = match item.get("icon") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let icon = v
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| format!("索引第 {pos} 项 icon 必须是非空字符串"))?;
                if !ALLOWED_ICONS.contains(&icon) {
                    return Err(format!("索引第 {pos} 项使用了未知图标：{icon}"));
                }
                Some(icon.to_string())
            }
        };
        let tags = parse_index_tags(item, pos)?;
        let locale = match item.get("locale") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let tag = v
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| format!("索引第 {pos} 项 locale 必须是非空字符串"))?;
                if !appdock_i18n::valid_locale_tag(tag) {
                    return Err(format!("索引第 {pos} 项 locale 不是有效语言标签：{tag}"));
                }
                Some(tag.to_string())
            }
        };
        entries.push(IndexEntry {
            name: if name.is_empty() {
                source.repo.clone()
            } else {
                name
            },
            id,
            description: item
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            author: item
                .get("author")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            source,
            version: item
                .get("version")
                .and_then(Value::as_str)
                .map(|s| s.trim().trim_start_matches('v').to_string())
                .filter(|s| !s.is_empty()),
            icon,
            api_version,
            min_app_version,
            tags,
            locale,
        });
    }
    Ok(entries)
}

fn run_capture(
    mut cmd: Command,
    timeout: Duration,
) -> Result<(ExitStatus, String, String), String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法启动外部命令：{e}"))?;
    let mut out_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "无法获取标准输出".to_string())?;
    let mut err_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "无法获取错误输出".to_string())?;
    let out_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out_pipe.read_to_end(&mut buf);
        buf
    });
    let err_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = err_pipe.read_to_end(&mut buf);
        buf
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = out_thread.join().unwrap_or_default();
                let err = err_thread.join().unwrap_or_default();
                return Ok((
                    status,
                    String::from_utf8_lossy(&out).into_owned(),
                    String::from_utf8_lossy(&err).into_owned(),
                ));
            }
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("网络请求超时（{} 秒）", timeout.as_secs()));
                }
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("等待外部命令结束失败：{e}")),
        }
    }
}

fn curl_program() -> &'static str {
    if cfg!(windows) { "curl.exe" } else { "curl" }
}

fn has_env_proxy() -> bool {
    [
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ]
    .iter()
    .any(|key| {
        std::env::var_os(key).is_some_and(|value| !value.to_string_lossy().trim().is_empty())
    })
}

fn normalize_proxy_addr(addr: &str, scheme: Option<&str>) -> String {
    let addr = addr.trim().trim_end_matches('/');
    if addr.contains("://") {
        return addr.to_string();
    }
    match scheme {
        Some("socks") | Some("socks5") => format!("socks5://{addr}"),
        _ => format!("http://{addr}"),
    }
}

fn parse_windows_proxy_server(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if !raw.contains('=') {
        return Some(normalize_proxy_addr(raw, None));
    }
    let mut http = None;
    let mut https = None;
    let mut socks = None;
    for part in raw.split(';') {
        let Some((kind, value)) = part.split_once('=') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match kind.trim().to_ascii_lowercase().as_str() {
            "https" => https = Some(normalize_proxy_addr(value, None)),
            "http" => http = Some(normalize_proxy_addr(value, None)),
            "socks" => socks = Some(normalize_proxy_addr(value, Some("socks"))),
            _ => {}
        }
    }
    https.or(http).or(socks)
}

#[cfg(windows)]
fn windows_system_proxy() -> Option<String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let settings = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    let enabled: u32 = settings.get_value("ProxyEnable").unwrap_or(0);
    if enabled == 0 {
        return None;
    }
    let raw: String = settings.get_value("ProxyServer").ok()?;
    parse_windows_proxy_server(&raw)
}

#[cfg(not(windows))]
fn windows_system_proxy() -> Option<String> {
    None
}

/// curl 不读取 Windows「Internet 选项」里的系统代理；未显式设置代理环境变量时补上系统代理。
fn apply_curl_proxy(cmd: &mut Command) {
    if has_env_proxy() {
        return;
    }
    if let Some(proxy) = windows_system_proxy() {
        cmd.args(["--proxy", &proxy]);
    }
}

/// 读取远程文本（http/https 用 curl；也支持本地文件路径 / `file://`，便于测试与离线索引）。
pub fn fetch_text(url: &str, timeout: Duration) -> Result<String, String> {
    let trimmed = url.trim();
    if let Some(path) = trimmed.strip_prefix("file://") {
        return std::fs::read_to_string(path)
            .map_err(|e| format!("无法读取 {}：{e}", path));
    }
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return std::fs::read_to_string(trimmed)
            .map_err(|e| format!("无法读取 {}：{e}", trimmed));
    }
    let mut cmd = Command::new(curl_program());
    cmd.args([
        "-fsSL",
        "--connect-timeout",
        "10",
        "--max-time",
        &timeout.as_secs().to_string(),
        "-A",
        "AppDock-PluginFetcher/0.1",
        trimmed,
    ]);
    apply_curl_proxy(&mut cmd);
    let (status, stdout, stderr) = run_capture(cmd, timeout + Duration::from_secs(5))
        .map_err(|e| format!("请求 {trimmed} 失败：{e}"))?;
    if !status.success() {
        let err = stderr.trim();
        return Err(if err.is_empty() {
            format!("请求 {trimmed} 失败（退出码 {}）", status.code().unwrap_or(-1))
        } else {
            format!("请求 {trimmed} 失败：{err}")
        });
    }
    Ok(stdout)
}

pub fn fetch_index_raw() -> Result<String, String> {
    let url = index_url();
    fetch_text(&url, Duration::from_secs(20))
}

/// 读取二进制资源（http/https 用 curl，也支持本地文件路径 / `file://`），用于 Markdown 图片等。
pub fn fetch_url_bytes(url: &str, timeout: Duration) -> Result<Vec<u8>, String> {
    let trimmed = url.trim();
    if let Some(path) = trimmed.strip_prefix("file://") {
        return std::fs::read(path).map_err(|e| format!("无法读取 {path}：{e}"));
    }
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return std::fs::read(trimmed).map_err(|e| format!("无法读取 {trimmed}：{e}"));
    }
    static NEXT_TMP: AtomicU64 = AtomicU64::new(1);
    let tmp = std::env::temp_dir().join(format!(
        "appdock-fetch-{}-{}.bin",
        std::process::id(),
        NEXT_TMP.fetch_add(1, Ordering::Relaxed)
    ));
    let tmp_arg = tmp.to_string_lossy().into_owned();
    let mut cmd = Command::new(curl_program());
    cmd.args([
        "-fsSL",
        "--connect-timeout",
        "8",
        "--max-time",
        &timeout.as_secs().to_string(),
        "-A",
        "AppDock-PluginFetcher/0.1",
        "-o",
        &tmp_arg,
        trimmed,
    ]);
    apply_curl_proxy(&mut cmd);
    let result = match run_capture(cmd, timeout + Duration::from_secs(5)) {
        Ok((status, _, _)) if status.success() => {
            std::fs::read(&tmp).map_err(|e| format!("读取下载内容失败：{e}"))
        }
        Ok((status, _, stderr)) => {
            let err = stderr.trim();
            Err(if err.is_empty() {
                format!("请求 {trimmed} 失败（退出码 {}）", status.code().unwrap_or(-1))
            } else {
                format!("请求 {trimmed} 失败：{err}")
            })
        }
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_file(&tmp);
    result
}

/// 从 GitHub 仓库读取并校验 plugin.json。
pub fn fetch_github_manifest(source: &GitHubSource) -> Result<PluginManifest, String> {
    let url = source.raw_url("plugin.json");
    let text = fetch_text(&url, Duration::from_secs(20))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{url} 不是合法 JSON：{e}"))?;
    let manifest = parse_manifest(&value, Path::new(&source.display()))?;
    Ok(manifest)
}

/// 读取并校验一个 GitHub 仓库中可安装的插件。
///
/// 规则：
/// - 根目录存在 `appdock-plugins.json`：按集合清单逐个读取子目录 `plugin.json`，返回所有可用子插件；
/// - 否则回退到根目录 `plugin.json`（兼容单插件仓库）；
/// - 输入地址带 `subdir` 时只读取该子目录的 `plugin.json`。
pub fn discover_repo_plugins(source: &GitHubSource) -> Result<RepoDiscovery, String> {
    if source.subdir.is_some() {
        let manifest = fetch_github_manifest(source)
            .map_err(|e| format!("读取 {} 失败：{e}", source.display()))?;
        return Ok(RepoDiscovery {
            plugins: vec![DiscoveredPlugin {
                source: source.clone(),
                manifest,
            }],
            errors: Vec::new(),
        });
    }
    let collection_url = source.raw_url(COLLECTION_MANIFEST_FILE);
    match fetch_text(&collection_url, Duration::from_secs(20)) {
        Ok(text) => {
            let collection = parse_collection(&text)?;
            let mut plugins = Vec::new();
            let mut errors = Vec::new();
            for item in collection.plugins {
                let mut sub_source = source.clone();
                sub_source.subdir = Some(item.path.clone());
                match fetch_github_manifest(&sub_source) {
                    Ok(manifest) => plugins.push(DiscoveredPlugin {
                        source: sub_source,
                        manifest,
                    }),
                    Err(e) => errors.push(format!("{}：{e}", item.path)),
                }
            }
            if plugins.is_empty() {
                return Err(format!(
                    "仓库内所有插件都无法加载：{}",
                    errors.join("；")
                ));
            }
            Ok(RepoDiscovery { plugins, errors })
        }
        Err(collection_err) => match fetch_github_manifest(source) {
            Ok(manifest) => Ok(RepoDiscovery {
                plugins: vec![DiscoveredPlugin {
                    source: source.clone(),
                    manifest,
                }],
                errors: Vec::new(),
            }),
            Err(plugin_err) => Err(format!(
                "仓库中未找到有效插件清单（需要 {COLLECTION_MANIFEST_FILE} 或根目录 plugin.json）；集合文件读取失败：{collection_err}；plugin.json 读取失败：{plugin_err}"
            )),
        },
    }
}

/// GitHub topic 搜索返回的仓库摘要。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubRepoSummary {
    pub full_name: String,
    pub description: String,
    pub default_branch: String,
    pub stars: u64,
    pub updated_at: String,
    pub html_url: String,
}

/// GitHub topic 搜索结果页。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubPluginSearch {
    pub total_count: u64,
    pub incomplete_results: bool,
    pub repos: Vec<GitHubRepoSummary>,
}

pub fn plugin_search_url(page: u32, per_page: u32) -> String {
    let page = page.max(1);
    let per_page = per_page.clamp(1, SEARCH_PER_PAGE_MAX);
    format!(
        "https://api.github.com/search/repositories?q=topic%3A{PLUGIN_SEARCH_TOPIC}&sort=updated&order=desc&per_page={per_page}&page={page}"
    )
}

/// 读取 GitHub 仓库搜索的原始 JSON（保留原文，供调用方做本地缓存）。
pub fn fetch_plugin_search_raw(page: u32, per_page: u32) -> Result<String, String> {
    let url = plugin_search_url(page, per_page);
    let mut cmd = Command::new(curl_program());
    cmd.args([
        "-sS",
        "--connect-timeout",
        "10",
        "--max-time",
        "20",
        "-A",
        "AppDock-PluginFetcher/0.1",
        "-H",
        "Accept: application/vnd.github+json",
        "-H",
        "X-GitHub-Api-Version: 2022-11-28",
        &url,
    ]);
    apply_curl_proxy(&mut cmd);
    let (status, stdout, stderr) = run_capture(cmd, Duration::from_secs(25))
        .map_err(|e| format!("请求 GitHub 仓库搜索失败：{e}"))?;
    if !status.success() {
        let err = stderr.trim();
        return Err(if err.is_empty() {
            format!("GitHub 仓库搜索失败（退出码 {}）", status.code().unwrap_or(-1))
        } else {
            format!("GitHub 仓库搜索失败：{err}")
        });
    }
    if stdout.trim().is_empty() {
        return Err("GitHub 仓库搜索没有返回内容".into());
    }
    Ok(stdout)
}

pub fn parse_plugin_search(text: &str) -> Result<GitHubPluginSearch, String> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| format!("GitHub 仓库搜索响应不是合法 JSON：{e}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "GitHub 仓库搜索响应必须是 JSON 对象".to_string())?;
    if let Some(message) = obj.get("message").and_then(Value::as_str)
        && !obj.contains_key("items")
    {
        return Err(format!("GitHub 仓库搜索失败：{message}"));
    }
    let total_count = obj
        .get("total_count")
        .and_then(Value::as_u64)
        .ok_or_else(|| "GitHub 仓库搜索响应缺少 total_count".to_string())?;
    let incomplete_results = obj
        .get("incomplete_results")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let items = obj
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| "GitHub 仓库搜索响应缺少 items 数组".to_string())?;
    let mut repos = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let pos = idx + 1;
        let full_name = item
            .get("full_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("GitHub 搜索结果第 {pos} 项缺少 full_name"))?;
        GitHubSource::parse(full_name)
            .map_err(|e| format!("GitHub 搜索结果第 {pos} 项 full_name 无效：{e}"))?;
        let html_url = item
            .get("html_url")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("https://github.com/{full_name}"));
        repos.push(GitHubRepoSummary {
            full_name: full_name.to_string(),
            description: item
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            default_branch: item
                .get("default_branch")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            stars: item.get("stargazers_count").and_then(Value::as_u64).unwrap_or(0),
            updated_at: item
                .get("updated_at")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string(),
            html_url,
        });
    }
    Ok(GitHubPluginSearch {
        total_count,
        incomplete_results,
        repos,
    })
}

fn copy_dir_recursive(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to)
        .map_err(|e| format!("无法创建目录 {}：{e}", to.display()))?;
    let entries = std::fs::read_dir(from)
        .map_err(|e| format!("无法读取目录 {}：{e}", from.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("读取目录项失败：{e}"))?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        let ty = entry
            .file_type()
            .map_err(|e| format!("读取文件类型失败：{e}"))?;
        if ty.is_dir() {
            copy_dir_recursive(&src, &dst)?;
        } else if ty.is_file() {
            std::fs::copy(&src, &dst)
                .map_err(|e| format!("复制 {} 失败：{e}", src.display()))?;
        }
    }
    Ok(())
}

fn find_plugin_root(extract_dir: &Path, source: &GitHubSource) -> Result<PathBuf, String> {
    // 解压后通常有一个顶层 `repo-ref` 目录；也兼容直接是文件的情况。
    let top_entries: Vec<PathBuf> = std::fs::read_dir(extract_dir)
        .map_err(|e| format!("无法读取解压目录：{e}"))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    let bases: Vec<PathBuf> = if top_entries.len() == 1 && !top_entries[0].join("plugin.json").is_file() {
        top_entries
    } else if top_entries.len() == 1 {
        top_entries
    } else {
        vec![extract_dir.to_path_buf()]
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    for base in &bases {
        let direct = match &source.subdir {
            Some(sub) => base.join(sub),
            None => base.clone(),
        };
        if direct.join("plugin.json").is_file() {
            return Ok(direct);
        }
        // 在解压结果中查找 plugin.json（最多 3 层）
        fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
            if depth > 3 {
                return;
            }
            let Ok(rd) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    if p.join("plugin.json").is_file() {
                        out.push(p.clone());
                    }
                    walk(&p, depth + 1, out);
                }
            }
        }
        walk(base, 1, &mut candidates);
    }
    if let Some(sub) = &source.subdir {
        let need = sub.trim_matches('/');
        if let Some(found) = candidates.iter().find(|p| {
            p.to_string_lossy()
                .replace('\\', "/")
                .ends_with(&format!("/{need}"))
        }) {
            return Ok(found.clone());
        }
    }
    candidates
        .into_iter()
        .next()
        .ok_or_else(|| "下载的压缩包中没有找到 plugin.json".to_string())
}

fn extract_zip(zip_path: &Path, extract_dir: &Path) -> Result<(), String> {
    let mut tar = Command::new(if cfg!(windows) { "tar.exe" } else { "tar" });
    tar.args(["-xf", &zip_path.to_string_lossy(), "-C", &extract_dir.to_string_lossy()]);
    let (status, _out, err) = run_capture(tar, Duration::from_secs(60))?;
    if status.success() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        let script = "$ErrorActionPreference='Stop'; Expand-Archive -LiteralPath $args[0] -DestinationPath $args[1] -Force";
        let mut ps = Command::new("powershell.exe");
        ps.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
            &zip_path.to_string_lossy(),
            &extract_dir.to_string_lossy(),
        ]);
        let (ps_status, _ps_out, ps_err) = run_capture(ps, Duration::from_secs(90))?;
        if ps_status.success() {
            return Ok(());
        }
        return Err(format!(
            "解压插件压缩包失败：{}；PowerShell 兜底也失败：{}",
            err.trim(),
            ps_err.trim()
        ));
    }
    #[cfg(not(windows))]
    {
        Err(format!("解压插件压缩包失败：{}", err.trim()))
    }
}

fn cleanup_dir(path: &Path) {
    let _ = std::fs::remove_dir_all(path);
}

/// 下载 GitHub 仓库 zip，解压并安装/更新到 `plugins_dir/<plugin.id>`。
///
/// 如果同名插件已存在则安全替换（先安装到临时目录，再备份旧目录、替换、清理备份）。
/// `expected` 为安装前向用户展示并确认的清单，安装时会校验实际下载到的清单与之一致，
/// 防止预览后仓库内容变化导致入口命令等与确认内容不符。
pub fn install_github_plugin(
    source: &GitHubSource,
    plugins_dir: &Path,
    expected: Option<&PluginManifest>,
) -> Result<PluginManifest, String> {
    std::fs::create_dir_all(plugins_dir)
        .map_err(|e| format!("无法创建插件目录 {}：{e}", plugins_dir.display()))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let temp_root = std::env::temp_dir().join(format!(
        "appdock-plugin-install-{}-{stamp}",
        std::process::id()
    ));
    let extract_dir = temp_root.join("extract");
    std::fs::create_dir_all(&extract_dir)
        .map_err(|e| format!("无法创建临时目录 {}：{e}", extract_dir.display()))?;
    let zip_path = temp_root.join("plugin.zip");

    let result = (|| -> Result<PluginManifest, String> {
        let archive_url = source.archive_url();
        let mut curl = Command::new(curl_program());
        curl.args([
            "-fsSL",
            "--connect-timeout",
            "10",
            "--max-time",
            "120",
            "-A",
            "AppDock-PluginFetcher/0.1",
            "-o",
            &zip_path.to_string_lossy(),
            &archive_url,
        ]);
        apply_curl_proxy(&mut curl);
        let (status, _out, err) = run_capture(curl, Duration::from_secs(130))
            .map_err(|e| format!("下载 {archive_url} 失败：{e}"))?;
        if !status.success() {
            return Err(format!(
                "下载 {archive_url} 失败：{}",
                if err.trim().is_empty() {
                    format!("退出码 {}", status.code().unwrap_or(-1))
                } else {
                    err.trim().to_string()
                }
            ));
        }
        extract_zip(&zip_path, &extract_dir)?;
        let root = find_plugin_root(&extract_dir, source)?;
        let manifest = load_manifest_from_dir(&root)?;
        if let Some(reason) = manifest.incompatible_reason() {
            return Err(format!("插件 {} 与当前 AppDock 不兼容：{reason}", manifest.id));
        }
        if let Some(expected) = expected {
            if manifest.id != expected.id {
                return Err(format!(
                    "仓库中的插件 id 为 {}，与预期 {} 不一致",
                    manifest.id, expected.id
                ));
            }
            if !manifest.same_definition(expected) {
                let label = |m: &PluginManifest| {
                    if m.entry.is_empty() {
                        "（无入口，主题包）".to_string()
                    } else {
                        m.entry.join(" ")
                    }
                };
                return Err(format!(
                    "仓库中的 plugin.json 与确认预览不一致（预览 v{} / 入口 {}，实际 v{} / 入口 {}）；仓库可能已更新，请重新读取插件信息后再确认安装",
                    expected.version,
                    label(expected),
                    manifest.version,
                    label(&manifest)
                ));
            }
        }
        let plugin_id = manifest.id.clone();
        let staging = plugins_dir.join(format!(
            ".{}.staging-{}-{stamp}",
            plugin_id,
            std::process::id()
        ));
        if staging.exists() {
            cleanup_dir(&staging);
        }
        copy_dir_recursive(&root, &staging)?;
        let target = plugins_dir.join(&plugin_id);
        let backup = plugins_dir.join(format!(
            ".{}.backup-{}-{stamp}",
            plugin_id,
            std::process::id()
        ));
        let mut had_backup = false;
        if target.exists() {
            if backup.exists() {
                cleanup_dir(&backup);
            }
            if let Err(e) = std::fs::rename(&target, &backup) {
                cleanup_dir(&staging);
                return Err(format!("无法备份旧插件目录 {}：{e}", target.display()));
            }
            had_backup = true;
        }
        if let Err(e) = std::fs::rename(&staging, &target) {
            if had_backup {
                let _ = std::fs::rename(&backup, &target);
            }
            cleanup_dir(&staging);
            return Err(format!("安装插件目录失败 {}：{e}", target.display()));
        }
        if had_backup {
            cleanup_dir(&backup);
        }
        load_manifest_from_dir(&target)
    })();

    cleanup_dir(&temp_root);
    result
}

/// 从本地插件目录安装/覆盖到受管目录 `plugins_dir/<plugin.id>`：
/// 读取并校验 `plugin.json`，复制到临时 staging，再把旧目录移动到备份后原子替换。
pub fn install_local_plugin(
    source_dir: &Path,
    plugins_dir: &Path,
    expected: Option<&PluginManifest>,
) -> Result<PluginManifest, String> {
    std::fs::create_dir_all(plugins_dir)
        .map_err(|e| format!("无法创建插件目录 {}：{e}", plugins_dir.display()))?;
    let root = source_dir.to_path_buf();
    let manifest = load_manifest_from_dir(&root)
        .map_err(|e| format!("读取本地插件目录 {} 失败：{e}", source_dir.display()))?;
    if let Some(expected) = expected {
        if manifest.id != expected.id {
            return Err(format!(
                "本地插件目录中的插件 id 为 {}，与预期 {} 不一致",
                manifest.id, expected.id
            ));
        }
        if !manifest.same_definition(expected) {
            return Err(format!(
                "本地插件目录中的 plugin.json 与扫描结果不一致（扫描 v{}，实际 v{}）；请重新扫描后再添加",
                expected.version, manifest.version
            ));
        }
    }
    let plugin_id = manifest.id.clone();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let staging = plugins_dir.join(format!(
        ".{}.staging-{}-{}",
        plugin_id,
        std::process::id(),
        stamp
    ));
    if staging.exists() {
        cleanup_dir(&staging);
    }
    copy_dir_recursive(&root, &staging)?;
    let target = plugins_dir.join(&plugin_id);
    let backup = plugins_dir.join(format!(
        ".{}.backup-{}-{}",
        plugin_id,
        std::process::id(),
        stamp
    ));
    let mut had_backup = false;
    if target.exists() {
        if backup.exists() {
            cleanup_dir(&backup);
        }
        if let Err(e) = std::fs::rename(&target, &backup) {
            cleanup_dir(&staging);
            return Err(format!("无法备份旧插件目录 {}：{e}", target.display()));
        }
        had_backup = true;
    }
    if let Err(e) = std::fs::rename(&staging, &target) {
        if had_backup {
            let _ = std::fs::rename(&backup, &target);
        }
        cleanup_dir(&staging);
        return Err(format!("安装插件目录失败 {}：{e}", target.display()));
    }
    if had_backup {
        cleanup_dir(&backup);
    }
    load_manifest_from_dir(&target)
}

/// 版本号比较（宽松的数字段比较；无法解析时按不相等处理）。
pub fn version_newer(latest: &str, current: &str) -> bool {
    let parse = |s: &str| -> Option<Vec<u64>> {
        let cleaned = s.trim().trim_start_matches('v');
        let parts: Result<Vec<u64>, _> = cleaned.split(['.', '-', '+']).map(|p| p.parse()).collect();
        parts.ok()
    };
    match (parse(latest), parse(current)) {
        (Some(a), Some(b)) => a > b,
        _ => latest.trim().trim_start_matches('v') != current.trim().trim_start_matches('v'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_sources() {
        let s = GitHubSource::parse("owner/repo").unwrap();
        assert_eq!((s.owner.as_str(), s.repo.as_str(), s.ref_.as_deref(), s.subdir.as_deref()), ("owner", "repo", None, None));
        assert_eq!(s.raw_url("plugin.json"), "https://raw.githubusercontent.com/owner/repo/HEAD/plugin.json");
        assert_eq!(s.archive_url(), "https://github.com/owner/repo/archive/HEAD.zip");

        let s = GitHubSource::parse("https://github.com/Owner/Repo.git").unwrap();
        assert_eq!(s.repo_label(), "Owner/Repo");

        let s = GitHubSource::parse("https://github.com/Owner/Repo/tree/main/plugins/demo").unwrap();
        assert_eq!(s.ref_.as_deref(), Some("main"));
        assert_eq!(s.subdir.as_deref(), Some("plugins/demo"));
        assert_eq!(
            s.raw_url("plugin.json"),
            "https://raw.githubusercontent.com/Owner/Repo/main/plugins/demo/plugin.json"
        );
        assert_eq!(s.archive_url(), "https://github.com/Owner/Repo/archive/main.zip");

        let s = GitHubSource::parse("owner/repo@dev").unwrap();
        assert_eq!(s.ref_.as_deref(), Some("dev"));

        assert!(GitHubSource::parse("").is_err());
        assert!(GitHubSource::parse("https://example.com/a/b").is_err());
        assert!(GitHubSource::parse("owner/repo/tree/main/../x").is_err());
    }

    #[test]
    fn parses_index_and_detects_invalid_entries() {
        let index = r#"{
          "version": 1,
          "plugins": [
            {"id": "demo.plugin", "name": "演示插件", "description": "desc", "author": "me", "repo": "owner/repo", "ref": "main", "subdir": "plugins/demo", "version": "1.2.0", "icon": "terminal"}
          ]
        }"#;
        let list = parse_index(index).unwrap();
        assert_eq!(list.len(), 1);
        let e = &list[0];
        assert_eq!(e.id, "demo.plugin");
        assert_eq!(e.source.owner, "owner");
        assert_eq!(e.source.ref_.as_deref(), Some("main"));
        assert_eq!(e.source.subdir.as_deref(), Some("plugins/demo"));
        assert_eq!(e.version.as_deref(), Some("1.2.0"));

        assert!(parse_index("{}").is_err());
        assert!(parse_index(r#"{"plugins":[{"repo":"owner/repo"},{"repo":"owner/repo"}]}"#).is_err());
    }

    #[test]
    fn parses_multi_plugin_collection_manifest() {
        let collection = parse_collection(
            r#"{
              "schemaVersion": 1,
              "plugins": [
                {"path": "plugins/demo", "name": "演示", "description": "demo"},
                {"path": "plugins/git/"}
              ]
            }"#,
        )
        .unwrap();
        assert_eq!(collection.plugins.len(), 2);
        assert_eq!(collection.plugins[0].path, "plugins/demo");
        assert_eq!(collection.plugins[0].name.as_deref(), Some("演示"));
        assert_eq!(collection.plugins[1].path, "plugins/git");
        assert_eq!(collection.plugins[1].name, None);

        assert!(parse_collection(r#"{"plugins":[]}"#).is_err());
        assert!(parse_collection(r#"{"schemaVersion":2,"plugins":[{"path":"a"}]}"#).is_err());
        assert!(parse_collection(r#"{"plugins":[{"path":"../escape"}]}"#).is_err());
        assert!(
            parse_collection(r#"{"plugins":[{"path":"a"},{"path":"a"}]}"#).is_err()
        );
        assert!(parse_collection(r#"{"plugins":[{"path":"/abs"}]}"#).unwrap_err().contains("path"));
    }

    #[test]
    fn parses_extended_index_fields_and_rejects_bad_metadata() {
        let index = r#"{
          "schemaVersion": 1,
          "plugins": [
            {
              "id": "demo.plugin",
              "name": "演示",
              "repo": "owner/repo",
              "subdir": "plugins/demo",
              "version": "1.2.0",
              "icon": "sparkle",
              "apiVersion": 1,
              "minAppVersion": "0.1.0",
              "locale": "ja-JP",
              "tags": ["演示", "工具", "演示"]
            }
          ]
        }"#;
        let entries = parse_index(index).unwrap();
        assert_eq!(entries[0].api_version, 1);
        assert_eq!(entries[0].min_app_version.as_deref(), Some("0.1.0"));
        assert_eq!(entries[0].locale.as_deref(), Some("ja-JP"));
        assert_eq!(entries[0].tags, vec!["演示", "工具"]);

        assert!(parse_index(r#"{"schemaVersion":2,"plugins":[]}"#).is_err());
        assert!(
            parse_index(r#"{"plugins":[{"id":"x","repo":"owner/repo","locale":"bad tag"}]}"#)
                .unwrap_err()
                .contains("locale")
        );
        assert!(
            parse_index(r#"{"plugins":[{"id":"core.fake","repo":"owner/repo"}]}"#)
                .unwrap_err()
                .contains("core.")
        );
        assert!(
            parse_index(r#"{"plugins":[{"id":"x","repo":"owner/repo","icon":"not-real"}]}"#)
                .unwrap_err()
                .contains("未知图标")
        );
        assert!(
            parse_index(r#"{"plugins":[{"id":"x","repo":"owner/repo","tags":"bad"}]}"#)
                .unwrap_err()
                .contains("tags")
        );
    }

    #[test]
    fn parses_github_topic_search_results_and_errors() {
        let fixture = r#"{
          "total_count": 2,
          "incomplete_results": false,
          "items": [
            {
              "full_name": "alice/appdock-tools",
              "description": "Tools",
              "default_branch": "main",
              "stargazers_count": 7,
              "updated_at": "2026-12-22T00:00:00Z",
              "html_url": "https://github.com/alice/appdock-tools"
            },
            {
              "full_name": "bob/demo",
              "description": null
            }
          ]
        }"#;
        let result = parse_plugin_search(fixture).unwrap();
        assert_eq!(result.total_count, 2);
        assert_eq!(result.repos.len(), 2);
        assert_eq!(result.repos[0].full_name, "alice/appdock-tools");
        assert_eq!(result.repos[0].stars, 7);
        assert_eq!(result.repos[0].default_branch, "main");
        assert_eq!(result.repos[1].description, "");
        assert_eq!(result.repos[1].html_url, "https://github.com/bob/demo");

        let rate_limited = r#"{"message":"API rate limit exceeded","documentation_url":"x"}"#;
        let err = parse_plugin_search(rate_limited).unwrap_err();
        assert!(err.contains("API rate limit exceeded"), "{err}");
        assert!(parse_plugin_search(r#"{"total_count":0}"#).is_err());
        assert!(parse_plugin_search(&r#"{"total_count":1,"items":[{"full_name":"bad name"}]}"#).is_err());
    }

    #[test]
    fn compares_versions() {
        assert!(version_newer("1.2.0", "1.1.9"));
        assert!(!version_newer("1.0.0", "1.0.0"));
        assert!(!version_newer("0.9.0", "1.0.0"));
        assert!(version_newer("v2.0", "1.9"));
    }

    #[test]
    fn parses_windows_system_proxy_server() {
        assert_eq!(
            parse_windows_proxy_server("127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            parse_windows_proxy_server("http=127.0.0.1:7890;https=127.0.0.1:7897").as_deref(),
            Some("http://127.0.0.1:7897")
        );
        assert_eq!(
            parse_windows_proxy_server("socks=127.0.0.1:1080").as_deref(),
            Some("socks5://127.0.0.1:1080")
        );
        assert_eq!(parse_windows_proxy_server(" https://127.0.0.1:7897/ ").as_deref(), Some("https://127.0.0.1:7897"));
        assert_eq!(parse_windows_proxy_server(""), None);
    }

    #[test]
    fn installs_local_plugin_by_copying_into_managed_dir() {
        let base = std::env::temp_dir().join(format!(
            "appdock-local-install-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let source = base.join("source");
        let plugins = base.join("plugins");
        std::fs::create_dir_all(&source).unwrap();
        let text = r#"{"id":"local.demo","name":"本地演示","version":"1.0.0","apiVersion":1,"entry":["node","main.js"],"widgets":[{"id":"main","title":"Main"}]}"#;
        let value: Value = serde_json::from_str(text).unwrap();
        let expected = crate::plugins::parse_manifest(&value, &source).unwrap();
        std::fs::write(source.join("plugin.json"), text).unwrap();
        std::fs::write(source.join("main.js"), "console.log('ok');").unwrap();

        let installed = install_local_plugin(&source, &plugins, Some(&expected)).unwrap();
        assert_eq!(installed.id, "local.demo");
        assert!(plugins.join("local.demo").join("plugin.json").is_file());
        assert!(plugins.join("local.demo").join("main.js").is_file());

        let mut wrong = expected.clone();
        wrong.version = "9.9.9".into();
        let err = install_local_plugin(&source, &plugins, Some(&wrong)).unwrap_err();
        assert!(err.contains("不一致"), "err={err}");

        let _ = std::fs::remove_dir_all(&base);
    }
}
