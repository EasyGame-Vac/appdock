// 工作区 `plugins/` 套件校验：对真实插件目录跑宿主解析器，
// 检查清单、render / action / mcp 响应是否通过 AppDock 协议校验。
//
// 只针对当前工作区里已存在的插件；某个插件 render 依赖网络或系统状态时，
// 失败信息会带上插件 ID 与原始错误，便于定位。

use std::path::PathBuf;
use std::time::Duration;

use appdock_core::plugins::{
    HostContext, load_manifest_from_dir, parse_manifest, run_action, run_mcp, run_page_action,
    run_page_render, run_render,
};
use serde_json::{Value, json};

fn plugins_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("plugins")
}

fn plugin_dirs() -> Vec<PathBuf> {
    let root = plugins_root();
    let Ok(read) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = read
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            !name.starts_with('_') && !name.starts_with('.') && p.join("plugin.json").is_file()
        })
        .collect();
    dirs.sort();
    dirs
}

#[test]
fn workspace_manifests_parse() {
    let dirs = plugin_dirs();
    assert!(!dirs.is_empty(), "plugins/ 下应有插件目录");
    for dir in dirs {
        let raw = std::fs::read_to_string(dir.join("plugin.json"))
            .unwrap_or_else(|e| panic!("读取 {} 失败：{e}", dir.display()));
        let value: Value = serde_json::from_str(&raw)
            .unwrap_or_else(|e| panic!("解析 {} 失败：{e}", dir.display()));
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_string();
        let manifest = load_manifest_from_dir(&dir)
            .unwrap_or_else(|e| panic!("插件 {id} 清单未通过宿主校验：{e}"));
        assert_eq!(manifest.id, id);
        // 纯数据插件（主题 / 语言包）必须有 themes 或 locales
        if manifest.widgets.is_empty()
            && manifest.pages.is_empty()
            && manifest.mcp_tools.is_empty()
        {
            assert!(
                !manifest.themes.is_empty() || !manifest.locales.is_empty(),
                "插件 {id} 没有提供任何能力"
            );
        }
    }
}

#[test]
fn workspace_manifests_reject_unknown_icon() {
    let dirs = plugin_dirs();
    let dir = dirs
        .iter()
        .find(|d| d.file_name().and_then(|n| n.to_str()) == Some("crypto.ticker"))
        .expect("应有 crypto.ticker 插件");
    let mut raw: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("plugin.json")).unwrap()).unwrap();
    raw["widgets"][0]["icon"] = json!("not-an-icon");
    assert!(parse_manifest(&raw, dir).is_err(), "未知图标应被拒绝");
}

/// 用宿主解析器跑每个插件声明的 widget / page 的 `render`，以及只读 MCP 工具的基本调用。
#[test]
fn workspace_plugins_render_and_mcp() {
    let ctx = HostContext::for_tests();
    let instance = format!("w-suite-{}", std::process::id());
    for dir in plugin_dirs() {
        let manifest = load_manifest_from_dir(&dir)
            .unwrap_or_else(|e| panic!("加载 {} 失败：{e}", dir.display()));
        let plugin_id = manifest.id.clone();
        let is_data_only = manifest.widgets.is_empty()
            && manifest.pages.is_empty()
            && manifest.mcp_tools.is_empty();
        if is_data_only {
            continue;
        }
        for widget in &manifest.widgets {
            let result = run_render(
                &manifest,
                &widget.id,
                &instance,
                &json!({}),
                &ctx,
                Duration::from_secs(30),
            );
            assert!(
                result.is_ok(),
                "插件 {plugin_id} 的 widget `{}` render 未通过宿主校验：{:?}",
                widget.id,
                result.err()
            );
        }
        for page in &manifest.pages {
            let result =
                run_page_render(&manifest, &page.id, &json!({}), &ctx, Duration::from_secs(30));
            assert!(
                result.is_ok(),
                "插件 {plugin_id} 的 page `{}` render 未通过宿主校验：{:?}",
                page.id,
                result.err()
            );
        }
        for tool in manifest.mcp_tools.iter().filter(|t| t.read_only) {
            // 只读工具：用空参数调用，允许插件返回结构化错误（如缺参数），
            // 但必须是合法 JSON；若 ok=false，run_mcp 会返回带插件错误码的 Err。
            if let Err(err) = run_mcp(&manifest, &tool.name, &json!({}), &ctx, Duration::from_secs(30))
            {
                // 缺参数属于插件按契约返回的错误，不是协议违约；只有非法响应才算失败。
                assert!(
                    err.contains("缺少") || err.contains("missing") || err.contains("参数"),
                    "插件 {plugin_id} 的 MCP 工具 `{}` 返回了非预期错误：{err}",
                    tool.name
                );
            }
        }
    }
}

/// 未知 action 必须返回结构化错误（而不是崩溃 / 非 JSON）。
#[test]
fn workspace_plugins_action_error_shape() {
    let ctx = HostContext::for_tests();
    for dir in plugin_dirs() {
        let manifest = load_manifest_from_dir(&dir)
            .unwrap_or_else(|e| panic!("加载 {} 失败：{e}", dir.display()));
        let plugin_id = manifest.id.clone();
        if manifest.widgets.is_empty() && manifest.pages.is_empty() {
            continue;
        }
        let err = if let Some(page) = manifest.pages.first() {
            run_page_action(
                &manifest,
                &page.id,
                "__appdock_suite_unknown_action__",
                &json!({}),
                &json!({}),
                &ctx,
                Duration::from_secs(30),
            )
            .err()
        } else {
            let widget = manifest.widgets.first().expect("widget");
            run_action(
                &manifest,
                &widget.id,
                "w-suite",
                "__appdock_suite_unknown_action__",
                &json!({}),
                &json!({}),
                &ctx,
                Duration::from_secs(30),
            )
            .err()
        };
        let message = err.unwrap_or_else(|| {
            panic!("插件 {plugin_id} 对未知 action 应返回结构化错误")
        });
        assert!(
            message.contains("action") || message.contains("unknown") || message.contains("未知"),
            "插件 {plugin_id} 的未知 action 错误不明确：{message}"
        );
    }
}
