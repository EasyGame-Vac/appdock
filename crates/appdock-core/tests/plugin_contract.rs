use std::path::Path;

use appdock_core::plugins::{
    PluginUiNode, parse_action_response, parse_manifest, parse_plugin_error,
    parse_render_response,
};
use serde_json::Value;

fn fixture(name: &str) -> Value {
    let text = match name {
        "manifest_widget.json" => include_str!("fixtures/plugin-contract/manifest_widget.json"),
        "manifest_page.json" => include_str!("fixtures/plugin-contract/manifest_page.json"),
        "manifest_theme.json" => include_str!("fixtures/plugin-contract/manifest_theme.json"),
        "render_response.json" => include_str!("fixtures/plugin-contract/render_response.json"),
        "action_response.json" => include_str!("fixtures/plugin-contract/action_response.json"),
        "error_response.json" => include_str!("fixtures/plugin-contract/error_response.json"),
        other => panic!("unknown contract fixture: {other}"),
    };
    serde_json::from_str(text).expect("contract fixture must be valid JSON")
}

#[test]
fn contract_manifest_fixtures_parse_as_v1() {
    let widget = parse_manifest(&fixture("manifest_widget.json"), Path::new("fixture")).unwrap();
    assert_eq!(widget.id, "contract.widget");
    assert_eq!(widget.api_version, 1);
    assert_eq!(widget.widgets.len(), 1);
    assert_eq!(widget.widgets[0].id, "main");
    assert_eq!((widget.widgets[0].min_w, widget.widgets[0].min_h), (2, 2));
    assert_eq!((widget.widgets[0].default_w, widget.widgets[0].default_h), (4, 2));
    assert_eq!(widget.widgets[0].refresh_secs, 30.0);

    let page = parse_manifest(&fixture("manifest_page.json"), Path::new("fixture")).unwrap();
    assert_eq!(page.id, "contract.page");
    assert_eq!(page.pages.len(), 1);
    assert_eq!(page.pages[0].id, "board");
    assert_eq!(page.pages[0].refresh_secs, 15.0);
    assert!(page.pages[0].fill);
    assert_eq!(page.pages[0].shortcuts.len(), 2);
    assert_eq!(page.pages[0].shortcuts[0].chord, "mod+z");
    assert_eq!(page.pages[0].shortcuts[0].action, "undo");
    assert_eq!(page.pages[0].shortcuts[1].chord, "mod+shift+z");
    assert_eq!(page.pages[0].shortcuts[1].action, "redo");
    assert_eq!(
        page.pages[0].shortcuts[1].args.get("source"),
        Some(&Value::String("keyboard".into()))
    );

    let theme = parse_manifest(&fixture("manifest_theme.json"), Path::new("fixture")).unwrap();
    assert_eq!(theme.id, "contract.theme");
    assert!(theme.entry.is_empty());
    assert_eq!(theme.themes.len(), 1);
    let palette = &theme.themes[0];
    assert_eq!(palette.id, "contract");
    assert_eq!(palette.dark.accent, 0x22d3ee);
    assert_eq!(palette.light.accent, 0x0284c7);
    assert_eq!(palette.dark.scrim_gain, 0.5);
}

#[test]
fn contract_render_response_fixture_parses() {
    let response = parse_render_response(&fixture("render_response.json")).unwrap();
    assert_eq!(response.messages.len(), 1);
    assert_eq!(response.messages[0].key.as_deref(), Some("contract-message"));
    assert!(response.topbar.is_none());
    fn find_input_markdown(node: &PluginUiNode) -> Option<bool> {
        match node {
            PluginUiNode::Col(layout) | PluginUiNode::Row(layout) => {
                layout.children.iter().find_map(find_input_markdown)
            }
            PluginUiNode::Dialog(dialog) => dialog.children.iter().find_map(find_input_markdown),
            PluginUiNode::Input { key, markdown, .. } if key == "note" => Some(*markdown),
            _ => None,
        }
    }
    assert_eq!(find_input_markdown(&response.ui), Some(true));
}

#[test]
fn contract_action_response_fixture_parses() {
    let response = parse_action_response(&fixture("action_response.json")).unwrap();
    assert_eq!(response.toast.as_deref(), Some("已保存"));
    assert_eq!(response.messages.len(), 1);
    assert_eq!(response.messages[0].key.as_deref(), Some("contract-saved"));
    let task = response.task.as_ref().expect("task spec fixture");
    assert_eq!(task.action, "run-task");
    assert!(task.cancelable);
    assert!(response.topbar.is_some());
    let state = response.state.as_ref().expect("state patch fixture");
    assert_eq!(state.get("note"), Some(&Value::String(String::new())));
    assert_eq!(state.get("optional"), Some(&Value::Null));
}

#[test]
fn contract_structured_error_fixture_is_parsed_and_preserved() {
    let value = fixture("error_response.json");
    let error = parse_plugin_error(&value)
        .expect("valid structured error")
        .expect("ok=false error");
    assert_eq!(error.message, "仓库存在未解决冲突");
    assert_eq!(error.code.as_deref(), Some("git_conflict"));
    assert_eq!(error.retryable, Some(false));
    assert_eq!(
        error.details.as_ref().and_then(|d| d.get("files")),
        Some(&serde_json::json!(["README.md"]))
    );
    assert_eq!(error.display(), "[git_conflict] 仓库存在未解决冲突");

    let render_err = parse_render_response(&value).unwrap_err();
    assert!(render_err.contains("[git_conflict]"), "{render_err}");
    let action_err = parse_action_response(&value).unwrap_err();
    assert!(action_err.contains("[git_conflict]"), "{action_err}");
}
