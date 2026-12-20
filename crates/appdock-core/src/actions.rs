//! 真实的本机动作：启动软件、打开目录、调用卸载程序、结束进程树。
//!
//! 所有系统调用都集中在 `imp` 模块里；非 Windows 平台给出明确的错误。

use crate::data::{AppItem, Launch};

/// 启动结果：由 AppDock 直接拉起的 exe 可被跟踪和结束，Shell 应用交给系统启动后不再跟踪。
pub enum Launched {
    Tracked(std::process::Child),
    Detached,
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn normalized_ext(path: &str) -> String {
        Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase()
    }

    pub fn spawn_launch(app: &AppItem) -> Result<Launched, String> {
        match &app.launch {
            None => Err("没有可用的启动入口".into()),
            Some(Launch::Exe { path, args }) => {
                let path = path.trim();
                if path.is_empty() || !Path::new(path).is_file() {
                    return Err(format!("启动目标不存在：{path}"));
                }
                let ext = normalized_ext(path);
                let mut cmd = if ext == "bat" || ext == "cmd" {
                    let mut c = Command::new("cmd.exe");
                    c.arg("/C");
                    let line = if args.trim().is_empty() {
                        format!("\"{path}\"")
                    } else {
                        format!("\"{path}\" {}", args.trim())
                    };
                    c.raw_arg(line);
                    c.creation_flags(CREATE_NO_WINDOW);
                    c
                } else {
                    let mut c = Command::new(path);
                    if !args.trim().is_empty() {
                        c.raw_arg(args.trim());
                    }
                    if let Some(dir) = Path::new(path).parent()
                        && dir.is_dir()
                    {
                        c.current_dir(dir);
                    }
                    c
                };
                cmd.stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                let child = cmd
                    .spawn()
                    .map_err(|e| format!("无法启动「{path}」：{e}"))?;
                Ok(Launched::Tracked(child))
            }
            Some(Launch::ShellApp { app_id }) => {
                let target = format!("shell:AppsFolder\\{app_id}");
                Command::new("explorer.exe")
                    .arg(&target)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|e| format!("无法通过系统启动 {app_id}：{e}"))?;
                Ok(Launched::Detached)
            }
        }
    }

    pub fn open_folder(path: &str) -> Result<(), String> {
        if !Path::new(path).is_dir() {
            return Err(format!("目录不存在：{path}"));
        }
        Command::new("explorer.exe")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("无法打开资源管理器：{e}"))?;
        Ok(())
    }

    pub fn open_url(url: &str) -> Result<(), String> {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err("只允许打开 http / https 链接".into());
        }
        Command::new("rundll32.exe")
            .arg("url.dll,FileProtocolHandler")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("无法打开浏览器：{e}"))?;
        Ok(())
    }

    pub fn spawn_uninstall(command: &str) -> Result<Child, String> {
        let command = command.trim();
        if command.is_empty() {
            return Err("该软件没有提供卸载命令".into());
        }
        Command::new("cmd.exe")
            .arg("/C")
            .raw_arg(command)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("无法启动卸载程序：{e}"))
    }

    pub fn kill_process_tree(pid: u32) -> Result<(), String> {
        let output = Command::new("taskkill.exe")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("无法调用 taskkill：{e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            let detail = String::from_utf8_lossy(&output.stderr);
            let detail = detail.trim();
            if detail.is_empty() {
                Err(format!(
                    "taskkill 退出码 {}",
                    output.status.code().unwrap_or(-1)
                ))
            } else {
                Err(detail.to_string())
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;
    use std::process::Child;

    pub fn spawn_launch(_app: &AppItem) -> Result<Launched, String> {
        Err("当前平台不支持启动本机软件".into())
    }

    pub fn open_folder(_path: &str) -> Result<(), String> {
        Err("当前平台不支持打开目录".into())
    }

    pub fn open_url(_url: &str) -> Result<(), String> {
        Err("当前平台不支持打开链接".into())
    }

    pub fn spawn_uninstall(_command: &str) -> Result<Child, String> {
        Err("当前平台不支持卸载".into())
    }

    pub fn kill_process_tree(_pid: u32) -> Result<(), String> {
        Err("当前平台不支持结束进程".into())
    }
}

pub use imp::{kill_process_tree, open_folder, open_url, spawn_launch, spawn_uninstall};

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn uninstall_runner_passes_quoted_commands_and_exit_codes() {
        let mut ok = spawn_uninstall(r#""C:\Windows\System32\cmd.exe" /c exit 0"#).unwrap();
        assert!(ok.wait().unwrap().success());
        let mut code7 = spawn_uninstall(r#""C:\Windows\System32\cmd.exe" /c exit 7"#).unwrap();
        assert_eq!(code7.wait().unwrap().code(), Some(7));
    }
}
