//! 从 Windows 可执行文件 / .ico 文件 / AppsFolder 应用条目提取真实图标（RGBA8）。
//!
//! 这是工作区里唯一允许 unsafe 的 crate：所有 Win32 FFI 都局限在这里，并通过安全的
//! Rust 接口暴露给 `appdock-core` 与上层 UI。

#![allow(unsafe_code)]

#[cfg(windows)]
pub mod dock_windows;

#[cfg(windows)]
pub use win::{
    main_window_frame, main_window_scale, place_desktop_surface, register_main_window,
    restore_main_window_style, set_main_window_work_area,
};
#[cfg(not(windows))]
pub fn register_main_window(_raw: isize) {}
#[cfg(not(windows))]
pub fn main_window_frame() -> Option<[f32; 4]> {
    None
}
#[cfg(not(windows))]
pub fn main_window_scale() -> Option<f32> {
    None
}
#[cfg(not(windows))]
pub fn set_main_window_work_area(_rect: [i32; 4]) -> Result<(), String> {
    Err("仅支持 Windows".into())
}
#[cfg(not(windows))]
pub fn restore_main_window_style() -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
mod desktop;
#[cfg(windows)]
pub use desktop::maintain_surface;
#[cfg(all(windows, debug_assertions))]
pub use desktop::embed_console;

/// 提取出的图标：直通 alpha 的 sRGB RGBA8，行优先，自上而下。
#[derive(Clone, Debug)]
pub struct RgbaIcon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// 从 exe / dll / ico 文件里按资源索引提取指定尺寸的图标。
#[cfg(windows)]
pub fn extract_file_icon(path: &str, index: i32, size: u32) -> Option<RgbaIcon> {
    win::extract_file_icon(path, index, size)
}

/// 通过 `shell:AppsFolder\<app_id>` 提取 Store / UWP 或 StartApps 条目的图标。
#[cfg(windows)]
pub fn extract_shell_app_icon(app_id: &str, size: u32) -> Option<RgbaIcon> {
    win::extract_shell_app_icon(app_id, size)
}

/// Clears `WS_EX_TOPMOST` from this process's Rune main windows.
///
/// Returns the number of windows that were explicitly demoted to the normal z-order band.
/// AppDock's main window should follow the normal foreground z-order; only full-screen mode is
/// allowed to cover the desktop temporarily. A stale top-most bit can survive an external
/// always-on-top toggle or a window-manager state change, so callers can use this as a cheap
/// safeguard when leaving full screen or while showing the normal window.
#[cfg(windows)]
pub fn clear_own_topmost_windows() -> usize {
    win::clear_own_topmost_windows()
}

/// Applies the Windows shell and z-order presentation for this process's Rune main windows.
///
/// - `hide_from_taskbar`: sets `WS_EX_TOOLWINDOW` and clears `WS_EX_APPWINDOW` so the window is
///   hidden from both the taskbar and Alt+Tab.
/// - `bottom_most`: demotes the window to `HWND_BOTTOM` whenever `force_bottom` is true or no
///   window owned by this process is currently foreground.
///
/// Always clears `WS_EX_TOPMOST` so normal / tool / desktop windows never stay pinned above apps.
/// Returns the number of windows whose style or z-order was updated.
#[cfg(windows)]
pub fn apply_own_window_mode(
    hide_from_taskbar: bool,
    bottom_most: bool,
    force_bottom: bool,
) -> usize {
    win::apply_own_window_mode(hide_from_taskbar, bottom_most, force_bottom)
}

#[cfg(not(windows))]
pub fn clear_own_topmost_windows() -> usize {
    0
}

#[cfg(not(windows))]
pub fn apply_own_window_mode(
    _hide_from_taskbar: bool,
    _bottom_most: bool,
    _force_bottom: bool,
) -> usize {
    0
}

#[cfg(not(windows))]
pub fn extract_file_icon(_path: &str, _index: i32, _size: u32) -> Option<RgbaIcon> {
    None
}

#[cfg(not(windows))]
pub fn extract_shell_app_icon(_app_id: &str, _size: u32) -> Option<RgbaIcon> {
    None
}

