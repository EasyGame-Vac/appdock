//! 运行中软件检测：把系统进程列表匹配回已安装软件条目。
//!
//! 匹配优先级（每个进程最多归属一个软件，避免同一套件下的多个组件同时亮「运行中」）：
//! 1. 启动 exe 精确路径；
//! 2. Store / UWP 的 `WindowsApps\<PackageName>_` 包目录；
//! 3. 安装目录前缀（最长的应用专属目录优先）；
//! 4. 唯一的启动 exe 文件名兜底（处理拿不到完整路径或快捷方式指向包装启动器的情况）。

use std::collections::HashMap;
use std::path::Path;

use appdock_procs::{ProcessInfo, list_processes};

use crate::data::{AppItem, Launch};

/// 轮询周期（秒）：后台枚举进程并更新「运行中」状态。
pub const RUNNING_POLL_SECS: f64 = 1.5;

/// 系统进程 / 通用宿主文件名，不参与按文件名兜底匹配。
const GENERIC_BASENAMES: &[&str] = &[
    "explorer.exe",
    "cmd.exe",
    "conhost.exe",
    "svchost.exe",
    "rundll32.exe",
    "dllhost.exe",
    "powershell.exe",
    "pwsh.exe",
    "wscript.exe",
    "cscript.exe",
    "msiexec.exe",
    "setup.exe",
    "install.exe",
    "update.exe",
    "updater.exe",
    "uninstall.exe",
    "unins000.exe",
    "launcher.exe",
    "launch.exe",
    "start.exe",
    "helper.exe",
    "service.exe",
    "server.exe",
    "client.exe",
    "crashpad_handler.exe",
    "crashreporter.exe",
    "werfault.exe",
    "taskhostw.exe",
    "sihost.exe",
    "ctfmon.exe",
    "searchhost.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "applicationframehost.exe",
    "runtimebroker.exe",
    "dwm.exe",
    "taskmgr.exe",
];

#[derive(Default)]
pub struct RunningMatcher {
    exact: HashMap<String, String>,
    packages: Vec<(String, String)>,
    dirs: Vec<(String, String)>,
    /// 文件名 -> 唯一对应的 app id；多个软件共用同名 exe 时不参与兜底。
    basenames: HashMap<String, String>,
}

