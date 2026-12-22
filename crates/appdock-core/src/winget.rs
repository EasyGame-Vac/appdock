//! 通过 winget 查询可用更新并执行升级。
//!
//! `winget upgrade --output-locale en-US` 输出固定列宽的表格；这里按显示宽度
//! （CJK 字符占 2 列）切分列，保证中文软件名不会错位。

use crate::data::AppItem;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// 升级执行结果：正常完成或被用户取消。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpgradeOutcome {
    Updated,
    Cancelled,
}

/// 传给后台升级线程的取消令牌：主线程调用 [`UpdateCancel::cancel`] 后，
/// 后台线程会终止当前 winget 进程树并返回 [`UpgradeOutcome::Cancelled`]。
#[derive(Clone, Default)]
pub struct UpdateCancel {
    cancelled: Arc<AtomicBool>,
    pid: Arc<Mutex<Option<u32>>>,
}

impl UpdateCancel {
    pub fn new() -> Self {
        Self::default()
    }

    /// 标记取消，并立即终止当前正在运行的 winget 进程树（若已启动）。
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let pid = self.pid.lock().ok().and_then(|slot| *slot);
        if let Some(pid) = pid {
            let _ = crate::actions::kill_process_tree(pid);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    #[cfg(windows)]
    fn set_pid(&self, pid: u32) {
        if let Ok(mut slot) = self.pid.lock() {
            *slot = Some(pid);
        }
    }

    #[cfg(windows)]
    fn clear_pid(&self) {
        if let Ok(mut slot) = self.pid.lock() {
            *slot = None;
        }
    }
}

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub winget_id: String,
    pub name: String,
    pub current: String,
    pub available: String,
    pub source: String,
    pub app_id: Option<String>,
    pub error: Option<String>,
}

impl UpdateInfo {
    /// 当前版本展示文案：winget 无法识别时显示“当前版本未知”。
    pub fn current_label(&self) -> String {
        let cur = self.current.trim();
        if cur.is_empty()
            || cur.eq_ignore_ascii_case("unknown")
            || cur.starts_with('<')
            || cur.starts_with('>')
        {
            "当前版本未知".into()
        } else {
            format!("v{cur}")
        }
    }

    pub fn available_label(&self) -> String {
        format!("v{}", self.available.trim())
    }
}

/// 查询本机可用更新（阻塞调用，调用方应放在后台线程）。
pub fn check_updates() -> Result<Vec<UpdateInfo>, String> {
    #[cfg(windows)]
    {
        imp::check_updates()
    }
    #[cfg(not(windows))]
    {
        Err("当前平台不支持 winget 更新检查".into())
    }
}

/// 通过 winget 升级指定包（精确匹配包 ID）。成功后返回 `Ok(())`。
pub fn upgrade(winget_id: &str) -> Result<(), String> {
    match upgrade_with_cancel(winget_id, &UpdateCancel::new())? {
        UpgradeOutcome::Updated => Ok(()),
        UpgradeOutcome::Cancelled => Err("更新已取消".into()),
    }
}

/// 可取消的 winget 升级：取消时终止 winget 进程树并返回 [`UpgradeOutcome::Cancelled`]。
pub fn upgrade_with_cancel(
    winget_id: &str,
    cancel: &UpdateCancel,
) -> Result<UpgradeOutcome, String> {
    #[cfg(windows)]
    {
        imp::upgrade(winget_id, cancel)
    }
    #[cfg(not(windows))]
    {
        let _ = (winget_id, cancel);
        Err("当前平台不支持 winget 更新".into())
    }
}