#[cfg(windows)]
mod win {
    use super::RgbaIcon;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr::null_mut;

    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, ClientToScreen, DIB_RGB_COLORS, DeleteObject,
        GetDC, GetDIBits, GetObjectW, HBITMAP, HDC, ReleaseDC, ScreenToClient,
    };
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{
        SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_PIDL, SHGFI_SYSICONINDEX, SHGetFileInfoW,
        SHGetImageList, SHParseDisplayName,
    };
    use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetClientRect,
        GetForegroundWindow, GetIconInfo, GetParent, GetWindowLongPtrW, GetWindowLongW,
        GetWindowThreadProcessId, HICON, HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOP, ICONINFO,
        IsWindow, IsWindowVisible, PrivateExtractIconsW, SW_HIDE, SW_SHOW, SW_SHOWNA,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER,
        SetParent, SetWindowLongPtrW, SetWindowLongW, SetWindowPos, ShowWindow, WS_CAPTION,
        WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_MAXIMIZE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
        WS_THICKFRAME, WS_VISIBLE,
    };
    use windows_sys::core::GUID;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};

    static CLEARED_TOP_MOST: AtomicUsize = AtomicUsize::new(0);
    static APPLY_HIDE_TASKBAR: AtomicBool = AtomicBool::new(false);
    static APPLY_BOTTOM_MOST: AtomicBool = AtomicBool::new(false);
    static APPLY_FORCE_BOTTOM: AtomicBool = AtomicBool::new(false);
    static APPLIED_WINDOW_MODE: AtomicUsize = AtomicUsize::new(0);
    static MAIN_WINDOW: AtomicIsize = AtomicIsize::new(0);
    /// Restored GWL_STYLE for the normal application window (without WS_MAXIMIZE).
    static MAIN_STYLE: AtomicIsize = AtomicIsize::new(0);
    static WORKAREA_STYLE_ACTIVE: AtomicBool = AtomicBool::new(false);

    pub fn register_main_window(raw: isize) {
        MAIN_WINDOW.store(raw, Ordering::Relaxed);
        let hwnd = raw as HWND;
        // SAFETY: read the style of this process's freshly created main window only.
        if raw != 0 && unsafe { IsWindow(hwnd) } != 0 {
            // SAFETY: read-only style query on a live window owned by this process.
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as usize;
            MAIN_STYLE.store((style & !(WS_MAXIMIZE as usize)) as isize, Ordering::Relaxed);
        }
    }

    /// Host the main window as a child of Explorer's desktop (`Progman`/`WorkerW`) at the
    /// selected work area. This keeps AppDock visible when Windows shows the desktop (Win+D)
    /// while preserving the native taskbar. Restore with `restore_main_window_style`.
    pub fn set_main_window_work_area(rect: [i32; 4]) -> Result<(), String> {
        let hwnd = main_window().ok_or_else(|| "主窗口尚未就绪".to_string())?;
        let [x, y, w, h] = rect;
        let base = MAIN_STYLE.load(Ordering::Relaxed);
        if w <= 0 || h <= 0 || base == 0 {
            return Err("目标工作区无效".into());
        }
        let host = super::desktop::desktop_host()?;
        let mut pt = POINT { x, y };
        let mut client = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: read-only geometry queries on Explorer's desktop host and our window.
        unsafe {
            if ScreenToClient(host, &mut pt) == 0
                || GetClientRect(host, &mut client) == 0
                || pt.x < 0
                || pt.y < 0
                || pt.x + w > client.right
                || pt.y + h > client.bottom
            {
                return Err("Explorer 桌面未覆盖所选屏幕".into());
            }
        }
        let style = ((base as usize)
            & !(WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU
                | WS_MAXIMIZE | WS_POPUP) as usize)
            | (WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN) as usize;
        // SAFETY: only our own main window is reparented and resized; Explorer is not modified.
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);
            windows_sys::Win32::Foundation::SetLastError(0);
            SetParent(hwnd, host);
            if GetParent(hwnd) != host {
                return Err(std::io::Error::last_os_error().to_string());
            }
            if SetWindowPos(
                hwnd,
                HWND_TOP,
                pt.x,
                pt.y,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            ) == 0
            {
                return Err(std::io::Error::last_os_error().to_string());
            }
        }
        WORKAREA_STYLE_ACTIVE.store(true, Ordering::Relaxed);
        Ok(())
    }

    pub fn restore_main_window_style() -> Result<(), String> {
        if !WORKAREA_STYLE_ACTIVE.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        let hwnd = main_window().ok_or_else(|| "主窗口尚未就绪".to_string())?;
        let base = MAIN_STYLE.load(Ordering::Relaxed);
        if base == 0 {
            return Ok(());
        }
        // SAFETY: restore only this process's registered main window to a normal top-level window.
        unsafe {
            // SetParent(null) assigns the desktop window as parent while WS_CHILD is still set;
            // success returns the previous parent (our Explorer desktop host).
            windows_sys::Win32::Foundation::SetLastError(0);
            let previous = SetParent(hwnd, std::ptr::null_mut());
            if previous.is_null() && std::io::Error::last_os_error().raw_os_error() != Some(0) {
                return Err(std::io::Error::last_os_error().to_string());
            }
            SetWindowLongPtrW(hwnd, GWL_STYLE, base);
            if SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER
                    | SWP_FRAMECHANGED,
            ) == 0
            {
                return Err(std::io::Error::last_os_error().to_string());
            }
        }
        Ok(())
    }

    fn main_window() -> Option<HWND> {
        let raw = MAIN_WINDOW.load(Ordering::Relaxed);
        let hwnd = raw as HWND;
        // SAFETY: read-only validation of a handle registered by this process's own window callback.
        if raw == 0 || unsafe { IsWindow(hwnd) } == 0 {
            None
        } else {
            Some(hwnd)
        }
    }

    pub fn main_window_scale() -> Option<f32> {
        let hwnd = main_window()?;
        // SAFETY: read-only DPI query on a validated window owned by this process.
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        Some(if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 })
    }

    /// Current main-window content frame in top-down logical desktop points (`[x, y, w, h]`).
    pub fn main_window_frame() -> Option<[f32; 4]> {
        let hwnd = main_window()?;
        let scale = main_window_scale().unwrap_or(1.0).max(0.1);
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut origin = POINT { x: 0, y: 0 };
        // SAFETY: read-only geometry queries on a validated window owned by this process.
        unsafe {
            if GetClientRect(hwnd, &mut rect) == 0 || ClientToScreen(hwnd, &mut origin) == 0 {
                return None;
            }
        }
        Some([
            origin.x as f32 / scale,
            origin.y as f32 / scale,
            (rect.right - rect.left).max(1) as f32 / scale,
            (rect.bottom - rect.top).max(1) as f32 / scale,
        ])
    }

    pub(super) const SURFACE: *const u8 = c"AppDock.DesktopSurface".as_ptr().cast();

    /// The property belongs to this HWND's lifetime, including when Windows reuses its value.
    pub fn place_desktop_surface(raw: isize) -> Result<(), String> {
        use windows_sys::Win32::UI::WindowsAndMessaging::SetPropA;
        let hwnd = raw as HWND;
        let mut pid = 0;
        // SAFETY: only query the borrowed HWND; never change windows owned by another process.
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid != std::process::id() {
            return Err("独立桌面窗口已失效".into());
        }
        // SAFETY: constant property key, non-owning marker and no geometry changes.
        unsafe {
            if SetPropA(hwnd, SURFACE, hwnd) == 0
                || SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER) == 0
            {
                return Err(std::io::Error::last_os_error().to_string());
            }
        }
        Ok(())
    }

    unsafe extern "system" fn clear_topmost_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
        let own_pid = lparam as u32;
        let mut pid = 0u32;
        // SAFETY: `hwnd` is provided by EnumWindows; `pid` is a valid out pointer.
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid != own_pid {
            return 1;
        }
        let mut class_buf = [0u16; 64];
        // SAFETY: writes at most class_buf.len() UTF-16 units into the stack buffer.
        let len = unsafe { GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32) };
        if len <= 0 {
            return 1;
        }
        let class = String::from_utf16_lossy(&class_buf[..len as usize]);
        if class != "RuneWindow" {
            return 1;
        }
        // SAFETY: read-only query on a live top-level window.
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if ex_style & WS_EX_TOPMOST == 0 {
            return 1;
        }
        // SAFETY: demote only z-order; never move, resize, show, hide, or activate the window.
        let ok = unsafe {
            SetWindowPos(
                hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            )
        };
        if ok != 0 {
            CLEARED_TOP_MOST.fetch_add(1, Ordering::Relaxed);
        }
        1
    }

    pub fn clear_own_topmost_windows() -> usize {
        CLEARED_TOP_MOST.store(0, Ordering::Relaxed);
        let own_pid = std::process::id() as LPARAM;
        // SAFETY: enumerates top-level windows on this desktop; callback only queries and
        // demotes z-order for windows owned by the current process.
        unsafe { EnumWindows(Some(clear_topmost_proc), own_pid) };
        CLEARED_TOP_MOST.load(Ordering::Relaxed)
    }

    unsafe extern "system" fn apply_window_mode_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
        let own_pid = lparam as u32;
        let mut pid = 0u32;
        // SAFETY: `hwnd` is provided by EnumWindows; `pid` is a valid out pointer.
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid != own_pid {
            return 1;
        }
        let mut class_buf = [0u16; 64];
        // SAFETY: writes at most class_buf.len() UTF-16 units into the stack buffer.
        let len = unsafe { GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32) };
        if len <= 0 {
            return 1;
        }
        let class = String::from_utf16_lossy(&class_buf[..len as usize]);
        if class != "RuneWindow" {
            return 1;
        }

        // A secondary desktop has its own chrome, focus and placement policy.
        // SAFETY: EnumWindows supplied the HWND, and the property key is static.
        if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetPropA(hwnd, SURFACE) } == hwnd {
            return 1;
        }
        let hide_from_taskbar = APPLY_HIDE_TASKBAR.load(Ordering::Relaxed);
        let bottom_most = APPLY_BOTTOM_MOST.load(Ordering::Relaxed);
        let force_bottom = APPLY_FORCE_BOTTOM.load(Ordering::Relaxed);

        // SAFETY: read-only query on a live top-level window owned by this process.
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        let mut desired_ex = ex_style;
        if hide_from_taskbar {
            desired_ex |= WS_EX_TOOLWINDOW;
            desired_ex &= !WS_EX_APPWINDOW;
        } else {
            desired_ex |= WS_EX_APPWINDOW;
            desired_ex &= !WS_EX_TOOLWINDOW;
        }

        let style_changed = desired_ex != ex_style;
        let was_topmost = ex_style & WS_EX_TOPMOST != 0;
        let mut touched = false;

        if style_changed {
            // SAFETY: queries visibility and foreground state of our own top-level window.
            let visible = unsafe { IsWindowVisible(hwnd) } != 0;
            let fg = unsafe { GetForegroundWindow() };
            let was_fg = fg == hwnd;

            // On Windows 10/11, toggling WS_EX_TOOLWINDOW / WS_EX_APPWINDOW on an already visible
            // window does not reliably update the taskbar button and Alt+Tab entry unless the
            // window is briefly hidden and shown again.
            if visible {
                unsafe { ShowWindow(hwnd, SW_HIDE) };
            }
            unsafe { SetWindowLongW(hwnd, GWL_EXSTYLE, desired_ex as i32) };
            let insert_after = if bottom_most {
                HWND_BOTTOM
            } else {
                HWND_NOTOPMOST
            };
            unsafe {
                SetWindowPos(
                    hwnd,
                    insert_after,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE
                        | SWP_NOSIZE
                        | SWP_NOACTIVATE
                        | SWP_NOOWNERZORDER
                        | SWP_FRAMECHANGED,
                );
            }
            if visible {
                let show_cmd = if bottom_most || !was_fg {
                    SW_SHOWNA
                } else {
                    SW_SHOW
                };
                unsafe { ShowWindow(hwnd, show_cmd) };
            }
            touched = true;
        } else if was_topmost {
            let insert_after = if bottom_most {
                HWND_BOTTOM
            } else {
                HWND_NOTOPMOST
            };
            let ok = unsafe {
                SetWindowPos(
                    hwnd,
                    insert_after,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )
            };
            touched |= ok != 0;
        }

        if bottom_most {
            // SAFETY: read-only check whether the current foreground window belongs to our PID.
            let fg = unsafe { GetForegroundWindow() };
            let mut fg_pid = 0u32;
            if !fg.is_null() {
                unsafe { GetWindowThreadProcessId(fg, &mut fg_pid) };
            }
            if (force_bottom || fg_pid != own_pid) && !super::desktop::above_surfaces(hwnd) {
                let ok = unsafe {
                    SetWindowPos(
                        hwnd,
                        HWND_BOTTOM,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    )
                };
                touched |= ok != 0;
            }
        }

        if touched {
            APPLIED_WINDOW_MODE.fetch_add(1, Ordering::Relaxed);
        }
        1
    }

    pub fn apply_own_window_mode(
        hide_from_taskbar: bool,
        bottom_most: bool,
        force_bottom: bool,
    ) -> usize {
        APPLY_HIDE_TASKBAR.store(hide_from_taskbar, Ordering::Relaxed);
        APPLY_BOTTOM_MOST.store(bottom_most, Ordering::Relaxed);
        APPLY_FORCE_BOTTOM.store(force_bottom, Ordering::Relaxed);
        APPLIED_WINDOW_MODE.store(0, Ordering::Relaxed);
        let own_pid = std::process::id() as LPARAM;
        // SAFETY: enumerates top-level windows on this desktop; callback only mutates extended
        // window style / z-order for RuneWindow instances owned by the current process.
        unsafe { EnumWindows(Some(apply_window_mode_proc), own_pid) };
        APPLIED_WINDOW_MODE.load(Ordering::Relaxed)
    }

    const SHIL_JUMBO: i32 = 4;
    const ILD_TRANSPARENT: u32 = 1;
    const IID_IIMAGELIST: GUID = GUID {
        data1: 0x46EB_5926,
        data2: 0x582E,
        data3: 0x4017,
        data4: [0x9F, 0xDF, 0xE8, 0x99, 0x8D, 0xAA, 0x09, 0x50],
    };

    /// `IImageList::GetIcon` 在 COM vtable 里的槽位（IUnknown 3 + 7 个方法后）。
    const IMAGELIST_GET_ICON_SLOT: usize = 10;
    const IMAGELIST_RELEASE_SLOT: usize = 2;

    #[repr(C)]
    struct IImageListVtbl {
        slots: [usize; 11],
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn extract_file_icon(path: &str, index: i32, size: u32) -> Option<RgbaIcon> {
        if path.trim().is_empty() || size == 0 || size > 512 {
            return None;
        }
        let wide_path = wide(path);
        let mut hicon: HICON = null_mut();
        let mut icon_id: u32 = 0;
        let count = unsafe {
            PrivateExtractIconsW(
                wide_path.as_ptr(),
                index,
                size as i32,
                size as i32,
                &mut hicon,
                &mut icon_id,
                1,
                0,
            )
        };
        if count == 0 || hicon.is_null() {
            return None;
        }
        unsafe { hicon_to_rgba(hicon) }
    }

    pub fn extract_shell_app_icon(app_id: &str, _size: u32) -> Option<RgbaIcon> {
        if app_id.trim().is_empty() {
            return None;
        }
        let target = format!("shell:AppsFolder\\{app_id}");
        let wide_target = wide(&target);
        // 扫描线程没有初始化 COM；SHParseDisplayName / shell 图标提取需要 STA。
        let com_hr = unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32) };
        let com_ok = com_hr >= 0;
        let result = unsafe { shell_app_icon_inner(&wide_target) };
        if com_ok {
            unsafe { CoUninitialize() };
        }
        result
    }

    unsafe fn shell_app_icon_inner(wide_target: &[u16]) -> Option<RgbaIcon> {
        let mut pidl = null_mut();
        let hr = unsafe {
            SHParseDisplayName(wide_target.as_ptr(), null_mut(), &mut pidl, 0, null_mut())
        };
        if hr < 0 || pidl.is_null() {
            return None;
        }

        // 先拿到 shell 图像列表里的索引，优先取 Jumbo（256px）图标。
        let mut shfi: SHFILEINFOW = unsafe { zeroed() };
        let res = unsafe {
            SHGetFileInfoW(
                pidl as *const u16,
                0,
                &mut shfi,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_PIDL | SHGFI_SYSICONINDEX,
            )
        };
        if res != 0 {
            let mut list: *mut c_void = null_mut();
            let hr = unsafe {
                SHGetImageList(SHIL_JUMBO, &IID_IIMAGELIST, &mut list as *mut *mut c_void)
            };
            if hr >= 0 && !list.is_null() {
                let mut hicon: HICON = null_mut();
                let vtbl_ptr = unsafe { *(list as *const *const IImageListVtbl) };
                let vtable = unsafe { &*vtbl_ptr };
                let get_icon: unsafe extern "system" fn(*mut c_void, i32, u32, *mut HICON) -> i32 =
                    unsafe { std::mem::transmute(vtable.slots[IMAGELIST_GET_ICON_SLOT]) };
                let hr_icon = unsafe { get_icon(list, shfi.iIcon, ILD_TRANSPARENT, &mut hicon) };
                let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                    unsafe { std::mem::transmute(vtable.slots[IMAGELIST_RELEASE_SLOT]) };
                unsafe { release(list) };
                if hr_icon >= 0 && !hicon.is_null() {
                    unsafe { CoTaskMemFree(pidl as *const c_void) };
                    return unsafe { hicon_to_rgba(hicon) };
                }
            }
        }

        // 回退：常规大图标（32px）
        let mut shfi: SHFILEINFOW = unsafe { zeroed() };
        let res = unsafe {
            SHGetFileInfoW(
                pidl as *const u16,
                0,
                &mut shfi,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_PIDL | SHGFI_ICON | SHGFI_LARGEICON,
            )
        };
        unsafe { CoTaskMemFree(pidl as *const c_void) };
        if res == 0 || shfi.hIcon.is_null() {
            return None;
        }
        unsafe { hicon_to_rgba(shfi.hIcon) }
    }

    unsafe fn hicon_to_rgba(hicon: HICON) -> Option<RgbaIcon> {
        let mut info: ICONINFO = unsafe { zeroed() };
        let ok = unsafe { GetIconInfo(hicon, &mut info) };
        if ok == 0 {
            unsafe { DestroyIcon(hicon) };
            return None;
        }
        let result = unsafe { bitmap_to_rgba(info.hbmColor, info.hbmMask) };
        if !info.hbmColor.is_null() {
            unsafe { DeleteObject(info.hbmColor) };
        }
        if !info.hbmMask.is_null() {
            unsafe { DeleteObject(info.hbmMask) };
        }
        unsafe { DestroyIcon(hicon) };
        result
    }

    unsafe fn bitmap_to_rgba(color: HBITMAP, mask: HBITMAP) -> Option<RgbaIcon> {
        if color.is_null() {
            return None;
        }
        let mut bmp: BITMAP = unsafe { zeroed() };
        let got = unsafe {
            GetObjectW(
                color,
                size_of::<BITMAP>() as i32,
                &mut bmp as *mut _ as *mut c_void,
            )
        };
        if got == 0 {
            return None;
        }
        let w = bmp.bmWidth;
        let h = bmp.bmHeight;
        if w <= 0 || h <= 0 || w > 512 || h > 512 {
            return None;
        }
        let hdc: HDC = unsafe { GetDC(null_mut()) };
        if hdc.is_null() {
            return None;
        }
        let mut bi: BITMAPINFO = unsafe { zeroed() };
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        let lines = unsafe {
            GetDIBits(
                hdc,
                color,
                0,
                h as u32,
                buf.as_mut_ptr() as *mut c_void,
                &mut bi,
                DIB_RGB_COLORS,
            )
        };
        unsafe { ReleaseDC(null_mut(), hdc) };
        if lines == 0 {
            return None;
        }

        let mut any_alpha = false;
        for px in buf.chunks_exact_mut(4) {
            px.swap(0, 2); // BGRA -> RGBA
            if px[3] != 0 {
                any_alpha = true;
            }
        }
        if !any_alpha {
            // 32 位 BMP 图标没有 alpha 通道时，用 AND mask 还原透明区域。
            if let Some(transparent) = unsafe { read_mask(mask, w, h) } {
                for (i, px) in buf.chunks_exact_mut(4).enumerate() {
                    px[3] = if transparent.get(i).copied().unwrap_or(false) {
                        0
                    } else {
                        255
                    };
                }
            } else {
                for px in buf.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
        }
        Some(RgbaIcon {
            width: w as u32,
            height: h as u32,
            rgba: buf,
        })
    }

    /// AND mask 中 1 表示透明（屏幕保持原样），0 表示绘制颜色。
    unsafe fn read_mask(mask: HBITMAP, w: i32, h: i32) -> Option<Vec<bool>> {
        if mask.is_null() {
            return None;
        }
        let mut bmp: BITMAP = unsafe { zeroed() };
        let got = unsafe {
            GetObjectW(
                mask,
                size_of::<BITMAP>() as i32,
                &mut bmp as *mut _ as *mut c_void,
            )
        };
        if got == 0 {
            return None;
        }
        let hdc = unsafe { GetDC(null_mut()) };
        if hdc.is_null() {
            return None;
        }
        let mut bi: BITMAPINFO = unsafe { zeroed() };
        bi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 1;
        bi.bmiHeader.biCompression = BI_RGB;
        let stride = (((w + 31) / 32) * 4) as usize;
        let mut raw = vec![0u8; stride * h as usize];
        let lines = unsafe {
            GetDIBits(
                hdc,
                mask,
                0,
                h as u32,
                raw.as_mut_ptr() as *mut c_void,
                &mut bi,
                DIB_RGB_COLORS,
            )
        };
        unsafe { ReleaseDC(null_mut(), hdc) };
        if lines == 0 {
            return None;
        }
        let mut out = vec![false; (w as usize) * (h as usize)];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let byte = raw[y * stride + x / 8];
                out[y * (w as usize) + x] = (byte >> (7 - (x % 8))) & 1 == 1;
            }
        }
        Some(out)
    }
}
