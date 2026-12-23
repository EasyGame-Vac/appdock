//! 本机已安装软件采集（Windows）。
//!
//! 数据来源：
//! 1. 注册表 `Uninstall` 项（HKLM 64/32 位视图 + HKCU）
//! 2. 开始菜单快捷方式（解析 `.lnk` 目标用于启动与补充未登记的软件）
//! 3. `Get-StartApps`（补充 Store / UWP 应用与开始菜单入口）

use crate::data::AppItem;

/// 采集本机已安装软件。非 Windows 平台返回错误。
pub fn scan_installed() -> Result<Vec<AppItem>, String> {
    #[cfg(windows)]
    {
        imp::scan_windows()
    }
    #[cfg(not(windows))]
    {
        Err("当前版本仅支持 Windows 本机扫描".into())
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::path::Path;
    use std::process::Command;

    use serde_json::Value;
    use winreg::RegKey;
    use winreg::enums::*;

    use crate::data::{AppSource, Launch, apply_icon_theme, apply_theme, classify, hash64};

    const UNINSTALL_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

    const PS_SCAN: &str = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$ErrorActionPreference = 'SilentlyContinue'
$wsh = New-Object -ComObject WScript.Shell
$shortcuts = @()
foreach ($dir in @("$env:APPDATA\Microsoft\Windows\Start Menu\Programs", "$env:ProgramData\Microsoft\Windows\Start Menu\Programs")) {
  if (Test-Path -LiteralPath $dir) {
    Get-ChildItem -LiteralPath $dir -Recurse -Filter *.lnk -ErrorAction SilentlyContinue | ForEach-Object {
      try {
        $sc = $wsh.CreateShortcut($_.FullName)
        if ($sc.TargetPath) {
          $shortcuts += [pscustomobject]@{
            name = $_.BaseName
            target = [string]$sc.TargetPath
            args = [string]$sc.Arguments
            icon = [string]$sc.IconLocation
          }
        }
      } catch {}
    }
  }
}
$startApps = @()
try {
  Get-StartApps | ForEach-Object {
    $startApps += [pscustomobject]@{ name = [string]$_.Name; appId = [string]$_.AppID }
  }
} catch {}
@{
  shortcuts = @($shortcuts)
  startApps = @($startApps)
} | ConvertTo-Json -Depth 4 -Compress
"#;

    struct ShortcutInfo {
        name: String,
        target: String,
        args: String,
        icon: String,
    }

    struct StartAppInfo {
        name: String,
        app_id: String,
    }

    #[derive(Default)]
    struct Inventory {
        shortcuts: Vec<ShortcutInfo>,
        start_apps: Vec<StartAppInfo>,
    }

    pub fn scan_windows() -> Result<Vec<AppItem>, String> {
        let mut apps = scan_registry();
        if apps.is_empty() {
            return Err("没有从注册表读取到已安装软件".into());
        }
        let inv = run_powershell_inventory()?;
        let consumed = merge_shortcuts(&mut apps, &inv.shortcuts);
        merge_start_apps(&mut apps, &inv.start_apps, &consumed);
        for app in &mut apps {
            app.category = classify(&app.name, &app.publisher, app.source);
            apply_theme(app);
        }
        apps.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        apply_real_icons(&mut apps);
        Ok(apps)
    }

    /// 图标提取尺寸：卡片 30pt、Hero 80pt，96px 足够清晰且每张只占 ~36KB。
    const ICON_PX: u32 = 96;

    fn expand_env_path(path: &str) -> String {
        if !path.contains('%') {
            return path.to_string();
        }
        let mut out = String::with_capacity(path.len());
        let mut rest = path;
        while let Some(start) = rest.find('%') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let Some(end) = after.find('%') else {
                out.push_str(&rest[start..]);
                return out;
            };
            let var = &after[..end];
            match std::env::var(var) {
                Ok(val) => out.push_str(&val),
                Err(_) => {
                    out.push('%');
                    out.push_str(var);
                    out.push('%');
                }
            }
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        out
    }

    fn apply_real_icons(apps: &mut [AppItem]) {
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(1, 6);
        if apps.len() < 24 || threads <= 1 {
            apply_real_icons_chunk(apps);
            return;
        }
        let chunk = apps.len().div_ceil(threads);
        std::thread::scope(|scope| {
            for slice in apps.chunks_mut(chunk) {
                scope.spawn(move || apply_real_icons_chunk(slice));
            }
        });
    }

    fn apply_real_icons_chunk(apps: &mut [AppItem]) {
        use std::collections::HashMap;

        type Cached = Option<appdock_icons::RgbaIcon>;
        let mut file_cache: HashMap<(String, i32), Cached> = HashMap::new();
        let mut shell_cache: HashMap<String, Cached> = HashMap::new();

        for app in apps.iter_mut() {
            let mut icon: Cached = None;

            // 1) DisplayIcon / 快捷方式 IconLocation
            let icon_path = expand_env_path(app.icon_source.trim());
            if !icon_path.is_empty() && Path::new(&icon_path).exists() {
                let key = (icon_path.to_lowercase(), app.icon_index);
                icon = match file_cache.get(&key) {
                    Some(cached) => cached.clone(),
                    None => {
                        let extracted =
                            appdock_icons::extract_file_icon(&icon_path, app.icon_index, ICON_PX);
                        file_cache.insert(key, extracted.clone());
                        extracted
                    }
                };
            }

            // 2) 启动入口 exe 自带的图标
            if icon.is_none()
                && let Some(Launch::Exe { path, .. }) = &app.launch
            {
                let launch_path = expand_env_path(path.trim());
                if Path::new(&launch_path).is_file() {
                    let key = (launch_path.to_lowercase(), 0);
                    icon = match file_cache.get(&key) {
                        Some(cached) => cached.clone(),
                        None => {
                            let extracted =
                                appdock_icons::extract_file_icon(&launch_path, 0, ICON_PX);
                            file_cache.insert(key, extracted.clone());
                            extracted
                        }
                    };
                }
            }

            // 3) Store / UWP 等 AppsFolder 应用
            if icon.is_none()
                && let Some(Launch::ShellApp { app_id }) = &app.launch
            {
                icon = match shell_cache.get(app_id) {
                    Some(cached) => cached.clone(),
                    None => {
                        let extracted = appdock_icons::extract_shell_app_icon(app_id, ICON_PX);
                        shell_cache.insert(app_id.clone(), extracted.clone());
                        extracted
                    }
                };
            }

            if let Some(icon) = icon
                && icon.width > 0
                && icon.height > 0
                && icon.rgba.len() == (icon.width as usize) * (icon.height as usize) * 4
            {
                app.icon_image = Some(crate::data::IconImage {
                    width: icon.width,
                    height: icon.height,
                    rgba: icon.rgba.into(),
                });
            }

            // 主色 / 背景色由真实图标决定
            if app.icon_image.is_some() {
                apply_icon_theme(app);
            }
        }
    }

    /* ---------------- 注册表 ---------------- */

    fn scan_registry() -> Vec<AppItem> {
        let mut by_name: HashMap<String, AppItem> = HashMap::new();
        let roots: [(RegKey, u32); 4] = [
            (
                RegKey::predef(HKEY_LOCAL_MACHINE),
                KEY_READ | KEY_WOW64_64KEY,
            ),
            (
                RegKey::predef(HKEY_LOCAL_MACHINE),
                KEY_READ | KEY_WOW64_32KEY,
            ),
            (
                RegKey::predef(HKEY_CURRENT_USER),
                KEY_READ | KEY_WOW64_64KEY,
            ),
            (
                RegKey::predef(HKEY_CURRENT_USER),
                KEY_READ | KEY_WOW64_32KEY,
            ),
        ];

        for (root, flags) in roots {
            let Ok(uninstall) = root.open_subkey_with_flags(UNINSTALL_KEY, flags) else {
                continue;
            };
            for sub_name in uninstall.enum_keys().flatten() {
                let Ok(sub) = uninstall.open_subkey_with_flags(&sub_name, flags) else {
                    continue;
                };
                let Some(entry) = read_entry(&sub) else {
                    continue;
                };
                let key = entry.name.to_lowercase();
                match by_name.get_mut(&key) {
                    Some(existing) => merge_app(existing, entry),
                    None => {
                        by_name.insert(key, entry);
                    }
                }
            }
        }
        by_name.into_values().collect()
    }

    fn read_entry(sub: &RegKey) -> Option<AppItem> {
        let name = get_str(sub, "DisplayName")?;
        let lower = name.to_lowercase();
        if is_noise_name(&lower) {
            return None;
        }
        if get_u32(sub, "SystemComponent").unwrap_or(0) != 0 {
            return None;
        }
        if get_str(sub, "ParentKeyName").is_some() || get_str(sub, "ParentDisplayName").is_some() {
            return None;
        }
        if let Some(rt) = get_str(sub, "ReleaseType") {
            let rtl = rt.to_lowercase();
            if rtl.contains("update")
                || rtl.contains("hotfix")
                || rtl.contains("security")
                || rt.contains("更新")
                || rt.contains("补丁")
            {
                return None;
            }
        }

        let uninstall = get_str(sub, "UninstallString").unwrap_or_default();
        let quiet = get_str(sub, "QuietUninstallString").unwrap_or_default();
        let mut install_dir = get_str(sub, "InstallLocation")
            .unwrap_or_default()
            .trim_matches('"')
            .trim()
            .to_string();
        let icon_raw = get_str(sub, "DisplayIcon").unwrap_or_default();
        let (mut icon_path, mut icon_index) = parse_icon_spec(&icon_raw);
        if install_dir.is_empty() && !uninstall.is_empty() {
            let exe = command_path(&uninstall);
            if let Some(parent) = Path::new(&exe).parent() {
                let dir = parent.to_string_lossy().trim().to_string();
                if !dir.is_empty() && Path::new(&dir).is_dir() {
                    install_dir = dir;
                }
            }
        }
        if icon_path.is_empty() && !install_dir.is_empty() {
            // 部分游戏（如 WeGame rail 安装）只在 UninstallString 提供安装目录，
            // 没有 DisplayIcon / InstallLocation；从目录内已知图标文件兜底提取。
            let root = Path::new(&install_dir);
            let candidates = [
                root.join("WeGameLauncher").join("game").join("game.ico"),
                root.join("WeGameLauncher")
                    .join("tpf_ui")
                    .join("res")
                    .join("app.ico"),
                root.join("game.ico"),
                root.join("app.ico"),
            ];
            if let Some(found) = candidates.iter().find(|path| path.is_file()) {
                icon_path = found.to_string_lossy().into_owned();
                icon_index = 0;
            }
        }
        if uninstall.is_empty()
            && quiet.is_empty()
            && install_dir.is_empty()
            && icon_path.is_empty()
        {
            return None;
        }

        let publisher = get_str(sub, "Publisher").unwrap_or_default();
        let version = get_str(sub, "DisplayVersion").unwrap_or_default();
        let install_date = get_str(sub, "InstallDate").unwrap_or_default();
        let size_mb = get_u32(sub, "EstimatedSize")
            .filter(|kb| *kb > 0)
            .map(|kb| (kb as u64).div_ceil(1024).max(1));

        let launch = if plausible_launch_exe(&icon_path) {
            Some(Launch::Exe {
                path: icon_path.clone(),
                args: String::new(),
            })
        } else {
            None
        };

        let id = format!(
            "reg-{:016x}",
            hash64(&format!("registry:{}", name.to_lowercase()))
        );
        let mut item = AppItem::new_base(id, name, AppSource::Registry);
        item.publisher = publisher;
        item.version = version;
        item.install_dir = install_dir;
        item.uninstall = uninstall;
        item.quiet_uninstall = quiet;
        item.install_date = install_date;
        item.size_mb = size_mb;
        item.launch = launch;
        item.icon_source = icon_path;
        item.icon_index = icon_index;
        Some(item)
    }

    /// `DisplayIcon` 指向的 exe 只有在不是卸载器/安装器时才当作启动入口。
    fn plausible_launch_exe(path: &str) -> bool {
        let lower = path.to_lowercase();
        if !lower.ends_with(".exe") || !Path::new(path).is_file() {
            return false;
        }
        let fname = lower.rsplit('\\').next().unwrap_or(&lower);
        !(fname.starts_with("unins")
            || fname.contains("uninstall")
            || fname.starts_with("setup")
            || fname == "install.exe"
            || fname.starts_with("update")
            || fname.contains("updater")
            || fname.starts_with("repair")
            || fname.contains("crashreport")
            || fname.contains("crashpad")
            || fname == "msiexec.exe"
            || fname == "rundll32.exe"
            || fname.starts_with("vc_redist")
            || fname.starts_with("dotnet"))
    }

    fn is_noise_name(lower: &str) -> bool {
        if lower.starts_with("update for ")
            || lower.starts_with("security update")
            || lower.starts_with("hotfix")
            || lower.contains("servicing stack")
            || lower.contains("update health tools")
            || lower.contains("update for windows")
            || (lower.contains("适用于 windows") && lower.contains("更新"))
        {
            return true;
        }
        if let Some(rest) = lower.strip_prefix("kb") {
            if rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return true;
            }
        }
        false
    }

    fn clean_reg_string(s: &str) -> String {
        let head = s.split('\0').next().unwrap_or("");
        head.chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .to_string()
    }

    fn get_str(key: &RegKey, name: &str) -> Option<String> {
        key.get_value::<String, _>(name)
            .ok()
            .map(|s| clean_reg_string(&s))
            .filter(|s| !s.is_empty())
    }

    fn get_u32(key: &RegKey, name: &str) -> Option<u32> {
        key.get_value::<u32, _>(name).ok().or_else(|| {
            key.get_value::<String, _>(name)
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
        })
    }

    /// 解析 `UninstallString` / 命令字符串中的可执行文件路径（支持引号与尾随参数）。
    fn command_path(raw: &str) -> String {
        let text = raw.trim();
        if text.is_empty() {
            return String::new();
        }
        if let Some(rest) = text.strip_prefix('"')
            && let Some((path, _)) = rest.split_once('"')
        {
            return path.trim().to_string();
        }
        if Path::new(text).is_file() {
            return text.trim_matches('"').trim().to_string();
        }
        if let Some(idx) = text.to_ascii_lowercase().find(".exe") {
            return text[..idx + 4].trim_matches('"').trim().to_string();
        }
        text.trim_matches('"').trim().to_string()
    }

    /// 解析 `DisplayIcon` / `IconLocation`：返回（路径，图标索引），支持引号与 `,-123` 形式。
    fn parse_icon_spec(raw: &str) -> (String, i32) {
        let mut s = raw.trim().trim_matches('"').trim();
        let mut index = 0i32;
        if let Some(idx) = s.rfind(',') {
            let tail = s[idx + 1..].trim();
            if let Ok(n) = tail.parse::<i32>() {
                index = n;
                s = s[..idx].trim();
            }
        }
        (s.trim().trim_matches('"').trim().to_string(), index)
    }

    fn merge_app(dst: &mut AppItem, src: AppItem) {
        macro_rules! fill {
            ($field:ident) => {
                if dst.$field.is_empty() && !src.$field.is_empty() {
                    dst.$field = src.$field.clone();
                }
            };
        }
        fill!(publisher);
        fill!(version);
        fill!(install_dir);
        fill!(uninstall);
        fill!(quiet_uninstall);
        fill!(install_date);
        if dst.icon_source.is_empty() && !src.icon_source.is_empty() {
            dst.icon_source = src.icon_source.clone();
            dst.icon_index = src.icon_index;
        }
        if dst.launch.is_none() {
            dst.launch = src.launch;
        }
        if src.size_mb.unwrap_or(0) > dst.size_mb.unwrap_or(0) {
            dst.size_mb = src.size_mb;
        }
    }

    /* ---------------- PowerShell：快捷方式 + Get-StartApps ---------------- */

    fn run_powershell_inventory() -> Result<Inventory, String> {
        use std::os::windows::process::CommandExt;

        let encoded = encode_utf16_base64(PS_SCAN);
        let output = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-EncodedCommand",
                &encoded,
            ])
            .stdin(std::process::Stdio::null())
            .creation_flags(0x0800_0000)
            .output()
            .map_err(|e| format!("无法调用 PowerShell 扫描开始菜单与 Store 应用：{e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail: String = stderr.trim().chars().take(180).collect();
            return Err(if detail.is_empty() {
                format!(
                    "PowerShell 扫描开始菜单失败（退出码 {}）",
                    output.status.code().unwrap_or(-1)
                )
            } else {
                format!("PowerShell 扫描开始菜单失败：{detail}")
            });
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let text = stdout.trim().trim_start_matches('\u{feff}');
        let value: Value =
            serde_json::from_str(text).map_err(|e| format!("解析开始菜单扫描结果失败：{e}"))?;

        let mut inv = Inventory::default();
        for item in array_of(value.get("shortcuts")) {
            let name = str_prop(item, "name");
            let target = str_prop(item, "target");
            if name.is_empty() || target.is_empty() {
                continue;
            }
            inv.shortcuts.push(ShortcutInfo {
                name,
                target,
                args: str_prop(item, "args"),
                icon: str_prop(item, "icon"),
            });
        }
        for item in array_of(value.get("startApps")) {
            let name = str_prop(item, "name");
            let app_id = str_prop(item, "appId");
            if name.is_empty() || app_id.is_empty() {
                continue;
            }
            inv.start_apps.push(StartAppInfo { name, app_id });
        }
        Ok(inv)
    }

    fn array_of(value: Option<&Value>) -> Vec<&Value> {
        match value {
            Some(Value::Array(items)) => items.iter().collect(),
            Some(Value::Object(_)) => vec![value.unwrap()],
            _ => Vec::new(),
        }
    }

    fn str_prop(value: &Value, key: &str) -> String {
        value
            .get(key)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string()
    }

    fn encode_utf16_base64(script: &str) -> String {
        let mut bytes = Vec::with_capacity(script.len() * 2);
        for unit in script.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push(if chunk.len() > 1 {
                TABLE[((n >> 6) & 63) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                TABLE[(n & 63) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    /* ---------------- 合并快捷方式 ---------------- */

    fn merge_shortcuts(apps: &mut Vec<AppItem>, shortcuts: &[ShortcutInfo]) -> HashSet<String> {
        let mut consumed: HashSet<String> = HashSet::new();
        let mut names: HashSet<String> = apps.iter().map(|a| normalize_name(&a.name)).collect();
        let mut targets: HashSet<String> = HashSet::new();
        for app in apps.iter() {
            if let Some(Launch::Exe { path, .. }) = &app.launch {
                targets.insert(norm_path(path));
            }
        }

        for sc in shortcuts {
            let name = sc.name.trim().trim_matches('"').trim().to_string();
            let target = sc.target.trim().trim_matches('"').trim().to_string();
            if name.is_empty() || target.is_empty() {
                continue;
            }
            let name_l = name.to_lowercase();
            let target_l = norm_path(&target);
            if shortcut_helper(&name_l, &target_l) || !is_executable_target(&target) {
                continue;
            }
            let target_exists = Path::new(&target).is_file();

            // 1) 注册表应用匹配：目标位于安装目录下 > 名称完全一致 > 名称前缀/后缀包含
            let mut matched: Option<usize> = None;
            let mut best_score = 0usize;
            for (idx, app) in apps.iter().enumerate() {
                if app.source != AppSource::Registry {
                    continue;
                }
                let dir = norm_path(&app.install_dir);
                if valid_install_dir(&dir) && target_l.starts_with(&format!("{dir}\\")) {
                    let score = dir.len();
                    if score > best_score {
                        best_score = score;
                        matched = Some(idx);
                    }
                }
            }
            if matched.is_none() {
                let norm = normalize_name(&name);
                if !norm.is_empty() {
                    matched = apps.iter().position(|a| {
                        a.source == AppSource::Registry && normalize_name(&a.name) == norm
                    });
                }
            }
            if matched.is_none() && target_exists {
                let norm = normalize_name(&name);
                if norm.chars().count() >= 6 {
                    matched = apps.iter().position(|a| {
                        if a.source != AppSource::Registry || a.launch.is_some() {
                            return false;
                        }
                        let an = normalize_name(&a.name);
                        an.chars().count() >= 6 && (an.starts_with(&norm) || an.ends_with(&norm))
                    });
                }
            }
            if let Some(idx) = matched {
                if let Some(app) = apps.get_mut(idx) {
                    if app.launch.is_none() && target_exists {
                        app.launch = Some(Launch::Exe {
                            path: target.clone(),
                            args: sc.args.clone(),
                        });
                    }
                    if app.icon_source.is_empty() && !sc.icon.is_empty() {
                        let (icon_path, icon_index) = parse_icon_spec(&sc.icon);
                        app.icon_source = icon_path;
                        app.icon_index = icon_index;
                    }
                    consumed.insert(name_l);
                }
                continue;
            }

            // 2) 未匹配注册表条目：作为开始菜单里的独立/便携软件加入
            if !target_exists || targets.contains(&target_l) {
                consumed.insert(name_l);
                continue;
            }
            let norm = normalize_name(&name);
            if norm.is_empty() || names.contains(&norm) {
                consumed.insert(name_l);
                continue;
            }
            let id = format!(
                "lnk-{:016x}",
                hash64(&format!("shortcut:{name_l}:{target_l}"))
            );
            let mut item = AppItem::new_base(id, name.clone(), AppSource::StartMenu);
            item.install_dir = Path::new(&target)
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            item.launch = Some(Launch::Exe {
                path: target.clone(),
                args: sc.args.clone(),
            });
            if sc.icon.trim().is_empty() {
                item.icon_source = target.clone();
                item.icon_index = 0;
            } else {
                let (icon_path, icon_index) = parse_icon_spec(&sc.icon);
                item.icon_source = icon_path;
                item.icon_index = icon_index;
            }
            apps.push(item);
            targets.insert(target_l);
            names.insert(norm);
            consumed.insert(name_l);
        }
        consumed
    }

    fn is_executable_target(target: &str) -> bool {
        let t = target.to_lowercase();
        t.ends_with(".exe") || t.ends_with(".bat") || t.ends_with(".cmd") || t.ends_with(".com")
    }

    fn shortcut_helper(name_l: &str, target_l: &str) -> bool {
        const BAD_NAMES: &[&str] = &[
            "uninstall",
            "卸载",
            "help",
            "帮助",
            "readme",
            "自述",
            "website",
            "官网",
            "网站",
            "文档",
            "manual",
            "faq",
            "frequently asked",
            "documentation",
            "support",
            "report a problem",
            "问题反馈",
            "使用问题反馈",
            "反馈",
            "learn more",
            "tutorial",
            "教程",
            "修复",
            "repair",
            "更新",
            "update",
            "license",
            "许可",
            "release notes",
            "官方网站",
        ];
        if BAD_NAMES.iter().any(|w| name_l.contains(w)) {
            return true;
        }
        let fname = target_l.rsplit('\\').next().unwrap_or(target_l);
        fname.starts_with("unins")
            || fname.starts_with("uninstall")
            || fname.contains("uninstall")
            || fname.starts_with("setup")
            || fname.starts_with("update")
            || fname.contains("updater")
            || fname.starts_with("repair")
            || fname.contains("crashreport")
            || fname.contains("crashpad")
            || fname.contains("crashhandler")
            || fname.contains("bugreporter")
            || fname.contains("feedback")
            || fname == "hh.exe"
            || fname == "msiexec.exe"
            || fname.ends_with(".chm")
            || fname.ends_with(".url")
            || fname.ends_with(".txt")
            || fname.ends_with(".pdf")
    }

    fn norm_path(path: &str) -> String {
        path.trim()
            .trim_matches('"')
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    }

    fn valid_install_dir(dir: &str) -> bool {
        dir.len() >= 6
            && !dir.ends_with(":\\")
            && dir != "c:\\program files"
            && dir != "c:\\program files (x86)"
            && !dir.contains('%')
    }

    /* ---------------- 合并 Get-StartApps（Store / UWP 与开始菜单入口） ---------------- */

    fn merge_start_apps(
        apps: &mut Vec<AppItem>,
        start_apps: &[StartAppInfo],
        consumed: &HashSet<String>,
    ) {
        let mut names: HashSet<String> = apps.iter().map(|a| normalize_name(&a.name)).collect();
        for name in consumed {
            names.insert(normalize_name(name));
        }
        let mut app_ids: HashSet<String> = HashSet::new();

        for sa in start_apps {
            let name = sa.name.trim().to_string();
            let app_id = sa.app_id.trim().to_string();
            if name.is_empty() || app_id.is_empty() {
                continue;
            }
            // Win32 的 Get-StartApps 条目（AppID 形如 `{GUID}\...\app.exe`）与开始菜单
            // 快捷方式重复，只保留 Store/UWP 应用（AppID 含 `!`）。
            if !app_id.contains('!') {
                continue;
            }
            let name_l = name.to_lowercase();
            let app_id_l = app_id.to_lowercase();
            if start_app_helper(&name_l, &app_id_l) {
                continue;
            }
            let norm = normalize_name(&name);
            if norm.is_empty() || names.contains(&norm) || !app_ids.insert(app_id_l) {
                continue;
            }
            let source = AppSource::StoreApp;
            let id = format!(
                "apps-{:016x}",
                hash64(&format!("startapp:{}", app_id.to_lowercase()))
            );
            let mut item = AppItem::new_base(id, name, source);
            item.launch = Some(Launch::ShellApp { app_id });
            apps.push(item);
            names.insert(norm);
        }
    }

    fn start_app_helper(name_l: &str, app_id_l: &str) -> bool {
        const BAD_NAMES: &[&str] = &[
            "uninstall",
            "卸载",
            "help",
            "帮助",
            "readme",
            "自述",
            "website",
            "官网",
            "文档",
            "manual",
            "修复",
            "repair",
            "更新",
            "update",
            "license",
            "许可",
            "release notes",
        ];
        if BAD_NAMES.iter().any(|w| name_l.contains(w)) {
            return true;
        }
        app_id_l.contains(".chm")
            || app_id_l.contains(".hlp")
            || app_id_l.contains(".url")
            || app_id_l.contains("readme")
            || app_id_l.contains("help")
    }

    fn normalize_name(name: &str) -> String {
        name.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(|c| c.to_lowercase())
            .collect()
    }
}
