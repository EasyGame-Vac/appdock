//! devctl（本地多项目启动管理）接入：后台调用 `devctl ... --json`，解析项目状态、
//! 启动/停止/重启结果与日志尾部。所有子进程都在工作线程执行，UI 线程只收发消息。

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use rune::Waker;
use serde_json::Value;

/// 控制台可见时自动刷新 `devctl list` 的间隔（秒）；出错且列表为空时放慢重试。
pub const DEVCTL_REFRESH_SECS: f64 = 6.0;
pub const DEVCTL_RETRY_SECS: f64 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevctlOp {
    Start,
    Stop,
    Restart,
}

impl DevctlOp {
    pub fn label(self) -> &'static str {
        match self {
            DevctlOp::Start => "启动",
            DevctlOp::Stop => "停止",
            DevctlOp::Restart => "重启",
        }
    }

    pub fn progress(self) -> &'static str {
        match self {
            DevctlOp::Start => "启动中…",
            DevctlOp::Stop => "停止中…",
            DevctlOp::Restart => "重启中…",
        }
    }

    fn command(self) -> &'static str {
        match self {
            DevctlOp::Start => "start",
            DevctlOp::Stop => "stop",
            DevctlOp::Restart => "restart",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevProject {
    pub name: String,
    pub dir: String,
    pub cmd: String,
    pub port: Option<u16>,
    pub url: Option<String>,
    pub status: String,
    pub managed: bool,
    pub ready: Option<bool>,
    pub pid: Option<u32>,
    pub uptime_ms: Option<u64>,
    pub restarts: Option<u32>,
    pub log_out: Option<String>,
    pub log_err: Option<String>,
}

impl DevProject {
    pub fn is_online(&self) -> bool {
        self.status == "online"
    }
}

#[derive(Clone, Debug)]
pub struct DevLogsView {
    pub name: String,
    pub loading: bool,
    pub out: Vec<String>,
    pub err: Vec<String>,
    pub error: Option<String>,
}

enum WorkerMsg {
    List(Result<Vec<DevProject>, String>),
    Action {
        name: String,
        op: DevctlOp,
        result: Result<String, String>,
    },
    Logs {
        name: String,
        result: Result<(Vec<String>, Vec<String>), String>,
    },
}

pub struct DevctlState {
    pub projects: Vec<DevProject>,
    pub loaded: bool,
    pub loading: bool,
    pub error: Option<String>,
    /// 最近一次启动/停止/重启失败原因（在本地项目组件内联展示）。
    pub action_error: Option<String>,
    /// 项目名 -> 正在进行的操作（启动/停止/重启）。
    pub pending: HashMap<String, DevctlOp>,
    pub logs: Option<DevLogsView>,
    force_refresh: bool,
    last_attempt: Option<f64>,
    tx: Sender<WorkerMsg>,
    rx: Receiver<WorkerMsg>,
    waker: Option<Waker>,
}

impl Default for DevctlState {
    fn default() -> Self {
        Self::new()
    }
}

impl DevctlState {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self {
            projects: Vec::new(),
            loaded: false,
            loading: false,
            error: None,
            action_error: None,
            pending: HashMap::new(),
            logs: None,
            force_refresh: false,
            last_attempt: None,
            tx,
            rx,
            waker: None,
        }
    }

    pub fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    /* ---------------- 与后台线程通信 ---------------- */

    pub fn refresh(&mut self, now: f64) {
        if self.loading {
            self.force_refresh = true;
            return;
        }
        self.start_list(now);
    }

    fn start_list(&mut self, now: f64) {
        self.loading = true;
        self.force_refresh = false;
        self.last_attempt = Some(now);
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = run_list();
            let _ = tx.send(WorkerMsg::List(result));
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    pub fn start_action(&mut self, name: String, op: DevctlOp, now: f64) {
        if name.trim().is_empty() || self.pending.contains_key(&name) {
            return;
        }
        self.action_error = None;
        self.pending.insert(name.clone(), op);
        let _ = now;
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = run_action(&name, op);
            let _ = tx.send(WorkerMsg::Action { name, op, result });
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    pub fn open_logs(&mut self, name: String) {
        self.logs = Some(DevLogsView {
            name: name.clone(),
            loading: true,
            out: Vec::new(),
            err: Vec::new(),
            error: None,
        });
        let tx = self.tx.clone();
        let wake = self.waker.clone();
        thread::spawn(move || {
            let result = run_logs(&name);
            let _ = tx.send(WorkerMsg::Logs { name, result });
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    pub fn close_logs(&mut self) {
        self.logs = None;
    }

    pub fn force_refresh(&mut self) {
        self.force_refresh = true;
    }

    /// 处理后台消息并视需要触发自动刷新；操作成功由状态刷新体现，失败原因写 `action_error` 内联展示。
    pub fn poll(&mut self, now: f64, visible: bool) -> bool {
        let mut changed = false;

        loop {
            match self.rx.try_recv() {
                Ok(WorkerMsg::List(result)) => {
                    changed = true;
                    self.loading = false;
                    match result {
                        Ok(projects) => {
                            self.projects = projects;
                            self.error = None;
                            self.loaded = true;
                        }
                        Err(e) => {
                            self.error = Some(e);
                            self.loaded = true;
                        }
                    }
                }
                Ok(WorkerMsg::Action { name, op, result }) => {
                    changed = true;
                    self.pending.remove(&name);
                    self.force_refresh = true;
                    match result {
                        Ok(_) => {}
                        Err(e) => {
                            self.action_error = Some(format!("{} {name} 失败：{e}", op.label()));
                        }
                    }
                }
                Ok(WorkerMsg::Logs { name, result }) => {
                    changed = true;
                    if let Some(logs) = self.logs.as_mut()
                        && logs.name == name
                    {
                        logs.loading = false;
                        match result {
                            Ok((out, err)) => {
                                logs.out = out;
                                logs.err = err;
                                logs.error = None;
                            }
                            Err(e) => {
                                logs.out.clear();
                                logs.err.clear();
                                logs.error = Some(e);
                            }
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }

        if visible && !self.loading {
            let due = self.last_attempt.is_none_or(|at| now - at >= self.refresh_interval());
            if self.force_refresh || due {
                self.start_list(now);
                changed = true;
            }
        }

        changed
    }

    /// 下一次需要自动刷新列表的时间（秒后）；不可见或正在读取时返回 `None`（后台完成会唤醒）。
    pub fn next_wake(&self, now: f64, visible: bool) -> Option<f64> {
        if !visible || self.loading {
            return None;
        }
        let due = match self.last_attempt {
            Some(at) => at + self.refresh_interval(),
            None => now,
        };
        Some((due - now).max(0.0))
    }

    fn refresh_interval(&self) -> f64 {
        if self.error.is_some() && self.projects.is_empty() {
            DEVCTL_RETRY_SECS
        } else {
            DEVCTL_REFRESH_SECS
        }
    }

    /// 无头场景 / 诊断用：同步读取一次列表（不启动线程）。
    pub fn prime_blocking(&mut self, now: f64) {
        self.last_attempt = Some(now);
        self.loading = false;
        self.force_refresh = false;
        match run_list() {
            Ok(projects) => {
                self.projects = projects;
                self.error = None;
            }
            Err(e) => {
                self.error = Some(e);
            }
        }
        self.loaded = true;
    }

    /// 无头场景 / 诊断用：同步读取某个项目的日志。
    pub fn prime_logs_blocking(&mut self, name: &str) {
        self.logs = Some(DevLogsView {
            name: name.to_string(),
            loading: false,
            out: Vec::new(),
            err: Vec::new(),
            error: None,
        });
        match run_logs(name) {
            Ok((out, err)) => {
                if let Some(logs) = self.logs.as_mut() {
                    logs.out = out;
                    logs.err = err;
                }
            }
            Err(e) => {
                if let Some(logs) = self.logs.as_mut() {
                    logs.error = Some(e);
                }
            }
        }
    }
}

/* ---------------- 子进程与 JSON 解析 ---------------- */

fn resolve_node() -> String {
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(if cfg!(windows) { "node.exe" } else { "node" });
            if candidate.is_file() {
                return candidate.to_string_lossy().into_owned();
            }
        }
    }
    if cfg!(windows) { "node.exe".into() } else { "node".into() }
}

fn find_in_path(file_name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(file_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// 解析 npm 生成的 .cmd/.ps1 包装脚本实际指向的 JS 入口，避免 PATH 中残留失效软链。
fn npm_shim_target(shim: &Path, text: &str) -> Option<PathBuf> {
    let base_var = if shim
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ps1"))
    {
        "$basedir"
    } else {
        "%dp0%"
    };
    let needle = format!("{base_var}\\node_modules\\");
    let text = text.replace('/', "\\");
    let (_, rest) = text.split_once(&needle)?;
    let relative = rest.split(['"', '\'', '\r', '\n']).next()?.trim();
    if relative.is_empty() {
        return None;
    }
    Some(shim.parent()?.join("node_modules").join(relative))
}

fn shim_is_usable(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !matches!(ext.as_str(), "cmd" | "bat" | "ps1") {
        return true;
    }
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    match npm_shim_target(path, &text) {
        Some(target) => target.is_file(),
        None => true,
    }
}

/// 解析 devctl 调用方式（可执行文件 / node 脚本 / cmd 包装脚本）。
fn resolve_invocation() -> Result<(String, Vec<String>), String> {
    let cli_path: PathBuf = if let Some(explicit) = std::env::var_os("DEVCTL_CLI") {
        let text = explicit.to_string_lossy().trim().to_string();
        if text.is_empty() {
            return Err("环境变量 DEVCTL_CLI 为空".into());
        }
        let path = PathBuf::from(&text);
        if !path.is_file() {
            return Err(format!("DEVCTL_CLI 指向的 devctl 不存在：{text}"));
        }
        path
    } else {
        let known = [
            PathBuf::from(r"E:\_Self\Github\YunServer\projects\tools\devctl\bin\devctl.js"),
            PathBuf::from(r"E:\_Self\Github\YunServer\tools\devctl\bin\devctl.js"),
            PathBuf::from(r"D:\Self\YunServer\projects\tools\devctl\bin\devctl.js"),
            PathBuf::from(r"D:\Self\YunServer\tools\devctl\bin\devctl.js"),
        ];
        if let Some(found) = known.into_iter().find(|p| p.is_file()) {
            found
        } else if let Some(found) = ["devctl.cmd", "devctl.exe", "devctl.bat", "devctl"]
            .into_iter()
            .find_map(|name| find_in_path(name).filter(|path| shim_is_usable(path)))
        {
            found
        } else {
            return Err(
                "未找到可用的 devctl：请安装 devctl、修复 npm 全局软链，或设置环境变量 DEVCTL_CLI 指向 bin/devctl.js"
                    .into(),
            );
        }
    };

    let ext = cli_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let cli_text = cli_path.to_string_lossy().into_owned();
    match ext.as_str() {
        "js" | "mjs" | "cjs" => Ok((resolve_node(), vec![cli_text])),
        "cmd" | "bat" => Ok(("cmd.exe".into(), vec!["/C".into(), cli_text])),
        _ => Ok((cli_text, Vec::new())),
    }
}

fn run_process(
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
        .map_err(|e| format!("无法启动 devctl 子进程：{e}"))?;
    let mut stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "无法获取 devctl 标准输出".to_string())?;
    let mut stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "无法获取 devctl 错误输出".to_string())?;
    let out_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        buf
    });
    let err_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        buf
    });

    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = out_reader.join().unwrap_or_default();
                let err = err_reader.join().unwrap_or_default();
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
                    return Err(format!("devctl 执行超时（{} 秒）", timeout.as_secs()));
                }
                thread::sleep(Duration::from_millis(40));
            }
            Err(e) => return Err(format!("等待 devctl 结束失败：{e}")),
        }
    }
}