impl RunningMatcher {
    pub fn build(items: &[AppItem]) -> Self {
        // 同一个 exe / 目录被多个软件条目声明时标记为歧义并丢弃，避免把 A 的进程算到 B 上。
        let mut exact_claims: HashMap<String, Vec<(String, bool)>> = HashMap::new();
        let mut packages: HashMap<String, String> = HashMap::new();
        let mut dir_claims: HashMap<String, Option<String>> = HashMap::new();
        let mut basename_ids: HashMap<String, Option<String>> = HashMap::new();

        for app in items {
            let mut exe_parent: Option<String> = None;
            match &app.launch {
                Some(Launch::Exe { path, .. }) => {
                    let norm = norm_exe_path(path);
                    if !norm.is_empty() && !is_windows_system_path(&norm) {
                        let dir = norm_dir(&app.install_dir);
                        let dir_specific =
                            is_app_specific_dir(&dir) && norm.starts_with(&format!("{dir}\\"));
                        exact_claims
                            .entry(norm.clone())
                            .or_default()
                            .push((app.id.clone(), dir_specific));
                        exe_parent = Path::new(&norm)
                            .parent()
                            .map(|p| p.to_string_lossy().replace('/', "\\"));
                        if let Some(base) = Path::new(&norm).file_name() {
                            let base = base.to_string_lossy().to_lowercase();
                            if !GENERIC_BASENAMES.contains(&base.as_str()) && base.len() >= 5 {
                                match basename_ids.get_mut(&base) {
                                    Some(existing) => *existing = None,
                                    None => {
                                        basename_ids.insert(base, Some(app.id.clone()));
                                    }
                                }
                            }
                        }
                    }
                }
                Some(Launch::ShellApp { app_id }) => {
                    let family = app_id.split('!').next().unwrap_or(app_id);
                    let identity = family.split('_').next().unwrap_or(family).to_lowercase();
                    if identity.len() >= 3 {
                        let prefix = format!("\\windowsapps\\{identity}_");
                        packages
                            .entry(prefix)
                            .and_modify(|existing| {
                                if *existing != app.id {
                                    existing.clear();
                                }
                            })
                            .or_insert_with(|| app.id.clone());
                    }
                }
                None => {}
            }

            let mut dir = norm_dir(&app.install_dir);
            if !is_app_specific_dir(&dir) {
                dir = exe_parent
                    .map(|p| norm_dir(&p))
                    .filter(|p| is_app_specific_dir(p))
                    .unwrap_or_default();
            }
            if !dir.is_empty() {
                let prefix = format!("{dir}\\");
                dir_claims
                    .entry(prefix)
                    .and_modify(|existing| {
                        if existing.as_deref() != Some(app.id.as_str()) {
                            *existing = None;
                        }
                    })
                    .or_insert_with(|| Some(app.id.clone()));
            }
        }

        let mut exact: HashMap<String, String> = HashMap::new();
        for (path, claims) in exact_claims {
            let mut unique: Vec<(String, bool)> = Vec::new();
            for claim in claims {
                if !unique.iter().any(|(id, _)| *id == claim.0) {
                    unique.push(claim);
                }
            }
            if unique.len() == 1 {
                exact.insert(path, unique[0].0.clone());
            } else if let Some((id, _)) = unique.iter().find(|(_, dir_match)| *dir_match) {
                exact.insert(path, id.clone());
            }
        }

        let mut dirs: Vec<(String, String)> = dir_claims
            .into_iter()
            .filter_map(|(prefix, id)| id.map(|id| (prefix, id)))
            .collect();
        dirs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        let mut packages: Vec<(String, String)> = packages
            .into_iter()
            .filter(|(_, id)| !id.is_empty())
            .collect();
        packages.sort_by(|a, b| b.0.len().cmp(&a.0.len()));

        let basenames: HashMap<String, String> = basename_ids
            .into_iter()
            .filter_map(|(name, id)| id.map(|id| (name, id)))
            .collect();

        Self {
            exact,
            packages,
            dirs,
            basenames,
        }
    }

    /// 返回 app_id -> 运行中的 PID 列表（每个进程只归属一个软件）。
    pub fn match_processes(&self, processes: &[ProcessInfo]) -> HashMap<String, Vec<u32>> {
        let mut out: HashMap<String, Vec<u32>> = HashMap::new();
        for proc in processes {
            if proc.pid == 0 || proc.pid == 4 {
                continue;
            }
            let mut matched: Option<&str> = None;
            if let Some(path) = &proc.path {
                let norm = norm_exe_path(path);
                if !norm.is_empty() {
                    if !is_windows_system_path(&norm)
                        && let Some(id) = self.exact.get(&norm)
                    {
                        matched = Some(id.as_str());
                    }
                    if matched.is_none() {
                        let lower = norm.to_lowercase();
                        if !lower.starts_with("c:\\windows\\systemapps\\")
                            && !lower.starts_with("c:\\windows\\system32\\")
                            && !lower.starts_with("c:\\windows\\syswow64\\")
                            && let Some((_, id)) = self
                                .packages
                                .iter()
                                .find(|(prefix, _)| lower.contains(prefix))
                        {
                            matched = Some(id.as_str());
                        }
                    }
                    if matched.is_none()
                        && !is_windows_system_path(&norm)
                        && let Some((_, id)) = self
                            .dirs
                            .iter()
                            .find(|(prefix, _)| norm.starts_with(prefix.as_str()))
                    {
                        matched = Some(id.as_str());
                    }
                    if matched.is_none()
                        && let Some(base) = Path::new(&norm).file_name()
                    {
                        let base = base.to_string_lossy().to_lowercase();
                        if let Some(id) = self.basenames.get(&base) {
                            matched = Some(id.as_str());
                        }
                    }
                }
            } else if let Some(id) = self.basenames.get(&proc.name.to_lowercase()) {
                matched = Some(id.as_str());
            }
            if let Some(id) = matched {
                out.entry(id.to_string()).or_default().push(proc.pid);
            }
        }
        for pids in out.values_mut() {
            pids.sort_unstable();
            pids.dedup();
        }
        out
    }
}

