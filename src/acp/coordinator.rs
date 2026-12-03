//! Pure-protocol, zero-IO, deterministic ACP v1 proxy state machine.

use std::collections::HashMap;

use serde_json::{json, Map, Value};

use crate::i18n::{
    build_compact_command_with_note_for_lang, resolve_active_lang,
    sanitize_scratch_note_path_pure_for_lang, Lang,
};

use super::MAX_COMPACT_COMMAND_BYTES;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outbound {
    ToAgent(Value),
    ToClient(Value),
}

#[derive(Debug, Clone, Default)]
struct TrackedToolCall {
    name: String,
    raw_input: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingCompact {
    pub tool_call_id: String,
    pub command: String,
}

#[derive(Debug, Clone, Default)]
pub struct SessionState {
    pub session_id: String,
    pub cwd: String,
    pub last_used_tokens: u64,
    pub context_size: u64,
    pub total_auto_compacts: usize,
    pub pending_compact: Option<PendingCompact>,
    in_flight_tools: HashMap<String, TrackedToolCall>,
}

#[derive(Debug, Clone)]
enum PendingClientReq {
    SessionOpen {
        cwd: String,
        requested_session_id: Option<String>,
    },
    Prompt {
        session_id: String,
        user_initiated_compact: bool,
    },
}

#[derive(Debug, Clone)]
struct InternalCompactState {
    original_client_id: Value,
    session_id: String,
    compacts_in_turn: usize,
    cancelled_by_client: bool,
}

/// Deterministic, zero-IO, transport-independent ACP v1 pure-protocol proxy coordinator.
pub struct ProxyCoordinator {
    max_auto_compacts: usize,
    auto_compact_threshold: u64,
    threshold_compact_prompt: String,
    quiet_notices: bool,
    lang: Lang,
    next_internal_seq: u64,
    sessions: HashMap<String, SessionState>,
    pending_client: HashMap<String, PendingClientReq>,
    internal_by_id: HashMap<String, InternalCompactState>,
    internal_by_session: HashMap<String, String>,
}

pub(crate) fn id_key(id: &Value) -> Option<String> {
    match id {
        Value::Number(n) => Some(format!("n:{n}")),
        Value::String(s) => Some(format!("s:{s}")),
        _ => None,
    }
}

/// Matches `agy 1.5.16` `/compact` detection: skips leading non-text content blocks
/// (attachments/files/images/resources) and empty text blocks, inspecting the first
/// non-empty text block for a leading `/compact` directive.
pub fn prompt_starts_with_compact(params: &Value) -> bool {
    let Some(blocks) = params.get("prompt").and_then(Value::as_array) else {
        return false;
    };
    for b in blocks {
        if b.get("type").and_then(Value::as_str) != Some("text") {
            continue;
        }
        let txt = b.get("text").and_then(Value::as_str).unwrap_or("").trim();
        if txt.is_empty() {
            continue;
        }
        let lower = txt.to_ascii_lowercase();
        return lower == "/compact"
            || lower.starts_with("/compact ")
            || lower.starts_with("/compact\t")
            || lower.starts_with("/compact\n");
    }
    false
}

const CANONICAL_RADAR_SERVERS: &[&str] = &[
    "context-radar-mcp",
    "context-radar",
    "context-radar-mcp_context-radar-mcp",
    "context-radar_context-radar",
    "context_radar_mcp",
    "context_radar",
];

fn is_canonical_server_prefix(server: &str) -> bool {
    let s = server.trim();
    let stripped = s
        .strip_prefix("mcp_")
        .or_else(|| s.strip_prefix("mcp:"))
        .or_else(|| s.strip_prefix("mcp/"))
        .or_else(|| s.strip_prefix("mcp."))
        .unwrap_or(s);
    CANONICAL_RADAR_SERVERS.contains(&stripped)
}

pub fn is_commit_handoff_tool_name(name: &str) -> bool {
    let trimmed = name.trim();
    for target in ["radar_commit_handoff", "context_radar_commit_handoff"] {
        if trimmed == target {
            return true;
        }
        if let Some(prefix) = trimmed.strip_suffix(target) {
            if let Some(server_part) = prefix.strip_suffix(['_', ':', '/', '.']) {
                if is_canonical_server_prefix(server_part) {
                    return true;
                }
            }
        }
    }
    false
}

fn is_call_mcp_tool_wrapper(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed == "call_mcp_tool"
        || trimmed.ends_with("_call_mcp_tool")
        || trimmed.ends_with(":call_mcp_tool")
        || trimmed.ends_with("/call_mcp_tool")
}

fn value_as_json_object(val: &Value) -> Option<Map<String, Value>> {
    match val {
        Value::Object(map) => Some(map.clone()),
        Value::String(s) => serde_json::from_str::<Value>(s.trim())
            .ok()
            .and_then(|v| v.as_object().cloned()),
        _ => None,
    }
}

fn extract_tool_input_object(upd: &Value) -> Option<Map<String, Value>> {
    for key in ["rawInput", "args", "arguments"] {
        if let Some(v) = upd.get(key) {
            if let Some(obj) = value_as_json_object(v) {
                return Some(obj);
            }
        }
    }
    None
}

fn extract_commit_handoff_args(name: &str, input: &Value) -> Option<Map<String, Value>> {
    if is_commit_handoff_tool_name(name) {
        return value_as_json_object(input);
    }
    if is_call_mcp_tool_wrapper(name) {
        let wrapper = value_as_json_object(input)?;
        let target_tool = wrapper
            .get("ToolName")
            .or_else(|| wrapper.get("tool_name"))
            .or_else(|| wrapper.get("toolName"))
            .and_then(Value::as_str)?;
        if !is_commit_handoff_tool_name(target_tool) {
            return None;
        }
        let server_name = wrapper
            .get("ServerName")
            .or_else(|| wrapper.get("server_name"))
            .or_else(|| wrapper.get("serverName"))
            .and_then(Value::as_str);
        match server_name {
            Some(srv) if !is_canonical_server_prefix(srv) => return None,
            None if target_tool.trim() == "radar_commit_handoff" => return None,
            _ => {}
        }
        let inner = wrapper
            .get("Arguments")
            .or_else(|| wrapper.get("arguments"))
            .or_else(|| wrapper.get("args"))?;
        return value_as_json_object(inner);
    }
    None
}

fn inspect_output_obj_blocked(obj: &Map<String, Value>) -> bool {
    if obj.get("isError").and_then(Value::as_bool) == Some(true)
        || obj.get("blocked").and_then(Value::as_bool) == Some(true)
        || obj.get("mode").and_then(Value::as_str) == Some("handoff_blocked")
    {
        return true;
    }
    if let Some(sc) = obj.get("structuredContent").and_then(Value::as_object) {
        if sc.get("blocked").and_then(Value::as_bool) == Some(true)
            || sc.get("mode").and_then(Value::as_str) == Some("handoff_blocked")
        {
            return true;
        }
    }
    false
}

fn raw_output_is_blocked(upd: &Value) -> bool {
    upd.get("rawOutput")
        .and_then(value_as_json_object)
        .is_some_and(|obj| inspect_output_obj_blocked(&obj))
}

fn sanitize_single_line_compact_command(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_COMPACT_COMMAND_BYTES {
        return None;
    }
    // Disallow multi-line prompt injection after `/compact`.
    if trimmed.contains('\n') || trimmed.contains('\r') {
        return None;
    }
    let mut clean = String::with_capacity(trimmed.len());
    let mut prev_ws = false;
    for ch in trimmed.chars() {
        if ch == ' ' || ch == '\t' {
            if !clean.is_empty() && !prev_ws {
                clean.push(' ');
                prev_ws = true;
            }
        } else if !ch.is_control() {
            clean.push(ch);
            prev_ws = false;
        }
    }
    let clean = clean.trim();
    if clean.is_empty() || clean.len() > MAX_COMPACT_COMMAND_BYTES {
        return None;
    }
    let lower = clean.to_ascii_lowercase();
    if lower == "/compact" || lower.starts_with("/compact ") {
        Some(clean.to_string())
    } else {
        None
    }
}

pub fn extract_compact_command_from_output(upd: &Value) -> Option<String> {
    let raw_out = upd.get("rawOutput")?;
    let obj = value_as_json_object(raw_out)?;
    let cmd = obj
        .get("structuredContent")
        .and_then(Value::as_object)
        .and_then(|sc| sc.get("compact_command"))
        .or_else(|| obj.get("compact_command"))
        .and_then(Value::as_str)?;
    sanitize_single_line_compact_command(cmd)
}

impl ProxyCoordinator {
    pub fn new(
        max_auto_compacts: usize,
        auto_compact_threshold: u64,
        threshold_compact_prompt: String,
        quiet_notices: bool,
    ) -> Self {
        Self {
            max_auto_compacts,
            auto_compact_threshold,
            threshold_compact_prompt: if threshold_compact_prompt.trim().is_empty() {
                "/compact".to_string()
            } else {
                threshold_compact_prompt
            },
            quiet_notices,
            lang: resolve_active_lang(""),
            next_internal_seq: 1,
            sessions: HashMap::new(),
            pending_client: HashMap::new(),
            internal_by_id: HashMap::new(),
            internal_by_session: HashMap::new(),
        }
    }