fn value_error(value: &Value) -> Option<String> {
    if value.get("ok").and_then(Value::as_bool) != Some(false) {
        return None;
    }
    if let Some(err) = value.get("error").and_then(Value::as_str) {
        return Some(err.to_string());
    }
    if let Some(failed) = value.get("failed").and_then(Value::as_array)
        && !failed.is_empty()
    {
        let messages: Vec<String> = failed
            .iter()
            .filter_map(|item| {
                let name = item.get("name").and_then(Value::as_str)?;
                let err = item.get("error").and_then(Value::as_str)?;
                Some(format!("{name}：{err}"))
            })
            .collect();
        if !messages.is_empty() {
            return Some(messages.join("；"));
        }
    }
    Some("devctl 返回失败".into())
}

fn run_devctl_json(args: &[&str], timeout: Duration) -> Result<Value, String> {
    let (program, mut full_args) = resolve_invocation()?;
    full_args.extend(args.iter().map(|s| (*s).to_string()));
    full_args.push("--json".into());
    let mut cmd = Command::new(&program);
    cmd.args(&full_args);
    let (status, stdout, stderr) = run_process(cmd, timeout)?;
    let trimmed = stdout.trim();
    let parsed: Option<Value> = if trimmed.is_empty() {
        None
    } else {
        serde_json::from_str(trimmed).ok()
    };
    if let Some(value) = parsed {
        if let Some(err) = value_error(&value) {
            return Err(err);
        }
        if !status.success() {
            let err = stderr.trim();
            return Err(if err.is_empty() {
                format!("devctl 退出码 {}", status.code().unwrap_or(-1))
            } else {
                err.to_string()
            });
        }
        return Ok(value);
    }
    let err = stderr.trim();
    if !err.is_empty() {
        return Err(err.to_string());
    }
    if !status.success() {
        return Err(format!(
            "devctl 执行失败（退出码 {}）",
            status.code().unwrap_or(-1)
        ));
    }
    let preview: String = trimmed.chars().take(160).collect();
    Err(format!("devctl 没有返回合法 JSON：{preview}"))
}

