//! 当前系统进程列表（PID + 可执行文件全路径/文件名），供 AppDock 判断哪些已安装软件正在运行。
//!
//! 与 `appdock-icons` 一样，Win32 unsafe FFI 局限在本 crate。

#![allow(unsafe_code)]

#[derive(Clone, Debug)]
pub struct ProcessInfo {
    pub pid: u32,
    /// Toolhelp 里的可执行文件名（如 `Photoshop.exe`）。
    pub name: String,
    /// `QueryFullProcessImageNameW` 得到的完整路径；权限不足时可能为 `None`。
    pub path: Option<String>,
}

#[cfg(windows)]
pub fn list_processes() -> Vec<ProcessInfo> {
    use std::ffi::OsString;
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };

    fn wide_to_string(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        OsString::from_wide(&buf[..len])
            .to_string_lossy()
            .into_owned()
    }

    let mut out = Vec::new();
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot.is_null() || snapshot == usize::MAX as _ {
        return out;
    }

    let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    while ok {
        let pid = entry.th32ProcessID;
        let name = wide_to_string(&entry.szExeFile);
        if pid != 0 && !name.is_empty() {
            let mut path = None;
            let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if !handle.is_null() {
                let mut buf = [0u16; 1024];
                let mut len = buf.len() as u32;
                if unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) } != 0
                {
                    path = Some(wide_to_string(&buf[..len as usize]));
                }
                unsafe { CloseHandle(handle) };
            }
            out.push(ProcessInfo { pid, name, path });
        }
        ok = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    unsafe { CloseHandle(snapshot) };
    out
}

#[cfg(not(windows))]
pub fn list_processes() -> Vec<ProcessInfo> {
    Vec::new()
}
