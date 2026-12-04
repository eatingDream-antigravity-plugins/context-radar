//! JSON-RPC 2.0 MCP stdio server with startup pre-warm, zero-block SWR cache, direct streaming
//! overview serialization (zero intermediate JSON DOM), and `agy-mcp-kit` protocol negotiation.

use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use crate::engine::grants::{default_grants_path_in, RelayGrantStore};
use crate::engine::telemetry::{OverviewSnapshot, TelemetryEngine};
use crate::i18n::parse_lang_tag;
use crate::kit::mcp_protocol::{
    client_supports_mcp_apps, jsonrpc_error, jsonrpc_ok, negotiate_protocol_version,
    LATEST_PROTOCOL_VERSION,
};
use crate::rpc::handlers::{str_arg, str_arg_or, OverviewDispatch};
use crate::rpc::swr::{
    attach_grant_and_rehash_inner, render_and_cache_panel_boot, SnapshotInputs, SwrHub,
};
use crate::rpc::tools::{resources_spec, tools_spec};
use crate::settings::{read_line_bounded, BoundedLine, MAX_LINE_BYTES};

pub use crate::rpc::swr::{default_panel_html_path, RESOURCE_SWR_TTL, SWR_STALE_TTL};

pub const SERVER_NAME: &str = "context-radar-mcp";
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PROTOCOL_VERSION: &str = LATEST_PROTOCOL_VERSION;

#[derive(PartialEq, Eq, Clone)]
pub(crate) struct QueryCacheKey {
    pub(crate) limit: usize,
    pub(crate) show_history: bool,
    pub(crate) include_archived: bool,
    pub(crate) ws_filter: String,
    pub(crate) cid_scope: String,
}

pub(crate) struct NonDefaultSnapCache {
    pub(crate) query: QueryCacheKey,
    pub(crate) inputs: SnapshotInputs,
    pub(crate) snap: Arc<OverviewSnapshot>,
    pub(crate) built_at: Instant,
}

pub struct McpDaemon {
    pub engine: TelemetryEngine,
    pub grants: RelayGrantStore,
    plugin_data_dir: Option<PathBuf>,
    panel_html_override: Option<PathBuf>,
    pub(crate) swr: Arc<SwrHub>,
    pub(crate) non_default_cache: Option<NonDefaultSnapCache>,
    initialized: bool,
    protocol_version: String,
    client_supports_apps: bool,
}

impl Drop for McpDaemon {
    fn drop(&mut self) {
        self.swr.shutdown();
    }
}

impl McpDaemon {
    pub fn new(
        engine: Option<TelemetryEngine>,
        grants: Option<RelayGrantStore>,
        panel_html_override: Option<PathBuf>,
    ) -> Self {
        Self::new_with_plugin_data(engine, grants, None, panel_html_override)
    }

    pub fn new_with_plugin_data(
        engine: Option<TelemetryEngine>,
        grants: Option<RelayGrantStore>,
        plugin_data_dir: Option<PathBuf>,
        panel_html_override: Option<PathBuf>,
    ) -> Self {
        let mut eng = engine.unwrap_or_else(|| {
            TelemetryEngine::new_with_plugin_data(None, plugin_data_dir.clone(), None, None)
        });
        let mut gstore = grants.unwrap_or_else(|| {
            RelayGrantStore::new(default_grants_path_in(
                plugin_data_dir.as_deref(),
                Some(&eng.ledger.data_root),
            ))
        });
        eng.rates
            .set_lang_override(parse_lang_tag(&gstore.get_settings().lang));
        Self {
            engine: eng,
            grants: gstore,
            plugin_data_dir,
            panel_html_override,
            swr: Arc::new(SwrHub::new()),
            non_default_cache: None,
            initialized: false,
            protocol_version: PROTOCOL_VERSION.to_string(),
            client_supports_apps: false,
        }
    }

    pub(crate) fn sync_panel_lang(&mut self) {
        let lang_pref = self.grants.get_settings().lang;
        self.engine
            .rates
            .set_lang_override(parse_lang_tag(&lang_pref));
    }

