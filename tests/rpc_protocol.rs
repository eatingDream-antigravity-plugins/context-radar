use std::path::Path;

use serde_json::{json, Value};

use context_radar_mcp::engine::grants::RelayGrantStore;
use context_radar_mcp::engine::rates::RateTable;
use context_radar_mcp::engine::telemetry::TelemetryEngine;
use context_radar_mcp::rpc::protocol::McpDaemon;
use context_radar_mcp::rpc::tools::APP_MIME;
use context_radar_mcp::settings::SettingsWatcher;

const APPS_EXTENSION: &str = "io.modelcontextprotocol/ui";
const SUPPORTED_PROTOCOL_VERSIONS: &[&str] =
    &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

fn daemon(root: &Path) -> McpDaemon {
    let engine = TelemetryEngine::new(
        Some(root.to_path_buf()),
        Some(RateTable::new(
            SettingsWatcher::new(Some("none".into())),
            None,
            None,
        )),
        Some(None),
    );
    let grants = RelayGrantStore::new(root.join("plugin/relay_grants.json"));
    McpDaemon::new(Some(engine), Some(grants), None)
}

fn initialize(server: &mut McpDaemon, version: &str, capabilities: Value) -> Value {
    server
        .handle_request(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": { "protocolVersion": version, "capabilities": capabilities }
        }))
        .unwrap()
}

fn list_tools(server: &mut McpDaemon) -> Vec<Value> {
    server
        .handle_request(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
        .unwrap()["result"]["tools"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn initialize_negotiates_supported_protocol_versions() {
    let root = tempfile::tempdir().unwrap();
    for version in SUPPORTED_PROTOCOL_VERSIONS {
        let mut server = daemon(root.path());
        assert_eq!(
            initialize(&mut server, version, json!({}))["result"]["protocolVersion"],
            *version
        );
    }
    for version in ["2099-01-01", "arbitrary-version", ""] {
        let mut server = daemon(root.path());
        assert_eq!(
            initialize(&mut server, version, json!({}))["result"]["protocolVersion"],
            "2025-11-25"
        );
    }
}

#[test]
fn tools_list_hides_app_only_tools_for_plain_text_hosts() {
    let root = tempfile::tempdir().unwrap();
    for caps in [
        json!({}),
        json!({ "extensions": { APPS_EXTENSION: { "mimeTypes": ["text/html"] } } }),
    ] {
        let mut server = daemon(root.path());
        initialize(&mut server, "2025-03-26", caps);
        let names: Vec<_> = list_tools(&mut server)
            .into_iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            names,
            [
                "context_radar_overview",
                "context_radar_turns",
                "context_radar_hotspots",
                "radar_prepare_handoff",
                "radar_commit_handoff"
            ]
        );
    }
}

#[test]
fn tools_list_respects_antigravity_64_char_namespace_limit_and_keeps_aliases() {
    let root = tempfile::tempdir().unwrap();
    let mut server = daemon(root.path());
    initialize(
        &mut server,
        "2025-11-25",
        json!({ "extensions": { APPS_EXTENSION: { "mimeTypes": [APP_MIME] } } }),
    );
    let tools = list_tools(&mut server);
    assert_eq!(tools.len(), 6);
    for tool in &tools {
        let name = tool["name"].as_str().unwrap();
        let full = format!("mcp_context-radar-mcp_context-radar-mcp_{name}");
        assert!(full.len() <= 64, "exceeds 64-char limit: {full}");
        assert!(full
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'));
    }
    let alias_prep = server
        .handle_request(&json!({
            "jsonrpc": "2.0", "id": 91, "method": "tools/call",
            "params": { "name": "context_radar_prepare_handoff", "arguments": {} }
        }))
        .unwrap();
    assert!(alias_prep.get("error").is_none());
    assert_eq!(alias_prep["result"]["isError"], json!(false));

    let alias_commit = server
        .handle_request(&json!({
            "jsonrpc": "2.0", "id": 92, "method": "tools/call",
            "params": {
                "name": "context_radar_commit_handoff",
                "arguments": { "preserve_points": "alias check" }
            }
        }))
        .unwrap();
    assert!(alias_commit.get("error").is_none());
}

#[test]
fn ui_action_is_gated_on_apps_capability_and_frozen_after_first_initialize() {
    let root = tempfile::tempdir().unwrap();
    let mut plain = daemon(root.path());
    initialize(&mut plain, "2025-03-26", json!({}));
    let denied = plain
        .handle_request(&json!({
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "context_radar_ui_action", "arguments": { "action": "set_prefs", "allow_auto_handoff": false } }
        }))
        .unwrap();
    assert_eq!(denied["error"]["code"], json!(-32602));
    assert!(plain.grants.get_settings().allow_auto_handoff);

    let second_init = initialize(
        &mut plain,
        "2025-11-25",
        json!({ "extensions": { APPS_EXTENSION: { "mimeTypes": [APP_MIME] } } }),
    );
    assert_eq!(second_init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(list_tools(&mut plain).len(), 5);

    let mut app = daemon(root.path());
    initialize(
        &mut app,
        "2025-03-26",
        json!({ "extensions": { APPS_EXTENSION: { "mimeTypes": [APP_MIME] } } }),
    );
    let allowed = app
        .handle_request(&json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": { "name": "context_radar_ui_action", "arguments": { "action": "set_prefs", "allow_auto_handoff": false } }
        }))
        .unwrap();
    assert_eq!(
        allowed["result"]["structuredContent"]["settings"]["allow_auto_handoff"],
        json!(false)
    );
    initialize(&mut app, "2025-06-18", json!({}));
    assert_eq!(list_tools(&mut app).len(), 6);
}

#[test]
fn batch_requests_and_jsonrpc_validation() {
    let root = tempfile::tempdir().unwrap();
    let mut server = daemon(root.path());
    initialize(&mut server, "2025-03-26", json!({}));
    assert_eq!(
        server.handle_message(&json!([])).unwrap()["error"]["code"],
        json!(-32600)
    );
    assert!(server
        .handle_message(&json!([{ "jsonrpc": "2.0", "method": "notifications/initialized" }]))
        .is_none());

    let batch = server
        .handle_message(&json!([
            { "jsonrpc": "2.0", "id": 10, "method": "ping" },
            { "jsonrpc": "2.0", "method": "notifications/initialized" },
            { "jsonrpc": "2.0", "id": 11, "method": "ping" }
        ]))
        .unwrap();
    let arr = batch.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[0]["id"], json!(10));
    assert_eq!(arr[1]["id"], json!(11));

    assert_eq!(
        server
            .handle_request(&json!({
                "jsonrpc": "2.0", "id": 12, "method": "tools/call",
                "params": { "name": "no_such_tool", "arguments": {} }
            }))
            .unwrap()["error"]["code"],
        json!(-32602)
    );
    assert_eq!(
        server
            .handle_request(&json!({
                "jsonrpc": "2.0", "id": 13, "method": "resources/read",
                "params": { "uri": "ui://context-radar-mcp/missing" }
            }))
            .unwrap()["error"]["code"],
        json!(-32002)
    );
    assert_eq!(
        server
            .handle_request(&json!({
                "jsonrpc": "2.0", "id": 14, "method": "ping", "params": "invalid"
            }))
            .unwrap()["error"]["code"],
        json!(-32602)
    );

    let mut newer = daemon(root.path());
    initialize(&mut newer, "2025-11-25", json!({}));
    assert_eq!(
        newer
            .handle_message(&json!([{ "jsonrpc": "2.0", "id": 1, "method": "ping" }]))
            .unwrap()["error"]["code"],
        json!(-32600)
    );
}