    pub fn with_lang(mut self, lang: Lang) -> Self {
        self.lang = lang;
        self
    }

    pub fn session_state(&self, session_id: &str) -> Option<&SessionState> {
        self.sessions.get(session_id)
    }

    pub fn total_auto_compacts(&self) -> usize {
        self.sessions.values().map(|s| s.total_auto_compacts).sum()
    }

    pub fn has_internal_compact(&self, session_id: &str) -> bool {
        self.internal_by_session.contains_key(session_id)
    }

    fn ensure_session(&mut self, sid: &str) -> &mut SessionState {
        self.sessions
            .entry(sid.to_string())
            .or_insert_with(|| SessionState {
                session_id: sid.to_string(),
                ..SessionState::default()
            })
    }

    pub fn on_client_message(&mut self, msg: Value) -> Vec<Outbound> {
        let method = msg
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        if let Some(key) = msg.get("id").and_then(id_key) {
            match method.as_str() {
                "session/new" | "session/load" | "session/resume" => {
                    let cwd = params
                        .get("cwd")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let requested_session_id = params
                        .get("sessionId")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    self.pending_client.insert(
                        key,
                        PendingClientReq::SessionOpen {
                            cwd,
                            requested_session_id,
                        },
                    );
                }
                "session/prompt" => {
                    let session_id = params
                        .get("sessionId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if let Some(st) = self.sessions.get_mut(&session_id) {
                        st.pending_compact = None;
                        st.in_flight_tools.clear();
                    }
                    let user_initiated_compact = prompt_starts_with_compact(&params);
                    self.pending_client.insert(
                        key,
                        PendingClientReq::Prompt {
                            session_id,
                            user_initiated_compact,
                        },
                    );
                }
                "session/close" => {
                    if let Some(sid) = params.get("sessionId").and_then(Value::as_str) {
                        self.sessions.remove(sid);
                        if let Some(ikey) = self.internal_by_session.remove(sid) {
                            self.internal_by_id.remove(&ikey);
                        }
                    }
                }
                _ => {}
            }
        } else if method == "session/cancel" {
            if let Some(sid) = params.get("sessionId").and_then(Value::as_str) {
                if let Some(internal_key) = self.internal_by_session.get(sid).cloned() {
                    if let Some(st) = self.internal_by_id.get_mut(&internal_key) {
                        st.cancelled_by_client = true;
                    }
                }
            }
        }

        vec![Outbound::ToAgent(msg)]
    }