    /// Run startup pre-warm so initial panel opens hit RAM immediately, and in `serve` mode keep
    /// local SWR fresh every 15s via persistent OS watcher delta (disabled under `#[cfg(test)]`).
    pub fn start_prewarm(&self) {
        let Ok(mut slot) = self.swr.worker.lock() else {
            return;
        };
        if slot.is_some() {
            return;
        }
        if let Ok(mut stopped) = self.swr.stop_mu.lock() {
            *stopped = false;
        }
        let hub = Arc::clone(&self.swr);
        let data_root = self.engine.ledger.data_root.clone();
        let plugin_data_dir = self.plugin_data_dir.clone();
        let grants_path = self.grants.path.clone();
        let panel_override = self.panel_html_override.clone();
        let (pref_ws, pref_ws_explicit) = self.engine.preferred_workspace_config();

        let handle = thread::Builder::new()
            .name("context-radar-swr".to_string())
            .spawn(move || {
                let refresh_once = || {
                    let mut bg_engine = TelemetryEngine::new_with_plugin_data(
                        Some(data_root.clone()),
                        plugin_data_dir.clone(),
                        None,
                        None,
                    );
                    bg_engine.set_preferred_workspace(pref_ws.clone(), pref_ws_explicit);
                    let mut bg_grants = RelayGrantStore::new(grants_path.clone());
                    bg_engine
                        .rates
                        .set_lang_override(parse_lang_tag(&bg_grants.get_settings().lang));

                    let panel_path = panel_override
                        .clone()
                        .unwrap_or_else(default_panel_html_path);
                    let html_loaded = hub.load_html(&panel_path).ok();

                    let built_at = Instant::now();
                    let (inputs, dir_delta) =
                        SnapshotInputs::capture_with_delta(&mut bg_engine, &bg_grants);
                    let mut snap = bg_engine.build_overview_snapshot_polled(
                        25, false, false, "", None, &dir_delta, false,
                    );
                    attach_grant_and_rehash_inner(
                        &mut bg_engine,
                        &mut bg_grants,
                        &mut snap,
                        None,
                        None,
                    );
                    snap.stale = false;

                    if let Some((templates, mtime_ns, size)) = html_loaded {
                        let _ = render_and_cache_panel_boot(
                            &hub, panel_path, &templates, mtime_ns, size, &snap,
                        );
                    }
                    hub.put_cached(Arc::new(snap), inputs, built_at);
                    bg_engine.close();
                };

                // Brief grace delay so an immediate cold RPC on the main thread doesn't compete
                // with a duplicate parallel boot scan; if the main thread already populated SWR,
                // skip the redundant initial scan.
                #[cfg(not(test))]
                if hub.wait_stop(std::time::Duration::from_millis(50)) {
                    return;
                }
                let already_warm = hub.cached.read().ok().is_some_and(|g| g.is_some());
                if !already_warm {
                    refresh_once();
                }

                #[cfg(not(test))]
                {
                    let mut bg_tracker =
                        crate::ledger::dir_scan::DirStateTracker::new(data_root.clone());
                    while !hub.wait_stop(crate::rpc::swr::KEEP_FRESH_INTERVAL) {
                        let _ = bg_tracker.poll();
                        let disk = bg_tracker.disk_sig();
                        let bg_grants = RelayGrantStore::new(grants_path.clone());
                        let grants_sig = bg_grants.disk_signature();
                        let mut bg_watcher = crate::settings::SettingsWatcher::new_with_plugin_data(
                            None,
                            plugin_data_dir.clone(),
                        );
                        let settings_sig = bg_watcher.settings_signature();
                        let now_sec = crate::engine::telemetry::now_epoch_sec();
                        let still_fresh = hub.cached.read().ok().is_some_and(|guard| {
                            guard.as_ref().is_some_and(|c| {
                                c.inputs.disk == disk
                                    && c.inputs.grants == grants_sig
                                    && c.inputs.settings_sig == settings_sig
                                    && now_sec < c.snap.refresh_at
                                    && c.built_at.elapsed() < Duration::from_secs(14)
                            })
                        });
                        if !still_fresh {
                            refresh_once();
                        }
                    }
                    bg_tracker.close();
                }
            });

        if let Ok(h) = handle {
            *slot = Some(h);
        }
    }

