//! 软件扫描结果缓存：启动首帧同步恢复上次桌面 / 软件库，后台扫描完成后再覆盖校正。
//!
//! 文件为单文件二进制格式：8 字节魔数 + 4 字节元数据长度（LE u32）+ JSON 元数据 + 连续 RGBA 图标区。
//! 图标放在 JSON 外面，避免把数 MB 像素做 base64 / 数字数组导致启动解析变慢。

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::data::{AppItem, AppSource, CATEGORIES, IconImage, Launch, Palette, Pattern};

const MAGIC: &[u8; 8] = b"ADKSCN01";
const HEADER_LEN: usize = 12;
const MAX_META_BYTES: usize = 16 * 1024 * 1024;
const MAX_CACHE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ICON_DIM: u32 = 1024;

#[derive(Serialize, Deserialize)]
struct CachedIcon {
    width: u32,
    height: u32,
    len: u64,
}

#[derive(Serialize, Deserialize)]
struct CachedApp {
    id: String,
    name: String,
    publisher: String,
    version: String,
    category: String,
    source: AppSource,
    install_dir: String,
    uninstall: String,
    quiet_uninstall: String,
    install_date: String,
    size_mb: Option<u64>,
    launch: Option<Launch>,
    icon_source: String,
    icon_index: i32,
    icon_image: Option<CachedIcon>,
    art: Palette,
    pattern: Pattern,
    accent_a: u32,
    accent_b: u32,
    icon: [u32; 2],
    icon_fg: u32,
    watermark: String,
}

/// 保存当前完整扫描结果；失败时返回可读原因，由调用方决定提示方式。
pub fn save(path: &Path, items: &[AppItem]) -> Result<(), String> {
    let mut meta = Vec::with_capacity(items.len());
    let mut icon_bytes: Vec<u8> = Vec::new();

    for item in items {
        let mut cached_icon = None;
        if let Some(image) = &item.icon_image {
            let expected = (image.width as usize)
                .checked_mul(image.height as usize)
                .and_then(|pixels| pixels.checked_mul(4));
            if image.width > 0
                && image.height > 0
                && image.width <= MAX_ICON_DIM
                && image.height <= MAX_ICON_DIM
                && expected == Some(image.rgba.len())
            {
                let len = u64::try_from(image.rgba.len())
                    .map_err(|_| "图标数据长度超出缓存格式范围".to_string())?;
                icon_bytes.extend_from_slice(&image.rgba);
                cached_icon = Some(CachedIcon {
                    width: image.width,
                    height: image.height,
                    len,
                });
            }
        }
        meta.push(CachedApp {
            id: item.id.clone(),
            name: item.name.clone(),
            publisher: item.publisher.clone(),
            version: item.version.clone(),
            category: item.category.to_string(),
            source: item.source,
            install_dir: item.install_dir.clone(),
            uninstall: item.uninstall.clone(),
            quiet_uninstall: item.quiet_uninstall.clone(),
            install_date: item.install_date.clone(),
            size_mb: item.size_mb,
            launch: item.launch.clone(),
            icon_source: item.icon_source.clone(),
            icon_index: item.icon_index,
            icon_image: cached_icon,
            art: item.art,
            pattern: item.pattern,
            accent_a: item.accent_a,
            accent_b: item.accent_b,
            icon: item.icon,
            icon_fg: item.icon_fg,
            watermark: item.watermark.clone(),
        });
    }

    let meta_json = serde_json::to_vec(&meta)
        .map_err(|e| format!("无法序列化软件扫描缓存元数据：{e}"))?;
    if meta_json.len() > MAX_META_BYTES {
        return Err(format!(
            "软件扫描缓存元数据过大（{} 字节，上限 {MAX_META_BYTES} 字节）",
            meta_json.len()
        ));
    }
    let meta_len = u32::try_from(meta_json.len())
        .map_err(|_| "软件扫描缓存元数据长度超出格式上限".to_string())?;
    let total = HEADER_LEN
        .checked_add(meta_json.len())
        .and_then(|n| n.checked_add(icon_bytes.len()))
        .ok_or_else(|| "软件扫描缓存大小计算溢出".to_string())?;
    if total as u64 > MAX_CACHE_BYTES {
        return Err(format!(
            "软件扫描缓存过大（{total} 字节，上限 {MAX_CACHE_BYTES} 字节）"
        ));
    }

    let mut bytes = Vec::with_capacity(total);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&meta_len.to_le_bytes());
    bytes.extend_from_slice(&meta_json);
    bytes.extend_from_slice(&icon_bytes);
    write_atomic(path, &bytes)
}

