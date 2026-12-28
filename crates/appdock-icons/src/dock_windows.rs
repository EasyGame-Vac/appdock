//! Window selection for a user-initiated Dock action. Never rely on captions for identity.
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    Graphics::Dwm::*,
    UI::WindowsAndMessaging::*,
};

// Event callbacks and window selection both run on the Rune UI thread. Keep only
// recent HWND/PID pairs, never captions or URLs. Validate app identity on click.
thread_local! {
    static RECENT: std::cell::RefCell<Vec<(usize,u32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn chromium(h: HWND) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32) };
    buf[..n as usize]
        .iter()
        .copied()
        .eq("Chrome_WidgetWin_1".encode_utf16())
}

unsafe extern "system" fn foreground(
    _: HWINEVENTHOOK,
    _: u32,
    h: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if h.is_null() {
        return;
    }
    let mut pid = 0;
    if unsafe { GetWindowThreadProcessId(h, &mut pid) } == 0 {
        return;
    }
    let _ = RECENT.try_with(|history| {
        if let Ok(mut recent) = history.try_borrow_mut() {
            recent.retain(|&(key, _)| key != h as usize);
            recent.insert(0, (h as usize, pid));
            recent.truncate(128);
        }
    });
}

pub struct ForegroundTracker(HWINEVENTHOOK);
impl ForegroundTracker {
    pub fn start() -> std::io::Result<Self> {
        // Out-of-context callbacks do not load code into any other process.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                std::ptr::null_mut(),
                Some(foreground),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        unsafe {
            foreground(
                hook,
                EVENT_SYSTEM_FOREGROUND,
                GetForegroundWindow(),
                0,
                0,
                0,
                0,
            );
        }
        Ok(Self(hook))
    }
}
impl Drop for ForegroundTracker {
    fn drop(&mut self) {
        unsafe {
            UnhookWinEvent(self.0);
        }
    }
}

#[derive(Clone, Debug)]
pub struct Window {
    hwnd: usize,
    pub pid: u32,
    pub title: String,
    pub active: bool,
    pub minimized: bool,
}

struct Query<'a> {
    target: Target<'a>,
    pids: &'a [u32],
    windows: Vec<Window>,
    exclude: u32,
}

#[derive(Clone,Copy)]
pub enum Target<'a> {
    Processes,
    Edge,
    Executable(&'a str),
    Shell(&'a str),
}

fn matches_target(target:Target<'_>,h:HWND,pid:u32)->bool {
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    use windows_sys::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    if matches!(target,Target::Processes) || matches!(target,Target::Edge) && !chromium(h) {return false;}
    // SAFETY: read only the process identity of a candidate window; close every successful open.
    unsafe {
        let process=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,pid);
        if process.is_null(){return false;}
        let mut buf=[0u16;1024];
        let mut size=buf.len() as u32;
        let ok=match target {
            Target::Shell(_) => GetApplicationUserModelId(process,&mut size,buf.as_mut_ptr())==0,
            _=>QueryFullProcessImageNameW(process,0,buf.as_mut_ptr(),&mut size)!=0,
        };
        windows_sys::Win32::Foundation::CloseHandle(process);
        if !ok {return false;}
        let value=String::from_utf16_lossy(&buf[..size as usize]);
        match target {
            Target::Edge=>value.to_ascii_lowercase().ends_with("\\msedge.exe"),
            Target::Executable(path)=>value.eq_ignore_ascii_case(path),
            Target::Shell(id)=>value.trim_end_matches('\0').eq_ignore_ascii_case(id),
            Target::Processes=>false,
        }
    }
}

