//! Keep an AppDock surface immediately above the Explorer desktop without reparenting.
use super::win::SURFACE;
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Attach only the caller's borderless console to the Shell's desktop, above its icon view.
#[cfg(debug_assertions)]
pub fn embed_console(raw: isize, bounds: [i32;4]) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{POINT,RECT,GetLastError,SetLastError};
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, ScreenToClient, MONITORINFO, MONITOR_DEFAULTTONULL};
    let hwnd = raw as HWND;
    let [x,y,w,h] = bounds;
    let mut pt = POINT { x,y };
    let mut pid = 0;
    // SAFETY: validate the target process, physical non-primary monitor and Explorer host
    // before modifying our own HWND. No style or geometry changes to Explorer windows.
    unsafe {
        if GetWindowThreadProcessId(hwnd,&mut pid)==0 || pid!=std::process::id() || w<=0 || h<=0 {
            return Err("无效的控制台窗口或显示器".into());
        }
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(MonitorFromPoint(pt,MONITOR_DEFAULTTONULL),&mut info)==0 || info.dwFlags & 1 != 0 {
            return Err("仅允许将控制台挂到副屏".into());
        }
        if !matches_work_area(bounds,rect(info.rcMonitor),rect(info.rcWork)) {
            return Err("副屏工作区已变更，取消挂载以保留原生任务栏".into());
        }
        let host=inspect(hwnd)?.desktop;
        let mut client:RECT=std::mem::zeroed();
        if host.is_null() || ScreenToClient(host,&mut pt)==0 || GetClientRect(host,&mut client)==0
            || pt.x<0 || pt.y<0 || pt.x+w>client.right || pt.y+h>client.bottom {
            return Err("Explorer 桌面未覆盖所选副屏".into());
        }
        let style=GetWindowLongW(hwnd,GWL_STYLE) as u32;
        SetLastError(0);
        if SetWindowLongW(hwnd,GWL_STYLE,((style & !WS_POPUP)|WS_CHILD|WS_CLIPSIBLINGS) as i32)==0 && GetLastError()!=0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        SetLastError(0);
        if SetParent(hwnd,host).is_null() && GetLastError()!=0 {
            let error=std::io::Error::last_os_error();
            SetWindowLongW(hwnd,GWL_STYLE,style as i32);
            return Err(error.to_string());
        }
        if GetParent(hwnd)!=host || SetWindowPos(hwnd,HWND_TOP,pt.x,pt.y,w,h,SWP_NOACTIVATE|SWP_FRAMECHANGED)==0 {
            return Err("无法定位副屏控制台".into());
        }
    }
    Ok(())
}

#[cfg(any(debug_assertions,test))]
fn matches_work_area(bounds:[i32;4],monitor:[i32;4],work:[i32;4])->bool {
    let [l,t,r,b]=work;
    l>=monitor[0] && t>=monitor[1] && r<=monitor[2] && b<=monitor[3]
        && r>l && b>t && bounds==[l,t,r-l,b-t]
}

#[cfg(debug_assertions)]
fn rect(r: windows_sys::Win32::Foundation::RECT)->[i32;4] { [r.left,r.top,r.right,r.bottom] }

#[derive(Default)]
struct Stack {
    shell_pid: u32,
    target: HWND,
    seen: bool,
    separated: bool,
    desktop: HWND,
    previous: HWND,
}

impl Stack {
    fn visit(&mut self, hwnd: HWND, sibling: bool, desktop: bool) -> bool {
        if desktop {
            self.desktop = hwnd;
            return false;
        }
        if hwnd == self.target {
            self.seen = true;
        } else if !sibling {
            self.previous = hwnd;
            self.separated |= self.seen;
        }
        true
    }

    fn anchor(&self) -> Result<Option<HWND>, String> {
        if self.desktop.is_null() {
            return Err("未找到 Explorer 桌面视图".into());
        }
        if self.seen && !self.separated {
            return Ok(None);
        }
        if self.previous.is_null() {
            return Err("无法确定安全的桌面窗口层级".into());
        }
        Ok(Some(self.previous))
    }
}

unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> i32 {
    // SAFETY: EnumWindows synchronously borrows our stack; only query enumerated windows.
    unsafe {
        let stack = &mut *(data as *mut Stack);
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let sibling = pid == std::process::id() && GetPropA(hwnd, SURFACE) == hwnd;
        let desktop = pid == stack.shell_pid
            && !FindWindowExA(
                hwnd,
                std::ptr::null_mut(),
                c"SHELLDLL_DefView".as_ptr().cast(),
                std::ptr::null(),
            )
            .is_null()
            && {
                let mut class = [0u8; 32];
                let n = GetClassNameA(hwnd, class.as_mut_ptr(), class.len() as i32);
                matches!(&class[..n as usize], b"Progman" | b"WorkerW")
            };
        stack.visit(hwnd, sibling, desktop) as i32
    }
}

fn inspect(target: HWND) -> Result<Stack, String> {
    let mut stack = Stack {
        target,
        ..Default::default()
    };
    // SAFETY: all pointers refer to local writable values and callbacks never retain them.
    unsafe {
        let shell = GetShellWindow();
        if shell.is_null() || GetWindowThreadProcessId(shell, &mut stack.shell_pid) == 0 {
            return Err("Windows Shell 暂不可用".into());
        }
        EnumWindows(Some(collect), &mut stack as *mut Stack as LPARAM);
    }
    Ok(stack)
}