    pub fn swr_is_warm(&self) -> bool {
        self.swr.cached.read().is_ok_and(|cache| cache.is_some())
    }

    pub fn backdate_swr_cache(&self, age: Duration) {
        self.swr.backdate_cached(age);
    }

    pub fn close(&mut self) {
        self.swr.shutdown();
        self.engine.close();
    }

    pub(crate) fn resolve_panel_path(&self) -> PathBuf {
        self.panel_html_override
            .clone()
            .unwrap_or_else(default_panel_html_path)
    }

    pub(crate) fn attach_grant_and_rehash(
        &mut self,
        snap: &mut OverviewSnapshot,
        scope_cid: Option<&str>,
        scope_ws: Option<&str>,
    ) {
        attach_grant_and_rehash_inner(
            &mut self.engine,
            &mut self.grants,
            snap,
            scope_cid,
            scope_ws,
        );
    }

    fn available_tools(&self) -> Vec<Value> {
        let mut tools = tools_spec().as_array().cloned().unwrap_or_default();
        if !self.client_supports_apps {
            let app_only = json!(["app"]);
            tools.retain(|tool| tool["_meta"]["ui"]["visibility"] != app_only);
        }
        tools
    }

    fn canonical_tool_name(name: &str) -> &str {
        match name {
            "context_radar_prepare_handoff" => "radar_prepare_handoff",
            "context_radar_commit_handoff" => "radar_commit_handoff",
            other => other,
        }
    }

    fn is_tool_available(&self, name: &str) -> bool {
        let canonical = Self::canonical_tool_name(name);
        self.available_tools()
            .iter()
            .any(|tool| tool["name"].as_str() == Some(canonical))
    }

    pub fn handle_message(&mut self, msg: &Value) -> Option<Value> {
        match msg {
            Value::Object(_) => self.handle_request(msg),
            Value::Array(items) => {
                if self.initialized
                    && !matches!(self.protocol_version.as_str(), "2025-03-26" | "2024-11-05")
                {
                    return Some(jsonrpc_error(
                        Value::Null,
                        -32600,
                        "JSON-RPC batching is not supported for this protocol version",
                    ));
                }
                if items.is_empty() {
                    return Some(jsonrpc_error(
                        Value::Null,
                        -32600,
                        "Invalid Request: empty batch",
                    ));
                }
                let mut responses = Vec::new();
                for item in items {
                    if item.is_object() {
                        if let Some(resp) = self.handle_request(item) {
                            responses.push(resp);
                        }
                    } else {
                        responses.push(jsonrpc_error(Value::Null, -32600, "Invalid Request"));
                    }
                }
                (!responses.is_empty()).then_some(Value::Array(responses))
            }
            _ => Some(jsonrpc_error(Value::Null, -32600, "Invalid Request")),
        }
    }