/// 把 winget 返回的名字匹配到本机软件条目上，供卡片/站台展示更新标记。
pub fn assign_app_ids(items: &[AppItem], updates: &mut [UpdateInfo]) {
    use std::collections::HashMap;

    let mut exact: HashMap<String, String> = HashMap::new();
    let mut base: HashMap<String, String> = HashMap::new();
    for item in items {
        let norm = normalize(&item.name);
        if !norm.is_empty() {
            exact.entry(norm).or_insert_with(|| item.id.clone());
        }
        let b = base_name(&item.name);
        if !b.is_empty() {
            base.entry(b).or_insert_with(|| item.id.clone());
        }
    }

    for u in updates.iter_mut() {
        let norm = normalize(&u.name);
        let mut found = exact.get(&norm).cloned();
        if found.is_none() {
            // winget 与 Store/开始菜单显示名偶尔不同：去掉 “Windows ” 前缀 / “ for Windows” 后缀再匹配
            for alias in display_aliases(&u.name) {
                if let Some(id) = exact.get(&alias) {
                    found = Some(id.clone());
                    break;
                }
            }
        }
        if found.is_none() {
            let b = base_name(&u.name);
            if b.chars().count() >= 3 {
                found = base.get(&b).cloned();
            }
        }
        // winget 会把超过列宽的软件名截断（不显示省略号）：按前缀再尝试匹配。
        if found.is_none() && display_width(&u.name) >= 60 && norm.chars().count() >= 6 {
            found = items
                .iter()
                .find(|it| {
                    let n = normalize(&it.name);
                    n.len() > norm.len() && n.starts_with(&norm)
                })
                .map(|it| it.id.clone());
        }
        u.app_id = found;
    }
}

fn display_aliases(name: &str) -> Vec<String> {
    let trimmed = name.trim();
    let lower = trimmed.to_lowercase();
    let mut out = Vec::new();
    if let Some(rest) = lower.strip_prefix("windows ") {
        if !rest.trim().is_empty() {
            out.push(normalize(rest));
        }
    }
    if let Some(rest) = lower.strip_suffix(" for windows") {
        if !rest.trim().is_empty() {
            out.push(normalize(rest));
        }
    }
    out
}

fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// 去掉末尾的版本号 token（如 `1.6.1`、`12.3.2`），用于名称模糊匹配。
fn base_name(name: &str) -> String {
    let trimmed = name.trim();
    let mut parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() > 1 {
        let last = parts[parts.len() - 1];
        let version_like = last.chars().next().is_some_and(|c| c.is_ascii_digit())
            && last.chars().any(|c| c.is_ascii_digit())
            && last
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        if version_like {
            parts.pop();
        }
    }
    normalize(&parts.join(" "))
}

fn char_width(c: char) -> usize {
    use unicode_width::UnicodeWidthChar;
    c.width().unwrap_or(0)
}