/// Explorer's native desktop host (`Progman` or the `WorkerW` holding `SHELLDLL_DefView`).
pub(super) fn desktop_host() -> Result<HWND, String> {
    let mut stack = Stack::default();
    // SAFETY: callbacks only mutate the stack for this synchronous EnumWindows call.
    unsafe {
        let shell = GetShellWindow();
        if shell.is_null() || GetWindowThreadProcessId(shell, &mut stack.shell_pid) == 0 {
            return Err("Windows Shell 暂不可用".into());
        }
        EnumWindows(Some(collect), &mut stack as *mut Stack as LPARAM);
    }
    if stack.desktop.is_null() {
        Err("未找到 Explorer 桌面视图".into())
    } else {
        Ok(stack.desktop)
    }
}

/// A bottom-mode console must stay above its own desktop surfaces. Avoid a repeated
/// demote/repair cycle between the main-window timer and the surface timer.
pub(super) fn above_surfaces(hwnd: HWND) -> bool {
    // SAFETY: read-only traversal of the immediately following windows, bounded in case of churn.
    let mut next = hwnd;
    for _ in 0..128 {
        unsafe {
            next = GetWindow(next, GW_HWNDNEXT);
            if next.is_null() {
                return false;
            }
            if IsWindowVisible(next) != 0 && IsIconic(next) == 0 {
                return GetPropA(next, SURFACE) == next;
            }
        }
    }
    false
}

pub fn maintain_surface(raw: isize) -> Result<(), String> {
    let hwnd = raw as HWND;
    let mut pid = 0;
    // SAFETY: only move this process's explicitly registered live surface. Do not activate,
    // unminimize, resize, hide or change the parent of any window.
    unsafe {
        if GetWindowThreadProcessId(hwnd, &mut pid) == 0
            || pid != std::process::id()
            || GetPropA(hwnd, SURFACE) != hwnd
        {
            return Err("独立桌面句柄已失效".into());
        }
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return Ok(());
        }
        let Some(anchor) = inspect(hwnd)?.anchor()? else {
            return Ok(());
        };
        if IsWindow(anchor) == 0 || GetWindowLongW(anchor, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0
        {
            return Err("桌面相邻窗口不可用".into());
        }
        if SetWindowPos(
            hwnd,
            anchor,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        ) == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        if inspect(hwnd)?.anchor()?.is_some() {
            return Err("独立桌面层级校验失败".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn secondary_console_never_covers_reserved_space() {
        let monitor=[1920,0,3840,1080];
        let work=[1920,0,3840,1032];
        assert!(super::matches_work_area([1920,0,1920,1032],monitor,work));
        assert!(!super::matches_work_area([1920,0,1920,1080],monitor,work));
        assert!(super::matches_work_area([-1872,32,1872,1048],[-1920,0,0,1080],[-1872,32,0,1080]));
        assert!(!super::matches_work_area([0,0,1920,1080],monitor,[0,0,1920,1080]));
    }
    use super::*;
    fn order(windows: &[usize]) -> Result<Option<HWND>, String> {
        let mut stack = Stack {
            target: 1 as HWND,
            ..Default::default()
        };
        for &id in windows {
            if !stack.visit(id as HWND, id == 2, id == 3) {
                break;
            }
        }
        stack.anchor()
    }
    #[test]
    fn adjacent_screens_never_reorder_each_other() {
        assert_eq!(order(&[4, 1, 2, 3]), Ok(None));
        assert_eq!(order(&[4, 2, 1, 3]), Ok(None));
    }
    #[test]
    fn corrects_above_apps_or_below_shell() {
        assert_eq!(order(&[1, 4, 5, 2, 3]), Ok(Some(5 as HWND)));
        assert_eq!(order(&[4, 2, 3, 1]), Ok(Some(4 as HWND)));
        assert!(order(&[1, 4]).is_err());
        assert!(order(&[3, 1]).is_err());
    }

    #[test]
    #[ignore = "requires an interactive Windows Explorer desktop"]
    fn repair_real_surface_without_activating_it() {
        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) {
                // SAFETY: only this test's UI thread owns these windows.
                unsafe {
                    DestroyWindow(self.0);
                }
            }
        }
        fn create() -> TestWindow {
            // SAFETY: use the predefined static control class and no external window owner.
            let hwnd = unsafe {
                CreateWindowExA(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    c"STATIC".as_ptr().cast(),
                    std::ptr::null(),
                    WS_POPUP | WS_VISIBLE,
                    0,
                    0,
                    2,
                    2,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            assert!(!hwnd.is_null());
            TestWindow(hwnd)
        }
        let foreground = unsafe { GetForegroundWindow() };
        let app = create();
        let first = create();
        let second = create();
        assert!(maintain_surface(app.0 as isize).is_err());
        for hwnd in [first.0, second.0] {
            super::super::place_desktop_surface(hwnd as isize).unwrap();
        }
        // Move only a test window between the desktop and a test surface.
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER;
        assert_ne!(
            unsafe { SetWindowPos(first.0, HWND_TOP, 0, 0, 0, 0, flags) },
            0
        );
        assert!(inspect(first.0).unwrap().anchor().unwrap().is_some());
        maintain_surface(first.0 as isize).unwrap();
        maintain_surface(second.0 as isize).unwrap();
        assert_eq!(inspect(first.0).unwrap().anchor(), Ok(None));
        assert_eq!(inspect(second.0).unwrap().anchor(), Ok(None));
        assert_eq!(unsafe { GetForegroundWindow() }, foreground);
    }
}