    pub fn handle_request(&mut self, msg: &Value) -> Option<Value> {
        match self.dispatch_single(msg)? {
            DaemonReply::Json(val) => Some(val),
            DaemonReply::Overview {
                id,
                text,
                snap,
                server_ms,
            } => {
                let mut structured = match serde_json::to_value(snap.as_ref()) {
                    Ok(v) => v,
                    Err(e) => return Some(jsonrpc_error(id, -32603, e.to_string())),
                };
                structured["server_ms"] = json!(server_ms);
                Some(jsonrpc_ok(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": text }],
                        "structuredContent": structured,
                        "isError": false
                    }),
                ))
            }
        }
    }

    fn dispatch_single(&mut self, msg: &Value) -> Option<DaemonReply> {
        let Some(obj) = msg.as_object() else {
            return Some(DaemonReply::Json(jsonrpc_error(
                Value::Null,
                -32600,
                "Invalid Request",
            )));
        };
        let req_id_opt = obj.get("id");
        let err_id = req_id_opt
            .filter(|id| id.is_string() || id.is_number())
            .cloned()
            .unwrap_or(Value::Null);
        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Some(DaemonReply::Json(jsonrpc_error(
                err_id,
                -32600,
                "Invalid Request: jsonrpc must be '2.0'",
            )));
        }
        let Some(method) = obj
            .get("method")
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty())
        else {
            return Some(DaemonReply::Json(jsonrpc_error(
                err_id,
                -32600,
                "Invalid Request: method must be a non-empty string",
            )));
        };
        let req_id = req_id_opt?;
        if !(req_id.is_string() || req_id.is_number()) {
            return Some(DaemonReply::Json(jsonrpc_error(
                Value::Null,
                -32600,
                "Invalid Request: id must be a string or number",
            )));
        }
        let params = match obj.get("params") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(map)) => map.clone(),
            Some(_) => {
                return Some(DaemonReply::Json(jsonrpc_error(
                    req_id.clone(),
                    -32602,
                    "Invalid params: expected object",
                )));
            }
        };

        let id = req_id.clone();
        match method {
            "initialize" => {
                if !self.initialized {
                    let params_val = Value::Object(params);
                    let requested = params_val.get("protocolVersion").and_then(Value::as_str);
                    self.protocol_version = negotiate_protocol_version(requested).to_string();
                    self.client_supports_apps = client_supports_mcp_apps(&params_val);
                    self.initialized = true;
                }
                Some(DaemonReply::Json(jsonrpc_ok(
                    id,
                    json!({
                        "protocolVersion": self.protocol_version,
                        "capabilities": {
                            "tools": { "listChanged": false },
                            "resources": { "subscribe": false, "listChanged": false }
                        },
                        "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION }
                    }),
                )))
            }
            "ping" => Some(DaemonReply::Json(jsonrpc_ok(id, json!({})))),
            "tools/list" => Some(DaemonReply::Json(jsonrpc_ok(
                id,
                json!({ "tools": self.available_tools() }),
            ))),
            "tools/call" => match self.call_tool_dispatch(&params) {
                Ok(OverviewDispatch::Json(res)) => Some(DaemonReply::Json(jsonrpc_ok(id, res))),
                Ok(OverviewDispatch::Snapshot {
                    text,
                    snap,
                    server_ms,
                }) => Some(DaemonReply::Overview {
                    id,
                    text,
                    snap,
                    server_ms,
                }),
                Err((code, message)) => Some(DaemonReply::Json(jsonrpc_error(id, code, message))),
            },
            "resources/list" => Some(DaemonReply::Json(jsonrpc_ok(
                id,
                json!({ "resources": resources_spec() }),
            ))),
            "resources/templates/list" => Some(DaemonReply::Json(jsonrpc_ok(
                id,
                json!({ "resourceTemplates": [] }),
            ))),
            "resources/read" => match self.read_resource(&params) {
                Ok(res) => Some(DaemonReply::Json(jsonrpc_ok(id, res))),
                Err((code, message)) => Some(DaemonReply::Json(jsonrpc_error(id, code, message))),
            },
            "prompts/list" => Some(DaemonReply::Json(jsonrpc_ok(id, json!({ "prompts": [] })))),
            _ => Some(DaemonReply::Json(jsonrpc_error(
                id,
                -32601,
                format!("Method not found: {method}"),
            ))),
        }
    }

    fn call_tool_dispatch(
        &mut self,
        params: &Map<String, Value>,
    ) -> Result<OverviewDispatch, (i64, String)> {
        self.sync_panel_lang();
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| (-32602, "name must be a non-empty string".to_string()))?;
        if !self.is_tool_available(name) {
            return Err((-32602, format!("Unknown tool: {name}")));
        }
        let args_val = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        let args = args_val
            .as_object()
            .ok_or_else(|| (-32602, "arguments must be an object".to_string()))?;

        match Self::canonical_tool_name(name) {
            "context_radar_ui_action" => {
                let act = str_arg(args, "action");
                Ok(OverviewDispatch::Json(self.handle_ui_action(&act, args)))
            }
            "context_radar_overview" => Ok(self.handle_overview_dispatch(args)),
            "context_radar_turns" => Ok(OverviewDispatch::Json(self.handle_turns_tool(args))),
            "context_radar_hotspots" => Ok(OverviewDispatch::Json(self.handle_hotspots_tool(args))),
            "radar_prepare_handoff" | "context_radar_prepare_handoff" => Ok(
                OverviewDispatch::Json(self.handle_prepare_handoff_tool(args)),
            ),
            "radar_commit_handoff" | "context_radar_commit_handoff" => {
                let kind = str_arg_or(args, "kind", "handoff");
                Ok(OverviewDispatch::Json(
                    self.prepare_commit_handoff(args, &kind),
                ))
            }
            _ => Err((-32602, format!("Unknown tool: {name}"))),
        }
    }
}