unsafe extern "system" fn collect(h: HWND, data: LPARAM) -> i32 {
    // SAFETY: EnumWindows lends the handle and the caller's Query for this call only.
    unsafe {
        let q = &mut *(data as *mut Query<'_>);
        let mut pid = 0;
        if GetWindowThreadProcessId(h, &mut pid) == 0
            || pid == q.exclude
            || (matches!(q.target,Target::Processes) && !q.pids.contains(&pid))
            || IsWindowVisible(h) == 0
            || !GetWindow(h, GW_OWNER).is_null()
                && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_APPWINDOW == 0
            || GetWindowLongW(h, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0
        {
            return 1;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            4,
        ) == 0
            && cloaked != 0
        {
            return 1;
        }
        let mut buf = [0u16; 512];
        if !matches!(q.target,Target::Processes) && !matches_target(q.target,h,pid) {
            return 1;
        }
        let len = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
        let popup = GetLastActivePopup(h);
        let mut popup_pid = 0;
        let target = if GetWindowLongW(h, GWL_STYLE) as u32 & WS_DISABLED != 0
            && !popup.is_null()
            && IsWindowVisible(popup) != 0
            && GetWindowLongW(popup, GWL_STYLE) as u32 & WS_DISABLED == 0
            && GetWindowThreadProcessId(popup, &mut popup_pid) != 0
            && popup_pid == pid
        {
            popup
        } else {
            h
        };
        if !q.windows.iter().any(|w| w.hwnd == target as usize) {
            q.windows.push(Window {
                hwnd: target as usize,
                pid,
                title: if len>0 {String::from_utf16_lossy(&buf[..len as usize])} else {"未命名窗口".into()},
                active: GetForegroundWindow() == target,
                minimized: IsIconic(target) != 0,
            });
        }
    }
    1
}

pub fn list(pids: &[u32]) -> Vec<Window> {
    enumerate(pids, std::process::id(), Target::Processes)
}

pub fn for_app(target:Target<'_>, pids:&[u32]) -> Vec<Window> {
    let mut windows = enumerate(pids, std::process::id(), target);
    if windows.is_empty() && matches!(target,Target::Executable(_)|Target::Shell(_)) {
        windows=list(pids);
    }
    RECENT.with_borrow(|recent| rank_recent(&mut windows, recent));
    windows
}

fn rank_recent(windows: &mut [Window], recent: &[(usize, u32)]) {
    windows.sort_by_key(|w| {
        (
            !w.active,
            recent
                .iter()
                .position(|pair| *pair == (w.hwnd, w.pid))
                .unwrap_or(usize::MAX),
        )
    });
}

#[test]
fn app_last_used_includes_minimized_and_skips_closed() {
    let make = |hwnd, minimized| Window {
        hwnd,
        pid: 42,
        title: String::new(),
        active: false,
        minimized,
    };
    let mut windows = [make(1, false), make(2, true)];
    rank_recent(&mut windows, &[(3, 42), (1, 77), (2, 42), (1, 42)]);
    assert_eq!(windows[0].hwnd, 2);
    windows[1].active = true;
    rank_recent(&mut windows, &[(2, 42)]);
    assert_eq!(windows[0].hwnd, 1);
}

fn enumerate(pids: &[u32], exclude: u32, target: Target<'_>) -> Vec<Window> {
    let mut q = Query {
        target,
        pids,
        windows: vec![],
        exclude,
    };
    if !matches!(target,Target::Processes) || !pids.is_empty() {
        unsafe {
            EnumWindows(Some(collect), &mut q as *mut Query<'_> as LPARAM);
        }
    }
    q.windows
}

#[cfg(test)]
#[test]
#[ignore = "requires a Windows desktop"]
fn dock_windows_identifies_minimized_and_rejects_stale_handles() {
    struct Owned(HWND);
    impl Drop for Owned {
        fn drop(&mut self) {
            unsafe {
                DestroyWindow(self.0);
            }
        }
    }
    let pid = std::process::id();
    // SAFETY: test only owns a local, non-activating STATIC window; no external input.
    let h = Owned(unsafe {
        CreateWindowExA(
            0,
            c"STATIC".as_ptr().cast(),
            c"Dock synthetic".as_ptr().cast(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            100,
            100,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    });
    assert!(!h.0.is_null());
    unsafe {
        ShowWindow(h.0, SW_SHOWMINNOACTIVE);
    }
    assert!(list(&[pid]).is_empty());
    let target = enumerate(&[pid], 0, Target::Processes)
        .into_iter()
        .find(|w| w.hwnd == h.0 as usize)
        .unwrap();
    assert!(target.minimized);
    drop(h);
    assert!(target.activate().is_err());
}

impl Window {
    pub fn activate(&self) -> Result<(), String> {
        let h = self.hwnd as HWND;
        // SAFETY: recheck the handle and owner immediately before acting; foreground policy is respected.
        unsafe {
            let mut pid = 0;
            if GetWindowThreadProcessId(h, &mut pid) == 0
                || pid != self.pid
                || IsWindowVisible(h) == 0
            {
                return Err("所选窗口已关闭，请重新选择".into());
            }
            if GetForegroundWindow() == h && IsIconic(h) == 0 { return Ok(()); }
            if IsIconic(h) != 0 && ShowWindowAsync(h, SW_RESTORE) == 0 {
                return Err("窗口无法还原".into());
            }
            if SetForegroundWindow(h) == 0 && GetForegroundWindow() != h {
                return Err("Windows 未允许切换到该窗口".into());
            }
        }
        Ok(())
    }
}