fn run_list() -> Result<Vec<DevProject>, String> {
    let value = run_devctl_json(&["list"], Duration::from_secs(15))?;
    parse_projects(&value)
}

fn run_action(name: &str, op: DevctlOp) -> Result<String, String> {
    let value = run_devctl_json(&[op.command(), name], Duration::from_secs(35))?;
    parse_action_result(op, name, &value)
}

fn run_logs(name: &str) -> Result<(Vec<String>, Vec<String>), String> {
    let value = run_devctl_json(
        &["logs", name, "-n", "120"],
        Duration::from_secs(15),
    )?;
    parse_logs(&value)
}

fn parse_projects(value: &Value) -> Result<Vec<DevProject>, String> {
    if let Some(err) = value_error(value) {
        return Err(err);
    }
    let items = value
        .get("projects")
        .and_then(Value::as_array)
        .ok_or_else(|| "devctl list 返回格式错误：缺少 projects 数组".to_string())?;
    let mut projects = Vec::with_capacity(items.len());
    for item in items {
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "devctl list 返回的项目缺少 name".to_string())?
            .to_string();
        let port = item
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok());
        projects.push(DevProject {
            name,
            dir: item
                .get("dir")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            cmd: item
                .get("cmd")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            port,
            url: item
                .get("url")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            status: item
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .to_string(),
            managed: item
                .get("managed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            ready: item.get("ready").and_then(Value::as_bool),
            pid: item
                .get("pid")
                .and_then(Value::as_u64)
                .and_then(|p| u32::try_from(p).ok()),
            uptime_ms: item.get("uptimeMs").and_then(Value::as_u64),
            restarts: item
                .get("restarts")
                .and_then(Value::as_u64)
                .map(|r| r.min(u32::MAX as u64) as u32),
            log_out: item
                .get("logOut")
                .and_then(Value::as_str)
                .map(str::to_string),
            log_err: item
                .get("logErr")
                .and_then(Value::as_str)
                .map(str::to_string),
        });
    }
    Ok(projects)
}