/// 枚举本机进程并返回 app_id -> PIDs（供后台线程调用）。
pub fn scan_running(matcher: &RunningMatcher) -> HashMap<String, Vec<u32>> {
    let processes = list_processes();
    matcher.match_processes(&processes)
}

fn norm_exe_path(path: &str) -> String {
    path.trim()
        .trim_matches('"')
        .replace('/', "\\")
        .trim()
        .to_lowercase()
}

fn norm_dir(dir: &str) -> String {
    let mut s = dir
        .trim()
        .trim_matches('"')
        .replace('/', "\\")
        .to_lowercase();
    while s.ends_with('\\') {
        s.pop();
    }
    s
}

fn is_windows_system_path(lower: &str) -> bool {
    lower.starts_with("c:\\windows\\") || lower == "c:\\windows"
}

/// 判断目录是否足够「应用专属」，避免用 Program Files / Windows / 用户根目录做前缀匹配。
fn is_app_specific_dir(dir: &str) -> bool {
    if dir.len() < 8 || dir.contains('%') {
        return false;
    }
    let bytes = dir.as_bytes();
    if bytes.len() < 3 || bytes[1] != b':' || bytes[2] != b'\\' {
        return false;
    }
    let rest = &dir[3..];
    let parts: Vec<&str> = rest.split('\\').filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 {
        return false;
    }
    const BLOCKED: &[&str] = &[
        "c:\\windows",
        "c:\\windows\\system32",
        "c:\\windows\\syswow64",
        "c:\\windows\\systemapps",
        "c:\\windows\\servicing",
        "c:\\windows\\winsxs",
        "c:\\windows\\microsoft.net",
        "c:\\program files",
        "c:\\program files (x86)",
        "c:\\program files\\common files",
        "c:\\program files (x86)\\common files",
        "c:\\programdata",
        "c:\\users",
        "c:\\users\\administrator",
        "c:\\users\\administrator\\appdata",
        "c:\\users\\administrator\\appdata\\local",
        "c:\\users\\administrator\\appdata\\roaming",
        "c:\\users\\administrator\\appdata\\local\\programs",
        "c:\\users\\administrator\\appdata\\local\\temp",
        "c:\\users\\administrator\\appdata\\local\\packages",
    ];
    if BLOCKED.contains(&dir) {
        return false;
    }
    let p0 = parts[0];
    if p0 == "windows" {
        return false;
    }
    if p0 == "users" {
        // 需要至少 users\<name>\<appdir>；AppData 下还需要更深的目录
        if parts.len() < 4 {
            return false;
        }
        if parts[2] == "appdata" {
            if parts.len() == 5 && (parts[3] == "local" || parts[3] == "roaming") {
                // users\<name>\appdata\<local|roaming>\<dir> 是合法的应用目录
                return true;
            }
            if parts[3] == "local" || parts[3] == "roaming" {
                if parts.len() < 5 {
                    return false;
                }
                if parts.len() == 5 && parts[4] == "programs" {
                    return false;
                }
            }
        }
    }
    if p0 == "programdata" && parts.len() == 2 && parts[1] == "microsoft" {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::AppSource;

    fn app(id: &str, name: &str, launch: Option<Launch>, install_dir: &str) -> AppItem {
        let mut a = AppItem::new_base(id.into(), name.into(), AppSource::Registry);
        a.launch = launch;
        a.install_dir = install_dir.into();
        a
    }

    fn proc_info(pid: u32, path: &str) -> ProcessInfo {
        let name = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        ProcessInfo {
            pid,
            name,
            path: Some(path.into()),
        }
    }

    #[test]
    fn matches_exact_dir_package_and_basename() {
        let items = vec![
            app(
                "app-a",
                "Alpha",
                Some(Launch::Exe {
                    path: r"D:\Apps\Alpha\Alpha.exe".into(),
                    args: String::new(),
                }),
                r"D:\Apps\Alpha",
            ),
            app("app-b", "Beta", None, r"E:\Games\Beta"),
            app(
                "store-c",
                "Calculator",
                Some(Launch::ShellApp {
                    app_id: "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into(),
                }),
                "",
            ),
            app(
                "app-d",
                "Delta",
                Some(Launch::Exe {
                    path: r"C:\Program Files\Vendor\Delta.exe".into(),
                    args: String::new(),
                }),
                "",
            ),
        ];
        let matcher = RunningMatcher::build(&items);
        let procs = vec![
            proc_info(101, r"d:\apps\alpha\alpha.exe"),
            proc_info(102, r"e:\games\beta\sub\helper.exe"),
            proc_info(
                103,
                r"C:\Program Files\WindowsApps\Microsoft.WindowsCalculator_11.0_x64__8wekyb3d8bbwe\CalculatorApp.exe",
            ),
            // 完整路径拿不到，只能靠唯一文件名兜底
            ProcessInfo {
                pid: 104,
                name: "Delta.exe".into(),
                path: None,
            },
            // 系统进程不匹配
            proc_info(105, r"C:\Windows\System32\notepad.exe"),
        ];
        let running = matcher.match_processes(&procs);
        assert_eq!(running.get("app-a"), Some(&vec![101]));
        assert_eq!(running.get("app-b"), Some(&vec![102]));
        assert_eq!(running.get("store-c"), Some(&vec![103]));
        assert_eq!(running.get("app-d"), Some(&vec![104]));
        assert_eq!(running.len(), 4);
    }

    #[test]
    fn ambiguous_shared_exe_or_dir_is_not_attributed() {
        let items = vec![
            app(
                "a",
                "Alpha",
                Some(Launch::Exe {
                    path: r"F:\Vendor\shared.exe".into(),
                    args: String::new(),
                }),
                "",
            ),
            app(
                "b",
                "Beta",
                Some(Launch::Exe {
                    path: r"F:\Vendor\shared.exe".into(),
                    args: String::new(),
                }),
                "",
            ),
            app("c", "Gamma", None, r"D:\Suite"),
            app("d", "Delta", None, r"D:\Suite"),
        ];
        let matcher = RunningMatcher::build(&items);
        let procs = vec![
            proc_info(20, r"F:\Vendor\shared.exe"),
            proc_info(21, r"D:\Suite\helper.exe"),
        ];
        assert!(matcher.match_processes(&procs).is_empty());
    }

    #[test]
    fn system_and_shared_dirs_do_not_cause_false_positives() {
        let items = vec![
            app(
                "cmd",
                "Command Prompt",
                Some(Launch::Exe {
                    path: r"C:\Windows\System32\cmd.exe".into(),
                    args: String::new(),
                }),
                r"C:\Windows\System32",
            ),
            app("ps", "Shared Program", None, r"C:\Program Files"),
            app(
                "common",
                "Common Files Tool",
                None,
                r"C:\Program Files\Common Files",
            ),
            app(
                "tool-1",
                "Tool One",
                Some(Launch::Exe {
                    path: r"D:\Tools\run.exe".into(),
                    args: String::new(),
                }),
                r"D:\Tools",
            ),
            app(
                "tool-2",
                "Tool Two",
                Some(Launch::Exe {
                    path: r"E:\Other\run.exe".into(),
                    args: String::new(),
                }),
                r"E:\Other",
            ),
        ];
        assert!(!is_app_specific_dir(r"c:\windows\system32"));
        assert!(!is_app_specific_dir(r"c:\program files"));
        assert!(!is_app_specific_dir(r"c:\program files\common files"));
        assert!(!is_app_specific_dir(r"c:\users"));
        assert!(!is_app_specific_dir(
            r"c:\users\administrator\appdata\local"
        ));
        assert!(is_app_specific_dir(r"c:\program files\7-zip"));
        assert!(is_app_specific_dir(
            r"c:\users\administrator\appdata\local\programs\antigravity ide"
        ));
        let matcher = RunningMatcher::build(&items);
        let procs = vec![
            proc_info(10, r"C:\Windows\System32\cmd.exe"),
            proc_info(11, r"C:\Program Files\Shared\app.exe"),
            proc_info(12, r"C:\Windows\explorer.exe"),
            // 同名 exe 不再做兜底匹配
            proc_info(13, r"F:\Unknown\run.exe"),
        ];
        let running = matcher.match_processes(&procs);
        assert!(running.is_empty(), "unexpected matches: {running:?}");
    }
}