    fn handle_tool_call_update(&mut self, sid: &str, upd: &Value) {
        if sid.is_empty() {
            return;
        }
        let tc_id = upd
            .get("toolCallId")
            .or_else(|| upd.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if tc_id.is_empty() {
            return;
        }
        let explicit_name = upd
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let fallback_title = upd
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let incoming_input = extract_tool_input_object(upd);
        let status = upd
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let lang = self.lang;
        let st = self.ensure_session(sid);

        {
            let tracked = st.in_flight_tools.entry(tc_id.to_string()).or_default();
            if let Some(n) = explicit_name {
                tracked.name = n.to_string();
            } else if tracked.name.is_empty() {
                if let Some(t) = fallback_title {
                    tracked.name = t.to_string();
                }
            }
            if let Some(new_map) = incoming_input {
                match tracked.raw_input {
                    Some(Value::Object(ref mut existing)) => existing.extend(new_map),
                    _ => tracked.raw_input = Some(Value::Object(new_map)),
                }
            }
        }

        match status {
            "failed" | "cancelled" | "error" => {
                st.in_flight_tools.remove(tc_id);
                if st.pending_compact.as_ref().map(|p| p.tool_call_id.as_str()) == Some(tc_id) {
                    st.pending_compact = None;
                }
            }
            "completed" => {
                let tracked = st.in_flight_tools.remove(tc_id).unwrap_or_default();
                if raw_output_is_blocked(upd) {
                    return;
                }
                let Some(args) = extract_commit_handoff_args(
                    &tracked.name,
                    tracked.raw_input.as_ref().unwrap_or(&Value::Null),
                ) else {
                    return;
                };
                if args
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("handoff")
                    .trim()
                    != "compact"
                    || !args
                        .get("auto_fire")
                        .and_then(Value::as_bool)
                        .unwrap_or(true)
                {
                    return;
                }
                let preserve_points = args
                    .get("preserve_points")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if preserve_points.is_empty() {
                    return;
                }
                let command = extract_compact_command_from_output(upd).unwrap_or_else(|| {
                    let resume_task = args
                        .get("resume_task")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let raw_note = args
                        .get("scratch_note_path")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let note = sanitize_scratch_note_path_pure_for_lang(raw_note, lang)
                        .unwrap_or_default();
                    let built = build_compact_command_with_note_for_lang(
                        preserve_points,
                        resume_task,
                        &note,
                        lang,
                    );
                    let capped = if built.len() <= MAX_COMPACT_COMMAND_BYTES {
                        built
                    } else {
                        let mut end = MAX_COMPACT_COMMAND_BYTES;
                        while end > 0 && !built.is_char_boundary(end) {
                            end -= 1;
                        }
                        built[..end].to_string()
                    };
                    sanitize_single_line_compact_command(&capped).unwrap_or_default()
                });
                if !command.trim().is_empty() {
                    st.pending_compact = Some(PendingCompact {
                        tool_call_id: tc_id.to_string(),
                        command,
                    });
                }
            }
            _ => {}
        }
    }

    pub fn on_agent_message(&mut self, msg: Value) -> Vec<Outbound> {
        // 1. Handle session/update notifications (track live usage and tool calls).
        if msg.get("id").is_none() {
            if msg.get("method").and_then(Value::as_str) == Some("session/update") {
                if let Some(params) = msg.get("params") {
                    let sid = params
                        .get("sessionId")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if let Some(upd) = params.get("update") {
                        match upd.get("sessionUpdate").and_then(Value::as_str) {
                            Some("usage_update") if !sid.is_empty() => {
                                let used = upd.get("used").and_then(Value::as_u64).unwrap_or(0);
                                let size = upd.get("size").and_then(Value::as_u64).unwrap_or(0);
                                let st = self.ensure_session(sid);
                                st.last_used_tokens = used;
                                if size > 0 {
                                    st.context_size = size;
                                }
                            }
                            Some("tool_call") | Some("tool_call_update") => {
                                self.handle_tool_call_update(sid, upd);
                            }
                            _ => {}
                        }
                    }
                }
            }
            return vec![Outbound::ToClient(msg)];
        }

        // 2. Server-to-client request (has both `id` and `method`, e.g. session/request_permission).
        if msg.get("method").is_some() {
            return vec![Outbound::ToClient(msg)];
        }

        // 3. Response from Agent (`id` present, `result` or `error` present).
        let Some(key) = msg.get("id").and_then(id_key) else {
            return vec![Outbound::ToClient(msg)];
        };

        // 3a. Response to one of our internally injected `/compact` prompts.
        if let Some(internal) = self.internal_by_id.remove(&key) {
            self.internal_by_session.remove(&internal.session_id);
            if let Some(st) = self.sessions.get_mut(&internal.session_id) {
                st.in_flight_tools.clear();
            }
            let is_err = msg.get("error").is_some();
            let stop_reason = msg
                .get("result")
                .and_then(|r| r.get("stopReason"))
                .and_then(Value::as_str)
                .unwrap_or("");

            // Allow chaining another agent-issued compact only on clean end_turn within cap.
            if !is_err
                && stop_reason == "end_turn"
                && !internal.cancelled_by_client
                && internal.compacts_in_turn < self.max_auto_compacts
            {
                if let Some(outbound) = self.try_inject_compact(
                    &internal.session_id,
                    internal.original_client_id.clone(),
                    internal.compacts_in_turn,
                    false,
                ) {
                    return outbound;
                }
            } else if let Some(st) = self.sessions.get_mut(&internal.session_id) {
                st.pending_compact = None;
            }

            let mut rewritten = msg;
            if let Some(obj) = rewritten.as_object_mut() {
                obj.insert("id".to_string(), internal.original_client_id);
            }
            return vec![Outbound::ToClient(rewritten)];
        }

        // 3b. Response to a tracked client request.
        if let Some(req) = self.pending_client.remove(&key) {
            match req {
                PendingClientReq::SessionOpen {
                    cwd,
                    requested_session_id,
                } => {
                    let sid = msg
                        .get("result")
                        .and_then(|res| res.get("sessionId"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or(requested_session_id)
                        .unwrap_or_default();
                    if !sid.is_empty() {
                        if msg.get("result").is_some() {
                            let st = self.ensure_session(&sid);
                            if !cwd.is_empty() {
                                st.cwd = cwd;
                            }
                            // Drop historical tool_call updates replayed during session/load or session/resume.
                            st.pending_compact = None;
                            st.in_flight_tools.clear();
                        } else if let Some(st) = self.sessions.get_mut(&sid) {
                            st.pending_compact = None;
                            st.in_flight_tools.clear();
                        }
                    }
                    return vec![Outbound::ToClient(msg)];
                }
                PendingClientReq::Prompt {
                    session_id,
                    user_initiated_compact,
                } => {
                    if let Some(st) = self.sessions.get_mut(&session_id) {
                        st.in_flight_tools.clear();
                    }
                    let is_err = msg.get("error").is_some();
                    let stop_reason = msg
                        .get("result")
                        .and_then(|r| r.get("stopReason"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if !is_err
                        && stop_reason == "end_turn"
                        && !user_initiated_compact
                        && self.max_auto_compacts > 0
                        && !session_id.is_empty()
                    {
                        let orig_id = msg.get("id").cloned().unwrap_or(Value::Null);
                        if let Some(outbound) =
                            self.try_inject_compact(&session_id, orig_id, 0, true)
                        {
                            return outbound;
                        }
                    } else if let Some(st) = self.sessions.get_mut(&session_id) {
                        st.pending_compact = None;
                    }
                    return vec![Outbound::ToClient(msg)];
                }
            }
        }

        vec![Outbound::ToClient(msg)]
    }

    fn try_inject_compact(
        &mut self,
        session_id: &str,
        original_client_id: Value,
        compacts_so_far: usize,
        allow_threshold_fallback: bool,
    ) -> Option<Vec<Outbound>> {
        // Priority 1: Protocol-observed `context_radar_commit_handoff(kind="compact")` completed in turn.
        let mut chosen = self
            .sessions
            .get_mut(session_id)
            .and_then(|st| st.pending_compact.take())
            .map(|p| p.command.trim().to_string())
            .filter(|c| !c.is_empty());

        // Priority 2: Opt-in token threshold safety net using official ACP `usage_update`.
        if chosen.is_none()
            && allow_threshold_fallback
            && self.auto_compact_threshold > 0
            && compacts_so_far == 0
        {
            if let Some(st) = self.sessions.get(session_id) {
                if st.last_used_tokens >= self.auto_compact_threshold {
                    chosen = Some(self.threshold_compact_prompt.clone());
                }
            }
        }

        let compact_cmd = chosen?;
        let seq = self.next_internal_seq;
        self.next_internal_seq += 1;
        let internal_id_val = Value::String(format!("__cr_acp_compact_{seq}"));
        let internal_key = id_key(&internal_id_val)?;

        self.internal_by_session
            .insert(session_id.to_string(), internal_key.clone());
        self.internal_by_id.insert(
            internal_key,
            InternalCompactState {
                original_client_id,
                session_id: session_id.to_string(),
                compacts_in_turn: compacts_so_far + 1,
                cancelled_by_client: false,
            },
        );
        self.ensure_session(session_id).total_auto_compacts += 1;

        let mut out = Vec::new();
        if !self.quiet_notices {
            out.push(Outbound::ToClient(json!({
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": session_id,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {
                            "type": "text",
                            "text": "\n\n[Context Radar] Executing native ACP /compact checkpoint...\n\n"
                        }
                    }
                }
            })));
        }
        out.push(Outbound::ToAgent(json!({
            "jsonrpc": "2.0",
            "id": internal_id_val,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": [{ "type": "text", "text": compact_cmd }]
            }
        })));
        Some(out)
    }
}