fn array_contains_name(value: &Value, key: &str, name: &str) -> bool {
    value
        .get(key)
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items.iter().any(|item| {
                item.as_str() == Some(name)
                    || item.get("name").and_then(Value::as_str) == Some(name)
            })
        })
}

fn parse_action_result(op: DevctlOp, name: &str, value: &Value) -> Result<String, String> {
    if let Some(err) = value_error(value) {
        return Err(err);
    }
    match op {
        DevctlOp::Start => {
            if array_contains_name(value, "started", name) {
                Ok(format!("已启动 {name}"))
            } else if array_contains_name(value, "alreadyRunning", name) {
                Ok(format!("{name} 已在运行"))
            } else {
                Err("devctl 返回结果缺少启动状态".into())
            }
        }
        DevctlOp::Stop => {
            if array_contains_name(value, "stopped", name) {
                Ok(format!("已停止 {name}"))
            } else if let Some(skipped) = value.get("skipped").and_then(Value::as_array) {
                if let Some(entry) = skipped
                    .iter()
                    .find(|item| item.get("name").and_then(Value::as_str) == Some(name))
                {
                    let reason = entry
                        .get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or("已跳过");
                    Ok(format!("{name}：{reason}"))
                } else {
                    Err("devctl 返回结果缺少停止状态".into())
                }
            } else {
                Err("devctl 返回结果缺少停止状态".into())
            }
        }
        DevctlOp::Restart => {
            if array_contains_name(value, "restarted", name) {
                Ok(format!("已重启 {name}"))
            } else {
                Err("devctl 返回结果缺少重启状态".into())
            }
        }
    }
}