fn display_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Output, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const MAX_CAPTURE: usize = 512 * 1024;

    fn capture_pipe<R: Read + Send + 'static>(mut pipe: R) -> mpsc::Receiver<Vec<u8>> {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                match pipe.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if bytes.len() < MAX_CAPTURE {
                            let take = n.min(MAX_CAPTURE - bytes.len());
                            bytes.extend_from_slice(&buf[..take]);
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let _ = tx.send(bytes);
        });
        rx
    }

    fn collect(rx: &mpsc::Receiver<Vec<u8>>) -> Vec<u8> {
        rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default()
    }

    fn run_winget(args: &[&str]) -> Result<Output, String> {
        Command::new("winget.exe")
            .args(args)
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("无法调用 winget：{e}"))
    }

    pub fn check_updates() -> Result<Vec<UpdateInfo>, String> {
        let output = run_winget(&[
            "upgrade",
            "--include-unknown",
            "--disable-interactivity",
            "--output-locale",
            "en-US",
            "--accept-source-agreements",
        ])?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let combined = if stderr.trim().is_empty() {
            stdout.to_string()
        } else {
            format!("{stdout}\n{stderr}")
        };
        parse_upgrade_output(&combined, output.status.success())
    }

    pub fn upgrade(winget_id: &str, cancel: &UpdateCancel) -> Result<UpgradeOutcome, String> {
        if cancel.is_cancelled() {
            return Ok(UpgradeOutcome::Cancelled);
        }
        let mut cmd = Command::new("winget.exe");
        cmd.args([
            "upgrade",
            "--id",
            winget_id,
            "--exact",
            "--include-unknown",
            "--accept-package-agreements",
            "--accept-source-agreements",
            "--disable-interactivity",
            "--output-locale",
            "en-US",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd.spawn().map_err(|e| format!("无法调用 winget：{e}"))?;
        cancel.set_pid(child.id());
        let out_rx = child.stdout.take().map(capture_pipe);
        let err_rx = child.stderr.take().map(capture_pipe);
        let started = Instant::now();
        let status = loop {
            if cancel.is_cancelled() {
                let _ = crate::actions::kill_process_tree(child.id());
                let _ = child.kill();
                let _ = child.wait();
                cancel.clear_pid();
                return Ok(UpgradeOutcome::Cancelled);
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    if started.elapsed() > Duration::from_secs(30 * 60) {
                        let _ = crate::actions::kill_process_tree(child.id());
                        let _ = child.kill();
                        let _ = child.wait();
                        cancel.clear_pid();
                        return Err("winget 更新超时（30 分钟）".into());
                    }
                    thread::sleep(Duration::from_millis(40));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    cancel.clear_pid();
                    return Err(format!("等待 winget 结束失败：{e}"));
                }
            }
        };
        cancel.clear_pid();
        let stdout = out_rx.map(|rx| collect(&rx)).unwrap_or_default();
        let stderr = err_rx.map(|rx| collect(&rx)).unwrap_or_default();
        let stdout = String::from_utf8_lossy(&stdout);
        let stderr = String::from_utf8_lossy(&stderr);
        let combined = format!("{stdout}\n{stderr}");
        let lower = combined.to_lowercase();
        let not_applicable = lower.contains("no applicable upgrade found")
            || lower.contains("no installed package found matching input criteria")
            || lower.contains("no newer package versions are available");
        if status.success() && !not_applicable {
            return Ok(UpgradeOutcome::Updated);
        }
        let detail = compact_error(&combined);
        if detail.is_empty() {
            Err(format!(
                "winget 退出码 {}",
                status.code().unwrap_or(-1)
            ))
        } else {
            Err(detail)
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn check_updates() -> Result<Vec<UpdateInfo>, String> {
        Err("当前平台不支持 winget 更新检查".into())
    }

    pub fn upgrade(_winget_id: &str, _cancel: &UpdateCancel) -> Result<UpgradeOutcome, String> {
        Err("当前平台不支持 winget 更新".into())
    }
}

/// 解析 `winget upgrade --output-locale en-US` 的表格输出。
fn parse_upgrade_output(text: &str, success: bool) -> Result<Vec<UpdateInfo>, String> {
    let lines = clean_lines(text);
    let header_idx = lines.iter().position(|l| header_columns(l).is_some());
    let Some(header_idx) = header_idx else {
        let lower = text.to_lowercase();
        let no_updates = lower.contains("no installed package found matching input criteria")
            || lower.contains("no applicable update found")
            || lower.contains("no upgrades available")
            || lower.contains("no newer package versions are available");
        if no_updates {
            return Ok(Vec::new());
        }
        let detail = compact_error(text);
        return Err(if detail.is_empty() {
            if success {
                "winget 没有返回可识别的更新列表".into()
            } else {
                "winget 执行失败".into()
            }
        } else {
            detail
        });
    };
    let cols = header_columns(&lines[header_idx]).unwrap_or_default();
    let mut rows = Vec::new();
    for line in &lines[header_idx + 1..] {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if is_separator(trimmed) {
            continue;
        }
        let name = slice_cells(line, cols[0], cols[1]);
        let id = slice_cells(line, cols[1], cols[2]);
        let current = slice_cells(line, cols[2], cols[3]);
        let available = slice_cells(line, cols[3], cols[4]);
        let source = slice_cells(line, cols[4], usize::MAX);
        let id_clean = id.trim();
        if id_clean.is_empty()
            || id_clean.contains(char::is_whitespace)
            || !(id_clean.contains('.') || id_clean.contains('\\'))
        {
            // 表尾提示（如 "49 upgrades available."）或空行
            if trimmed.to_lowercase().contains("upgrade") {
                break;
            }
            continue;
        }
        let name_clean = name.trim();
        if name_clean.is_empty() || available.trim().is_empty() {
            continue;
        }
        rows.push(UpdateInfo {
            winget_id: id_clean.to_string(),
            name: name_clean.to_string(),
            current: current.trim().to_string(),
            available: available.trim().to_string(),
            source: source.trim().to_string(),
            app_id: None,
            error: None,
        });
    }
    Ok(rows)
}

/// 去掉 ANSI 转义、退格与 `\r` 进度覆盖，按行返回非空内容。
fn clean_lines(text: &str) -> Vec<String> {
    let mut cleaned = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => {
                if let Some(&next) = chars.peek() {
                    if next == '[' {
                        chars.next();
                        for n in chars.by_ref() {
                            if ('@'..='~').contains(&n) {
                                break;
                            }
                        }
                    } else if next == ']' {
                        chars.next();
                        for n in chars.by_ref() {
                            if n == '\u{7}' || n == '\u{1b}' {
                                break;
                            }
                        }
                    }
                }
            }
            '\u{8}' => {
                cleaned.pop();
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                cleaned.push('\n');
            }
            _ => cleaned.push(c),
        }
    }
    let cleaned = cleaned.trim_start_matches('\u{feff}');
    cleaned
        .split('\n')
        .map(|l| l.trim_end_matches(|c: char| c == ' ' || c == '\t'))
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.to_string())
        .collect()
}

