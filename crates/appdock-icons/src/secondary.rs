//! Session-only secondary monitor work area. The guard owns all Explorer changes.
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::{Dwm::*, Gdi::*},
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

fn rect(r: RECT) -> [i32; 4] {
    [r.left, r.top, r.right, r.bottom]
}

fn monitor(bounds: [i32; 4]) -> Result<[i32; 4], String> {
    // SAFETY: output is a correctly sized MONITORINFO, in physical pixels.
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let h = MonitorFromPoint(
            POINT {
                x: bounds[0],
                y: bounds[1],
            },
            MONITOR_DEFAULTTONULL,
        );
        if h.is_null()
            || GetMonitorInfoW(h, &mut info) == 0
            || info.dwFlags & 1 != 0
            || rect(info.rcMonitor) != bounds
        {
            return Err("副屏布局已改变".into());
        }
        Ok(rect(info.rcWork))
    }
}

fn taskbar(bounds: [i32; 4]) -> Option<HWND> {
    // SAFETY: inspect only the secondary taskbar belonging to the current shell.
    unsafe {
        let h = FindWindowExA(
            null_mut(),
            null_mut(),
            c"Shell_SecondaryTrayWnd".as_ptr().cast(),
            std::ptr::null(),
        );
        let (mut shell, mut pid) = (0, 0);
        GetWindowThreadProcessId(GetShellWindow(), &mut shell);
        GetWindowThreadProcessId(h, &mut pid);
        let mut r: RECT = std::mem::zeroed();
        (shell != 0
            && pid == shell
            && GetWindowRect(h, &mut r) != 0
            && r.left == bounds[0]
            && r.right == bounds[2]
            && r.bottom == bounds[3]
            && r.top > bounds[1])
            .then_some(h)
    }
}

pub struct Guard {
    bounds: [i32; 4],
    original: [i32; 4],
    bar: usize,
    changed: bool,
    hidden: bool,
}

impl Guard {
    pub fn reserved(&self) -> i32 {
        self.bounds[3] - self.original[3]
    }
    pub fn attached(&self, pid: u32) -> bool {
        unsafe {
            let host = GetShellWindow();
            if host.is_null() {
                return false;
            }
            let mut h = GetWindow(host, GW_CHILD);
            for _ in 0..128 {
                if h.is_null() {
                    break;
                }
                let mut owner = 0;
                GetWindowThreadProcessId(h, &mut owner);
                let mut r: RECT = std::mem::zeroed();
                if owner == pid
                    && IsWindowVisible(h) != 0
                    && GetWindowRect(h, &mut r) != 0
                    && rect(r) == self.bounds
                {
                    return true;
                }
                h = GetWindow(h, GW_HWNDNEXT);
            }
        }
        false
    }
    pub fn start(bounds: [i32; 4]) -> Result<Self, String> {
        // SAFETY: dedicated worker process; never change Rune's UI thread DPI context.
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let original = monitor(bounds)?;
        let bar = taskbar(bounds).ok_or("找不到副屏底部任务栏")?;
        let mut r: RECT = unsafe { std::mem::zeroed() };
        if unsafe { GetWindowRect(bar, &mut r) == 0 || IsWindowVisible(bar) == 0 }
            || r.top != original[3]
            || original[3] >= bounds[3]
        {
            return Err("副屏任务栏位置与预留工作区不匹配".into());
        }
        Ok(Self {
            bounds,
            original,
            bar: bar as usize,
            changed: false,
            hidden: false,
        })
    }
    fn set(&mut self, fill: bool) -> Result<(), String> {
        let current = monitor(self.bounds)?;
        let mut target = self.original;
        if fill {
            target[3] = self.bounds[3];
        }
        if current == target {
            return Ok(());
        }
        let mut full = self.original;
        full[3] = self.bounds[3];
        if current != self.original && !(self.changed && current == full) {
            return Err("工作区已由其他程序修改".into());
        }
        // SAFETY: RECT is four contiguous i32s; do not persist or broadcast to other monitors.
        if unsafe { SystemParametersInfoW(SPI_SETWORKAREA, 0, target.as_mut_ptr().cast(), 0) } == 0
        {
            return Err(std::io::Error::last_os_error().to_string());
        }
        self.changed = fill;
        if monitor(self.bounds)? != target {
            return Err("副屏工作区回读失败".into());
        }
        Ok(())
    }
    pub fn apply(&mut self, fill: bool) -> Result<(), String> {
        monitor(self.bounds)?;
        let bar = taskbar(self.bounds).ok_or("副屏任务栏已变化")?;
        if bar as usize != self.bar {
            return Err("副屏任务栏已重建".into());
        }
        // SAFETY: bar identity and screen bounds were verified above.
        unsafe {
            if IsWindowVisible(bar) != 0 {
                if ShowWindowAsync(bar, SW_HIDE) == 0 {
                    return Err("隐藏副屏任务栏失败".into());
                }
                self.hidden = true;
            }
        }
        self.set(fill)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.changed
            && let Err(e) = self.set(false)
        {
            eprintln!("restore: {e}");
        }
        if self.hidden
            && let Some(bar) = taskbar(self.bounds)
            && bar as usize == self.bar
        {
            unsafe {
                ShowWindowAsync(bar, SW_SHOWNA);
            }
        }
    }
}

struct Scan {
    bounds: [i32; 4],
    maximized: bool,
    fullscreen: bool,
}
unsafe extern "system" fn visit(h: HWND, data: LPARAM) -> i32 {
    // SAFETY: EnumWindows synchronously lends the Scan and a live window handle.
    unsafe {
        let scan = &mut *(data as *mut Scan);
        if h == GetShellWindow() {
            return 0;
        }
        if IsWindowVisible(h) == 0
            || IsIconic(h) != 0
            || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
        {
            return 1;
        }
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(h, &mut r) == 0 {
            return 1;
        }
        let [l, t, right, b] = scan.bounds;
        if r.left > l + 12
            || r.right < right - 12
            || r.top > t + 12
            || r.bottom < b - 200
            || r.left < l - 40
            || r.right > right + 40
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
        if IsZoomed(h) != 0 {
            scan.maximized = true;
            return 0;
        }
        if r.bottom >= b && r.top <= t && r.left <= l && r.right >= right {
            scan.fullscreen = true;
            return 0;
        }
        1
    }
}

pub fn observe(bounds: [i32; 4]) -> (bool, bool, Option<(i32, i32)>) {
    let mut scan = Scan {
        bounds,
        maximized: false,
        fullscreen: false,
    };
    let mut pt = POINT { x: 0, y: 0 };
    // SAFETY: pointers remain valid throughout both synchronous queries.
    unsafe {
        EnumWindows(Some(visit), (&mut scan as *mut Scan) as LPARAM);
        (
            scan.maximized,
            scan.fullscreen,
            (GetCursorPos(&mut pt) != 0).then_some((pt.x, pt.y)),
        )
    }
}