enum DaemonReply {
    Json(Value),
    Overview {
        id: Value,
        text: String,
        snap: Arc<OverviewSnapshot>,
        server_ms: u64,
    },
}

fn write_reply<W: Write>(writer: &mut W, reply: DaemonReply) -> io::Result<()> {
    match reply {
        DaemonReply::Json(val) => serde_json::to_writer(&mut *writer, &val)?,
        DaemonReply::Overview {
            id,
            text,
            snap,
            server_ms,
        } => {
            writer.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":")?;
            serde_json::to_writer(&mut *writer, &id)?;
            writer.write_all(b",\"result\":{\"content\":[{\"type\":\"text\",\"text\":")?;
            serde_json::to_writer(&mut *writer, &text)?;
            writer.write_all(b"}],\"structuredContent\":")?;
            crate::engine::telemetry::types::write_overview_snapshot_json_with_ms(
                &mut *writer,
                snap.as_ref(),
                Some(server_ms),
            )?;
            writer.write_all(b",\"isError\":false}}")?;
        }
    }
    writer.write_all(b"\n")?;
    writer.flush()
}

pub fn run_stdio_daemon(
    panel_override: Option<PathBuf>,
    plugin_data_dir: Option<PathBuf>,
) -> io::Result<()> {
    let mut daemon = McpDaemon::new_with_plugin_data(None, None, plugin_data_dir, panel_override);
    daemon.start_prewarm();

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = BufWriter::with_capacity(64 * 1024, stdout.lock());
    let mut raw_line = Vec::with_capacity(4096);

    loop {
        let reply = match read_line_bounded(&mut reader, &mut raw_line, MAX_LINE_BYTES)? {
            BoundedLine::Eof => break,
            BoundedLine::Oversized(_) => {
                raw_line.clear();
                raw_line.shrink_to(4096);
                Some(DaemonReply::Json(jsonrpc_error(
                    Value::Null,
                    -32600,
                    "JSON-RPC frame exceeds 16 MiB limit",
                )))
            }
            BoundedLine::Line(_) => {
                let Ok(line_str) = std::str::from_utf8(&raw_line) else {
                    raw_line.clear();
                    write_reply(
                        &mut writer,
                        DaemonReply::Json(jsonrpc_error(
                            Value::Null,
                            -32700,
                            "Parse error: invalid UTF-8",
                        )),
                    )?;
                    continue;
                };
                let trimmed = line_str.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match serde_json::from_str::<Value>(trimmed) {
                    Ok(Value::Object(map)) => daemon.dispatch_single(&Value::Object(map)),
                    Ok(msg) => daemon.handle_message(&msg).map(DaemonReply::Json),
                    Err(e) => Some(DaemonReply::Json(jsonrpc_error(
                        Value::Null,
                        -32700,
                        format!("Parse error: {e}"),
                    ))),
                }
            }
        };
        if let Some(rep) = reply {
            write_reply(&mut writer, rep)?;
        }
    }

    daemon.close();
    Ok(())
}

pub fn panel_path_exists(p: &Path) -> bool {
    p.is_file()
}