fn is_separator(trimmed: &str) -> bool {
    trimmed.chars().all(|c| c == '-' || c == '=' || c == ' ') && trimmed.contains('-')
}

/// 在表头行里找到五列的起始显示列。
fn header_columns(header: &str) -> Option<[usize; 5]> {
    let mut starts = Vec::new();
    let mut in_token = false;
    let mut cell = 0usize;
    for ch in header.chars() {
        if ch.is_whitespace() {
            in_token = false;
        } else if !in_token {
            starts.push(cell);
            in_token = true;
        }
        cell += char_width(ch);
    }
    if starts.len() != 5 {
        return None;
    }
    let lower = header.to_ascii_lowercase();
    let ok = ["name", "id", "version", "available", "source"]
        .iter()
        .all(|w| lower.contains(w));
    if !ok {
        return None;
    }
    Some([starts[0], starts[1], starts[2], starts[3], starts[4]])
}

/// 按显示列范围切片（`end` 不含）；CJK 字符占 2 列。
fn slice_cells(line: &str, start: usize, end: usize) -> String {
    let mut out = String::new();
    let mut cell = 0usize;
    for ch in line.chars() {
        let w = char_width(ch);
        if w == 0 {
            if cell > start && cell < end {
                out.push(ch);
            }
            continue;
        }
        if cell >= end {
            break;
        }
        if cell >= start && cell + w <= end {
            out.push(ch);
        }
        cell += w;
    }
    out
}

