//! 读取当前 Windows 桌面壁纸路径（不读取图片内容，解码交给调用方）。

use std::path::PathBuf;

/// 当前用户设置的桌面壁纸文件（注册表 `HKCU\Control Panel\Desktop\WallPaper`）。
/// 若未设置或文件不可访问返回 `None`。
pub fn system_wallpaper_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        use winreg::RegKey;
        use winreg::enums::HKEY_CURRENT_USER;

        let desktop = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Control Panel\\Desktop")
            .ok()?;
        let raw: String = desktop.get_value("WallPaper").unwrap_or_default();
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// Windows 将当前壁纸（含幻灯片 / Windows 聚焦）转码后的缓存文件，
/// 作为 `WallPaper` 注册表值缺失或文件不存在时的兜底。
pub fn transcoded_wallpaper_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let appdata = std::env::var_os("APPDATA")?;
        let path = PathBuf::from(appdata)
            .join("Microsoft\\Windows\\Themes\\TranscodedWallpaper");
        if path.is_file() {
            return Some(path);
        }
    }
    None
}