/// 读取缓存；文件不存在或内容为空返回 `Ok(None)`，损坏或格式不符返回 `Err`。
pub fn load(path: &Path) -> Result<Option<Vec<AppItem>>, String> {
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("无法读取软件扫描缓存 {}：{e}", path.display())),
    };
    if metadata.len() > MAX_CACHE_BYTES {
        return Err(format!(
            "软件扫描缓存过大（{} 字节，上限 {MAX_CACHE_BYTES} 字节）",
            metadata.len()
        ));
    }
    let bytes = std::fs::read(path)
        .map_err(|e| format!("无法读取软件扫描缓存 {}：{e}", path.display()))?;
    if bytes.len() < HEADER_LEN {
        return Err("软件扫描缓存文件不完整".into());
    }
    if &bytes[..MAGIC.len()] != MAGIC {
        return Err("软件扫描缓存版本或格式不匹配".into());
    }
    let meta_len = u32::from_le_bytes(
        bytes[MAGIC.len()..HEADER_LEN]
            .try_into()
            .map_err(|_| "软件扫描缓存头损坏".to_string())?,
    ) as usize;
    if meta_len == 0 || meta_len > MAX_META_BYTES {
        return Err(format!("软件扫描缓存元数据长度无效：{meta_len}"));
    }
    let meta_end = HEADER_LEN
        .checked_add(meta_len)
        .filter(|end| *end <= bytes.len())
        .ok_or_else(|| "软件扫描缓存元数据区越界".to_string())?;
    let cached: Vec<CachedApp> = serde_json::from_slice(&bytes[HEADER_LEN..meta_end])
        .map_err(|e| format!("软件扫描缓存元数据损坏：{e}"))?;
    let icon_data = &bytes[meta_end..];

    let mut items = Vec::with_capacity(cached.len());
    let mut offset = 0usize;
    for entry in cached {
        let category = CATEGORIES
            .iter()
            .find(|category| category.key == entry.category)
            .map(|category| category.key)
            .ok_or_else(|| format!("软件扫描缓存包含未知分类：{}", entry.category))?;
        let icon_image = if let Some(icon) = entry.icon_image {
            if icon.width == 0
                || icon.height == 0
                || icon.width > MAX_ICON_DIM
                || icon.height > MAX_ICON_DIM
            {
                return Err(format!("软件扫描缓存图标尺寸无效：{}×{}", icon.width, icon.height));
            }
            let expected = (icon.width as usize)
                .checked_mul(icon.height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
                .ok_or_else(|| "软件扫描缓存图标尺寸溢出".to_string())?;
            let len = usize::try_from(icon.len)
                .map_err(|_| "软件扫描缓存图标长度超出范围".to_string())?;
            if len != expected {
                return Err(format!(
                    "软件扫描缓存图标长度不匹配：{}×{} 应为 {expected} 字节，实际 {len} 字节",
                    icon.width, icon.height
                ));
            }
            let end = offset
                .checked_add(len)
                .filter(|end| *end <= icon_data.len())
                .ok_or_else(|| "软件扫描缓存图标区越界".to_string())?;
            let rgba: Arc<[u8]> = Arc::from(&icon_data[offset..end]);
            offset = end;
            Some(IconImage {
                width: icon.width,
                height: icon.height,
                rgba,
            })
        } else {
            None
        };
        items.push(AppItem {
            id: entry.id,
            name: entry.name,
            publisher: entry.publisher,
            version: entry.version,
            category,
            source: entry.source,
            install_dir: entry.install_dir,
            uninstall: entry.uninstall,
            quiet_uninstall: entry.quiet_uninstall,
            install_date: entry.install_date,
            size_mb: entry.size_mb,
            launch: entry.launch,
            icon_source: entry.icon_source,
            icon_index: entry.icon_index,
            icon_image,
            art: entry.art,
            pattern: entry.pattern,
            accent_a: entry.accent_a,
            accent_b: entry.accent_b,
            icon: entry.icon,
            icon_fg: entry.icon_fg,
            watermark: entry.watermark,
        });
    }
    if offset != icon_data.len() {
        return Err(format!(
            "软件扫描缓存图标区有多余数据（已使用 {offset} 字节，总计 {} 字节）",
            icon_data.len()
        ));
    }
    if items.is_empty() {
        return Ok(None);
    }
    Ok(Some(items))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("无法创建软件扫描缓存目录 {}：{e}", dir.display()))?;
    }
    let tmp = path.with_extension("tmp");
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("无法写入软件扫描缓存 {}：{e}", tmp.display()));
    }
    if path.exists()
        && let Err(e) = std::fs::remove_file(path)
    {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("无法替换软件扫描缓存 {}：{e}", path.display()));
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("无法保存软件扫描缓存 {}：{e}", path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "appdock-scan-cache-{label}-{}-{nanos}.bin",
            std::process::id()
        ))
    }

    fn sample_item() -> AppItem {
        let mut item = AppItem::new_base(
            "reg-sample".into(),
            "示例应用".into(),
            AppSource::Registry,
        );
        item.publisher = "示例发布者".into();
        item.version = "1.2.3".into();
        item.category = "dev";
        item.install_dir = r"C:\Program Files\Sample".into();
        item.uninstall = r#""C:\Program Files\Sample\uninstall.exe""#.into();
        item.quiet_uninstall = "uninstall.exe /S".into();
        item.install_date = "20260102".into();
        item.size_mb = Some(256);
        item.launch = Some(Launch::Exe {
            path: r"C:\Program Files\Sample\sample.exe".into(),
            args: "--start".into(),
        });
        item.icon_source = r"C:\Program Files\Sample\sample.exe,0".into();
        item.icon_index = 0;
        item.icon_image = Some(IconImage {
            width: 2,
            height: 2,
            rgba: Arc::from([255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 9, 8, 7, 6].as_slice()),
        });
        item.pattern = Pattern::Branch;
        item.accent_a = 0x112233;
        item.accent_b = 0x445566;
        item.icon = [0x778899, 0xaabbcc];
        item.icon_fg = 0xddeeff;
        item.watermark = "SAMPLE".into();
        item
    }

    #[test]
    fn roundtrip_restores_all_fields_and_raw_icon_bytes() {
        let path = temp_path("roundtrip");
        let mut items = vec![sample_item()];
        items.push(AppItem::new_base(
            "store-sample".into(),
            "商店示例".into(),
            AppSource::StoreApp,
        ));
        save(&path, &items).unwrap();
        let loaded = load(&path).unwrap().expect("cache should exist");
        assert_eq!(loaded.len(), 2);
        let a = &loaded[0];
        let b = &loaded[1];
        assert_eq!(a.id, "reg-sample");
        assert_eq!(a.name, "示例应用");
        assert_eq!(a.publisher, "示例发布者");
        assert_eq!(a.version, "1.2.3");
        assert_eq!(a.category, "dev");
        assert_eq!(a.source, AppSource::Registry);
        assert_eq!(a.install_dir, r"C:\Program Files\Sample");
        assert_eq!(a.uninstall, r#""C:\Program Files\Sample\uninstall.exe""#);
        assert_eq!(a.quiet_uninstall, "uninstall.exe /S");
        assert_eq!(a.install_date, "20260102");
        assert_eq!(a.size_mb, Some(256));
        assert_eq!(
            a.launch,
            Some(Launch::Exe {
                path: r"C:\Program Files\Sample\sample.exe".into(),
                args: "--start".into(),
            })
        );
        assert_eq!(a.icon_source, r"C:\Program Files\Sample\sample.exe,0");
        assert_eq!(a.icon_index, 0);
        let icon = a.icon_image.as_ref().expect("icon restored");
        assert_eq!((icon.width, icon.height), (2, 2));
        assert_eq!(
            icon.rgba.as_ref(),
            &[255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 9, 8, 7, 6]
        );
        assert_eq!(a.pattern, Pattern::Branch);
        assert_eq!(a.accent_a, 0x112233);
        assert_eq!(a.accent_b, 0x445566);
        assert_eq!(a.icon, [0x778899, 0xaabbcc]);
        assert_eq!(a.icon_fg, 0xddeeff);
        assert_eq!(a.watermark, "SAMPLE");
        assert_eq!(b.category, "system");
        assert_eq!(b.source, AppSource::StoreApp);
        assert!(b.icon_image.is_none());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn missing_or_corrupt_cache_is_reported_without_panicking() {
        let missing = temp_path("missing");
        assert!(load(&missing).unwrap().is_none());

        let path = temp_path("corrupt");
        std::fs::write(&path, b"bad").unwrap();
        assert!(load(&path).is_err());
        std::fs::write(&path, b"BADMAGIC\x02\x00\x00\x00[]").unwrap();
        assert!(load(&path).is_err());

        // 图标区被截断时拒绝使用缓存，避免半恢复桌面。
        let mut item = sample_item();
        item.icon_image.as_mut().unwrap().rgba = Arc::from([1u8, 2, 3, 4].as_slice());
        save(&path, &[item]).unwrap();
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.pop();
        std::fs::write(&path, bytes).unwrap();
        assert!(load(&path).is_err());
        let _ = std::fs::remove_file(path);
    }
}