fn compact_error(text: &str) -> String {
    let lines = clean_lines(text);
    let interesting: Vec<&str> = lines
        .iter()
        .map(|l| l.trim())
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with('-')
                && !l.starts_with("Windows Package Manager")
                && !l.starts_with('©')
                && !l.starts_with("Copyright")
        })
        .collect();
    let joined = interesting
        .iter()
        .rev()
        .take(3)
        .rev()
        .copied()
        .collect::<Vec<_>>()
        .join(" / ");
    joined.chars().take(240).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{AppItem, AppSource};

    fn pad(cell: &str, width: usize) -> String {
        let w = display_width(cell);
        format!("{cell}{}", " ".repeat(width.saturating_sub(w)))
    }

    fn table_line(cells: [&str; 5]) -> String {
        format!(
            "{}{}{}{}{}",
            pad(cells[0], 67),
            pad(cells[1], 38),
            pad(cells[2], 15),
            pad(cells[3], 21),
            cells[4]
        )
    }

    #[test]
    fn parses_table_with_cjk_names_and_footer() {
        let header = table_line(["Name", "Id", "Version", "Available", "Source"]);
        let sep = "-".repeat(147);
        let text = [
            header.as_str(),
            sep.as_str(),
            &table_line(["Bandizip", "Bandisoft.Bandizip", "7.36", "8.02", "winget"]),
            &table_line(["微信", "Tencent.WeChat", "3.9.12.51", "3.9.12.57", "winget"]),
            &table_line([
                "MySQL Workbench 8.0 CE",
                "Oracle.MySQLWorkbench",
                "< 26.10.0.1",
                "26.10.0.1",
                "winget",
            ]),
            "",
            "3 upgrades available.",
        ]
        .join("\r\n");
        let rows = parse_upgrade_output(&text, true).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].winget_id, "Bandisoft.Bandizip");
        assert_eq!(rows[0].name, "Bandizip");
        assert_eq!(rows[0].available, "8.02");
        assert_eq!(rows[1].name, "微信");
        assert_eq!(rows[1].winget_id, "Tencent.WeChat");
        assert_eq!(rows[1].current, "3.9.12.51");
        assert_eq!(rows[2].current, "< 26.10.0.1");
        assert_eq!(rows[2].source, "winget");
    }

    #[test]
    fn no_updates_output_is_empty_ok() {
        let rows = parse_upgrade_output(
            "No installed package found matching input criteria.\r\n",
            false,
        )
        .unwrap();
        assert!(rows.is_empty());
        let rows = parse_upgrade_output("No applicable update found.", false).unwrap();
        assert!(rows.is_empty());
    }

    #[test]
    fn error_output_is_reported() {
        let err = parse_upgrade_output(
            "Windows Package Manager v1.30.320\nFailed when searching source; results will not be included: msstore\n",
            false,
        )
        .unwrap_err();
        assert!(err.contains("Failed when searching source"), "{err}");
    }

    #[test]
    fn matches_updates_to_installed_apps() {
        let mut a = AppItem::new_base("reg-1".into(), "Bandizip".into(), AppSource::Registry);
        a.publisher = "Bandisoft".into();
        let mut b = AppItem::new_base("reg-2".into(), "微信".into(), AppSource::Registry);
        b.publisher = "Tencent".into();
        let items = vec![a, b];
        let mut updates = vec![
            UpdateInfo {
                winget_id: "Bandisoft.Bandizip".into(),
                name: "Bandizip".into(),
                current: "7.36".into(),
                available: "8.02".into(),
                source: "winget".into(),
                app_id: None,
                error: None,
            },
            UpdateInfo {
                winget_id: "Tencent.WeChat".into(),
                name: "微信".into(),
                current: "3.9.12.51".into(),
                available: "3.9.12.57".into(),
                source: "winget".into(),
                app_id: None,
                error: None,
            },
            UpdateInfo {
                winget_id: "Some.Unmatched".into(),
                name: "Not Installed App".into(),
                current: "1.0".into(),
                available: "2.0".into(),
                source: "winget".into(),
                app_id: None,
                error: None,
            },
        ];
        assign_app_ids(&items, &mut updates);
        assert_eq!(updates[0].app_id.as_deref(), Some("reg-1"));
        assert_eq!(updates[1].app_id.as_deref(), Some("reg-2"));
        assert!(updates[2].app_id.is_none());
        assert_eq!(updates[1].available_label(), "v3.9.12.57");
    }

    #[test]
    fn display_name_aliases_match_store_apps() {
        let items = vec![
            AppItem::new_base("outlook".into(), "Outlook".into(), AppSource::StoreApp),
            AppItem::new_base("terminal".into(), "终端".into(), AppSource::StoreApp),
        ];
        let mut updates = vec![
            UpdateInfo {
                winget_id: "Microsoft.Outlook".into(),
                name: "Outlook for Windows".into(),
                current: "1.0".into(),
                available: "2.0".into(),
                source: "winget".into(),
                app_id: None,
                error: None,
            },
            UpdateInfo {
                winget_id: "Microsoft.WindowsTerminal".into(),
                name: "Windows 终端".into(),
                current: "1.0".into(),
                available: "2.0".into(),
                source: "winget".into(),
                app_id: None,
                error: None,
            },
        ];
        assign_app_ids(&items, &mut updates);
        assert_eq!(updates[0].app_id.as_deref(), Some("outlook"));
        assert_eq!(updates[1].app_id.as_deref(), Some("terminal"));
    }

    #[test]
    fn version_suffix_base_name_matches() {
        let a = AppItem::new_base(
            "reg-3".into(),
            "Another Redis Desktop Manager 1.6.1".into(),
            AppSource::Registry,
        );
        let items = vec![a];
        let mut updates = vec![UpdateInfo {
            winget_id: "qishibo.AnotherRedisDesktopManager".into(),
            name: "Another Redis Desktop Manager 1.6.1".into(),
            current: "1.6.1".into(),
            available: "1.7.6".into(),
            source: "winget".into(),
            app_id: None,
            error: None,
        }];
        assign_app_ids(&items, &mut updates);
        assert_eq!(updates[0].app_id.as_deref(), Some("reg-3"));
    }
}