#[test]
fn claim_enforces_daemon_workspace_auto_fire_and_claim_mode() {
    let root = tempfile::tempdir().unwrap();
    let mut server = daemon(root.path());
    server
        .engine
        .set_preferred_workspace(Some("/workspace/bound-a".into()), true);
    initialize(
        &mut server,
        "2025-03-26",
        json!({ "extensions": { APPS_EXTENSION: { "mimeTypes": [APP_MIME] } } }),
    );
    let grant_b = server
        .grants
        .create_grant_scoped(
            "Keep B",
            "Resume B",
            true,
            "",
            "/workspace/other-b",
            &["/workspace/other-b".into()],
            0,
            0,
            "handoff",
            "",
            "Other B",
            context_radar_mcp::i18n::Lang::En,
        )
        .unwrap();
    let cross_ws = server
        .handle_request(&json!({
            "jsonrpc": "2.0", "id": 20, "method": "tools/call",
            "params": {
                "name": "context_radar_ui_action",
                "arguments": {
                    "action": "claim_grant", "grant_id": grant_b.grant_id,
                    "workspace": "/workspace/other-b", "claim_mode": "manual_handoff"
                }
            }
        }))
        .unwrap();
    assert_eq!(
        cross_ws["result"]["structuredContent"]["claimed"],
        json!(false)
    );
    assert_eq!(
        cross_ws["result"]["structuredContent"]["reason"],
        json!("workspace_mismatch")
    );

    let grant_a = server
        .grants
        .create_grant_scoped(
            "Keep A",
            "Resume A",
            false,
            "",
            "/workspace/bound-a",
            &["/workspace/bound-a".into()],
            0,
            0,
            "handoff",
            "",
            "Bound A",
            context_radar_mcp::i18n::Lang::En,
        )
        .unwrap();
    let bad_mode = server
        .handle_request(&json!({
            "jsonrpc": "2.0", "id": 21, "method": "tools/call",
            "params": {
                "name": "context_radar_ui_action",
                "arguments": { "action": "claim_grant", "grant_id": grant_a.grant_id, "claim_mode": "bypass_checks" }
            }
        }))
        .unwrap();
    assert_eq!(
        bad_mode["result"]["structuredContent"]["reason"],
        json!("invalid_claim_mode")
    );

    let auto_denied = server
        .handle_request(&json!({
            "jsonrpc": "2.0", "id": 22, "method": "tools/call",
            "params": {
                "name": "context_radar_ui_action",
                "arguments": { "action": "claim_grant", "grant_id": grant_a.grant_id, "claim_mode": "auto_handoff" }
            }
        }))
        .unwrap();
    assert_eq!(
        auto_denied["result"]["structuredContent"]["reason"],
        json!("auto_fire_disabled")
    );
}

#[test]
fn tools_list_includes_app_only_tools_for_sep_1865_hosts() {
    let root = tempfile::tempdir().unwrap();
    let mut server = daemon(root.path());
    initialize(
        &mut server,
        "2025-03-26",
        json!({ "extensions": { APPS_EXTENSION: { "mimeTypes": [APP_MIME] } } }),
    );
    let tools = list_tools(&mut server);
    let app_tools: Vec<_> = tools
        .iter()
        .filter(|tool| tool["_meta"]["ui"]["visibility"] == json!(["app"]))
        .collect();
    assert_eq!(tools.len(), 6);
    assert_eq!(app_tools.len(), 1);
    assert_eq!(app_tools[0]["name"], "context_radar_ui_action");
}
