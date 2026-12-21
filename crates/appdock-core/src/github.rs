//! GitHub 插件发现与安装：解析仓库地址、读取官方索引、拉取 plugin.json、
//! 下载仓库 zip 并安全安装到本地插件目录。
//!
//! 网络请求使用系统自带 `curl.exe`（Windows 10/11 自带），解压使用 `tar.exe`，
//! 不额外引入 HTTP / TLS / ZIP 依赖。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::plugins::{PluginManifest, load_manifest_from_dir, parse_manifest};

pub const DEFAULT_INDEX_URL: &str =
    "https://raw.githubusercontent.com/EasyGame-Vac/appdock-plugins/main/index.json";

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
}

impl IndexEntry {
    pub fn repo_label(&self) -> String {
        self.source.repo_label()
    }
}

pub fn parse_index(text: &str) -> Result<Vec<IndexEntry>, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("插件索引不是合法 JSON：{e}"))?;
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
        let repo_text = item
            .get("repo")
            .and_then(Value::as_str)
            .or_else(|| item.get("repository").and_then(Value::as_str))
            .ok_or_else(|| format!("索引第 {pos} 项缺少 repo"))?;
        let mut source = GitHubSource::parse(repo_text)
            .map_err(|e| format!("索引第 {pos} 项 repo 无效：{e}"))?;
        if let Some(r) = item.get("ref").and_then(Value::as_str) {
            let r = r.trim();
            if !r.is_empty() {
                if !valid_ref(r) {
                    return Err(format!("索引第 {pos} 项 ref 不合法：{r}"));
                }
                source.ref_ = Some(r.to_string());
            }
        }
        if let Some(sub) = item.get("subdir").and_then(Value::as_str) {
            let sub = sub.trim().trim_matches('/');
            if !sub.is_empty() {
                if !valid_relative_path(sub) {
                    return Err(format!("索引第 {pos} 项 subdir 不合法：{sub}"));
                }
                source.subdir = Some(sub.to_string());
            }
        }
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let id = if id.is_empty() {
            format!("{}-{}", source.owner, source.repo)
        } else {
            id
        };
        if !seen.insert(id.clone()) {
            return Err(format!("索引中存在重复插件 id：{id}"));
        }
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
            icon: item
                .get("icon")
                .and_then(Value::as_str)
                .map(str::to_string),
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

pub fn fetch_index() -> Result<Vec<IndexEntry>, String> {
    let url = index_url();
    let text = fetch_text(&url, Duration::from_secs(20))?;
    parse_index(&text)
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
        if let Some(expected) = expected {
            if manifest.id != expected.id {
                return Err(format!(
                    "仓库中的插件 id 为 {}，与预期 {} 不一致",
                    manifest.id, expected.id
                ));
            }
            if !manifest.same_definition(expected) {
                return Err(format!(
                    "仓库中的 plugin.json 与确认预览不一致（预览 v{} / 入口 {}，实际 v{} / 入口 {}）；仓库可能已更新，请重新读取插件信息后再确认安装",
                    expected.version,
                    expected.entry.join(" "),
                    manifest.version,
                    manifest.entry.join(" ")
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
    fn compares_versions() {
        assert!(version_newer("1.2.0", "1.1.9"));
        assert!(!version_newer("1.0.0", "1.0.0"));
        assert!(!version_newer("0.9.0", "1.0.0"));
        assert!(version_newer("v2.0", "1.9"));
    }
}