fn parse_logs(value: &Value) -> Result<(Vec<String>, Vec<String>), String> {
    if let Some(err) = value_error(value) {
        return Err(err);
    }
    let read = |key: &str| -> Result<Vec<String>, String> {
        let arr = value
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| format!("devctl logs 返回格式错误：缺少 {key} 数组"))?;
        Ok(arr
            .iter()
            .map(|item| item.as_str().unwrap_or_default().to_string())
            .collect())
    };
    Ok((read("out")?, read("err")?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_list_projects_and_rejects_bad_payload() {
        let value = json!({
            "ok": true,
            "projects": [
                {
                    "name": "game",
                    "dir": "D:\\Self\\YunServer",
                    "cmd": "python -m http.server 8765",
                    "port": 8765,
                    "url": "http://127.0.0.1:8765/game/",
                    "status": "online",
                    "managed": true,
                    "ready": true,
                    "pid": 1234,
                    "uptimeMs": 65000,
                    "restarts": 2,
                    "logOut": "C:\\logs\\out.log",
                    "logErr": null
                }
            ]
        });
        let list = parse_projects(&value).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "game");
        assert_eq!(list[0].port, Some(8765));
        assert!(list[0].is_online());
        assert_eq!(list[0].restarts, Some(2));

        assert!(parse_projects(&json!({"ok": true})).is_err());
        assert_eq!(
            parse_projects(&json!({"ok": false, "error": "配置不存在"})).unwrap_err(),
            "配置不存在"
        );
    }

    #[test]
    fn parses_action_results() {
        assert_eq!(
            parse_action_result(
                DevctlOp::Start,
                "game",
                &json!({"ok": true, "started": ["game"], "alreadyRunning": [], "failed": []})
            )
            .unwrap(),
            "已启动 game"
        );
        assert_eq!(
            parse_action_result(
                DevctlOp::Start,
                "game",
                &json!({"ok": true, "started": [], "alreadyRunning": ["game"], "failed": []})
            )
            .unwrap(),
            "game 已在运行"
        );
        assert_eq!(
            parse_action_result(
                DevctlOp::Stop,
                "game",
                &json!({"ok": true, "stopped": ["game"], "skipped": [], "failed": []})
            )
            .unwrap(),
            "已停止 game"
        );
        assert_eq!(
            parse_action_result(
                DevctlOp::Stop,
                "game",
                &json!({"ok": true, "stopped": [], "skipped": [{"name": "game", "reason": "未在运行"}], "failed": []})
            )
            .unwrap(),
            "game：未在运行"
        );
        assert_eq!(
            parse_action_result(
                DevctlOp::Restart,
                "game",
                &json!({"ok": false, "restarted": [], "failed": [{"name": "game", "error": "端口被占用"}]})
            )
            .unwrap_err(),
            "game：端口被占用"
        );
    }

    #[test]
    fn parses_logs() {
        let (out, err) = parse_logs(&json!({"ok": true, "name": "game", "out": ["a", "b"], "err": ["e"]})).unwrap();
        assert_eq!(out, vec!["a", "b"]);
        assert_eq!(err, vec!["e"]);
        assert!(parse_logs(&json!({"ok": true, "name": "game", "out": []})).is_err());
    }

    #[test]
    fn detects_stale_npm_shims() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "appdock-devctl-shim-{}-{stamp}",
            std::process::id()
        ));
        let npm_root = dir.join("npm");
        let shim = npm_root.join("devctl.cmd");
        let target = npm_root.join("node_modules/devctl/bin/devctl.js");
        fs::create_dir_all(npm_root.join("node_modules/devctl/bin")).unwrap();
        fs::write(
            &shim,
            "endLocal & goto #_undefined_# 2>NUL || \"%_prog%\"  \"%dp0%\\node_modules\\devctl\\bin\\devctl.js\" %*\r\n",
        )
        .unwrap();

        assert!(!shim_is_usable(&shim));
        assert_eq!(
            npm_shim_target(&shim, "\"%dp0%\\node_modules\\devctl\\bin\\devctl.js\" %*"),
            Some(target.clone())
        );

        fs::write(&target, "").unwrap();
        assert!(shim_is_usable(&shim));

        let ps1 = npm_root.join("devctl.ps1");
        fs::write(
            &ps1,
            "& \"node.exe\"  \"$basedir/node_modules/devctl/bin/devctl.js\" $args\n",
        )
        .unwrap();
        assert_eq!(
            npm_shim_target(&ps1, "\"$basedir/node_modules/devctl/bin/devctl.js\""),
            Some(target)
        );
        assert!(shim_is_usable(&ps1));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "requires a mock or real devctl CLI via DEVCTL_CLI"]
    fn worker_roundtrip_with_external_devctl() {
        let mut state = DevctlState::new();
        state.prime_blocking(0.0);
        assert!(state.loaded);
        assert!(state.error.is_none(), "list error: {:?}", state.error);
        assert!(!state.projects.is_empty(), "mock devctl should list projects");
        let first = state.projects[0].name.clone();
        state.open_logs(first.clone());
        let started = Instant::now();
        while state.logs.as_ref().is_some_and(|l| l.loading)
            && started.elapsed() < Duration::from_secs(10)
        {
            let _ = state.poll(0.1, false);
            thread::sleep(Duration::from_millis(20));
        }
        let logs = state.logs.expect("logs modal state");
        assert!(!logs.loading);
        assert!(logs.error.is_none(), "logs error: {:?}", logs.error);
        assert_eq!(logs.name, first);
    }
}
