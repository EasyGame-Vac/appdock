//! 把 `assets/icon.ico` 转成最小 `.res` 资源文件并交给 MSVC 链接器，
//! 让资源管理器 / 任务栏 / Alt+Tab 显示 AppDock 自己的图标。
//! 不依赖 rc.exe 或 Windows SDK 工具（本机没有安装）。

use std::env;
use std::fs;
use std::path::PathBuf;

fn u16le(v: u16) -> [u8; 2] {
    v.to_le_bytes()
}

fn u32le(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

fn push_res_entry(out: &mut Vec<u8>, type_id: u32, name_id: u32, data: &[u8]) {
    // RESOURCEHEADER，数值型 type/name 时固定 32 字节
    out.extend_from_slice(&u32le(data.len() as u32));
    out.extend_from_slice(&u32le(32)); // HeaderSize
    // 数值型 type / name 的 `.res` 编码：低 16 位 `0xFFFF` 哨兵 + 高 16 位序号
    out.extend_from_slice(&u32le(0xFFFF | (type_id << 16)));
    out.extend_from_slice(&u32le(0xFFFF | (name_id << 16)));
    out.extend_from_slice(&u32le(0)); // DataVersion
    out.extend_from_slice(&u16le(0x0030)); // MemoryFlags
    out.extend_from_slice(&u16le(0x0409)); // LanguageId (en-US)
    out.extend_from_slice(&u32le(0)); // Version
    out.extend_from_slice(&u32le(0)); // Characteristics
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    println!("cargo:rerun-if-changed=../../assets/icon-dev.ico");
    println!("cargo:rerun-if-env-changed=APPDOCK_CHANNEL");
    // 与 `appdock_core::profile` 一致：debug 构建默认开发版；APPDOCK_CHANNEL 可显式覆盖。
    // 开发版 exe 资源使用带 DEV 角标的图标，发布版保持原图标。
    let profile = env::var("PROFILE").unwrap_or_default();
    let channel = env::var("APPDOCK_CHANNEL").unwrap_or_default();
    let channel = channel.trim().to_ascii_lowercase();
    let dev_icon = match channel.as_str() {
        "dev" | "develop" | "development" | "debug" => true,
        "stable" | "release" | "prod" | "production" => false,
        _ => profile == "debug",
    };
    let icon_name = if dev_icon { "icon-dev.ico" } else { "icon.ico" };
    // 非 MSVC 工具链（例如本地 GNU 检查）的链接器不识别 `.res`，仅保留运行时窗口图标。
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest.join("../../assets").join(icon_name);
    let Ok(ico) = fs::read(&ico_path) else {
        return;
    };
    if ico.len() < 6 || ico[0] != 0 || ico[1] != 0 || ico[2] != 1 || ico[3] != 0 {
        return;
    }
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if count == 0 || count > 64 || ico.len() < 6 + count * 16 {
        return;
    }

    let mut images: Vec<Vec<u8>> = Vec::new();
    let mut group = Vec::new();
    group.extend_from_slice(&u16le(0)); // idReserved
    group.extend_from_slice(&u16le(1)); // idType = icon
    group.extend_from_slice(&u16le(count as u16));

    for i in 0..count {
        let e = &ico[6 + i * 16..6 + (i + 1) * 16];
        let width = e[0];
        let height = e[1];
        let color_count = e[2];
        let reserved = e[3];
        let planes = u16::from_le_bytes([e[4], e[5]]);
        let bit_count = u16::from_le_bytes([e[6], e[7]]);
        let bytes_in_res = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let offset = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
        if offset + bytes_in_res > ico.len() {
            return;
        }
        images.push(ico[offset..offset + bytes_in_res].to_vec());
        // GRPICONDIRENTRY：最后一项是 16 位资源 ID 而不是偏移
        group.push(width);
        group.push(height);
        group.push(color_count);
        group.push(reserved);
        group.extend_from_slice(&u16le(planes));
        group.extend_from_slice(&u16le(bit_count));
        group.extend_from_slice(&u32le(bytes_in_res as u32));
        group.extend_from_slice(&u16le((i + 1) as u16));
    }

    let mut res = Vec::new();
    // `.res` 文件必须以一个 32 字节的空资源记录开头
    res.extend_from_slice(&u32le(0)); // DataSize
    res.extend_from_slice(&u32le(32)); // HeaderSize
    res.extend_from_slice(&u32le(0xFFFF)); // Type = ordinal 0
    res.extend_from_slice(&u32le(0xFFFF)); // Name = ordinal 0
    res.extend_from_slice(&[0u8; 16]); // DataVersion / Flags / Lang / Version / Characteristics
    const RT_ICON: u32 = 3;
    const RT_GROUP_ICON: u32 = 14;
    for (i, img) in images.iter().enumerate() {
        push_res_entry(&mut res, RT_ICON, (i + 1) as u32, img);
    }
    push_res_entry(&mut res, RT_GROUP_ICON, 1, &group);

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let res_path = out_dir.join("appdock_icon.res");
    if fs::write(&res_path, &res).is_err() {
        return;
    }
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
