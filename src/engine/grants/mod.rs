//! Relay grant data model, workspace/path scoping helpers, and bilingual handoff prompt builders.

pub mod store;

use std::env;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub(crate) use crate::engine::grants::store::GrantFileSignature;
pub use crate::engine::grants::store::RelayGrantStore;
pub use crate::i18n::{
    build_compact_command, build_compact_command_for_lang,
    build_compact_command_with_note_for_lang, sanitize_scratch_note_path,
    sanitize_scratch_note_path_for_lang, sanitize_scratch_note_path_in_root_for_lang,
    sanitize_scratch_note_path_pure_for_lang,
};
use crate::i18n::{resolve_active_lang, Lang};
use crate::settings::{
    default_data_root, default_plugin_data_dir, expand_tilde, normalize_workspace_uri,
    ACP_PROXY_ENV, GRANTS_PATH_ENV,
};

pub const GRANT_TTL_SEC: f64 = 43_200.0;
pub const GRANT_PRUNE_SEC: f64 = 86_400.0;
pub const RELAY_DISPLAY_SEC: f64 = 600.0;
pub const MAX_PRESERVE_POINTS_BYTES: usize = 8192;
pub const MAX_RESUME_TASK_BYTES: usize = 4096;
pub const MAX_TITLE_BYTES: usize = 512;
pub const MAX_COMPACT_STATUS_BYTES: usize = 160;

pub(crate) fn clip_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

pub(crate) fn sanitize_compact_status(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_COMPACT_STATUS_BYTES
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return None;
    }
    let valid = matches!(
        trimmed,
        "sent" | "acp_compacted" | "skipped" | "fallback_copied"
    ) || trimmed.starts_with("fallback_copied:")
        || trimmed.starts_with("error:");
    valid.then(|| trimmed.to_string())
}

#[inline]
pub fn is_acp_proxy_active() -> bool {
    env::var(ACP_PROXY_ENV)
        .map(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
        .unwrap_or(false)
}

pub fn default_grants_path(data_root: Option<&Path>) -> PathBuf {
    default_grants_path_in(None, data_root)
}

pub fn default_grants_path_in(plugin_data_dir: Option<&Path>, data_root: Option<&Path>) -> PathBuf {
    if let Ok(ov) = env::var(GRANTS_PATH_ENV) {
        let trimmed = ov.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(expand_tilde(trimmed));
        }
    }
    if let Some(pdir) = plugin_data_dir {
        if !pdir.as_os_str().is_empty() {
            return pdir.join("relay_grants.json");
        }
    }
    let root = data_root
        .map(Path::to_path_buf)
        .unwrap_or_else(default_data_root);
    default_plugin_data_dir(&root).join("relay_grants.json")
}

pub fn paths_overlap(a: &str, b: &str) -> bool {
    let na = normalize_workspace_uri(a);
    let nb = normalize_workspace_uri(b);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    let pa = Path::new(&na);
    let pb = Path::new(&nb);
    pa.starts_with(pb) || pb.starts_with(pa)
}

pub fn workspaces_overlap(grant_ws: &str, grant_all: &[String], scope_ws: &str) -> bool {
    let ns = normalize_workspace_uri(scope_ws);
    if ns.is_empty() {
        return true;
    }
    if !grant_ws.trim().is_empty() && paths_overlap(grant_ws, &ns) {
        return true;
    }
    grant_all.iter().any(|w| paths_overlap(w, &ns))
}

#[inline]
pub(crate) fn now_sec() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub(crate) fn random_hex_16() -> String {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0) as u64;
        bytes = (nanos ^ (std::process::id() as u64)).to_le_bytes();
    }
    let mut out = String::with_capacity(16);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn build_handoff_prompt(
    conversation_id: &str,
    preserve_points: &str,
    resume_task: &str,
    scratch_note_path: &str,
    title: &str,
) -> String {
    build_handoff_prompt_for_lang(
        conversation_id,
        preserve_points,
        resume_task,
        scratch_note_path,
        title,
        resolve_active_lang(""),
    )
}

pub fn build_handoff_prompt_for_lang(
    conversation_id: &str,
    preserve_points: &str,
    resume_task: &str,
    scratch_note_path: &str,
    title: &str,
    lang: Lang,
) -> String {
    let zh = lang.is_zh();
    let pts = preserve_points.trim();
    let nxt = resume_task.trim();
    let note = scratch_note_path.trim();
    let src = match (title.trim(), conversation_id.trim()) {
        (t, c) if !t.is_empty() && !c.is_empty() => format!("{t} ({c})"),
        (_, c) if !c.is_empty() => c.to_string(),
        (t, _) if !t.is_empty() => t.to_string(),
        _ if zh => "上一会话".to_string(),
        _ => "previous session".to_string(),
    };

    if zh {
        let mut lines = vec![
            format!(
                "【上下文接力】本会话承接自高水位会话 `{src}`（通过官方 MCP App `target:new` 切换以释放上下文窗口）。"
            ),
            String::new(),
            "## 必须保留的关键上下文、已改文件与约束".to_string(),
            if pts.is_empty() { "（未提供额外要点）" } else { pts }.to_string(),
        ];
        if !note.is_empty() {
            lines.extend([
                String::new(),
                "## 切片摘要备忘（按需读取）".to_string(),
                format!("- `{note}`"),
            ]);
        }
        lines.push(String::new());
        if !nxt.is_empty() {
            lines.extend(["## 下一步任务".to_string(), nxt.to_string()]);
        } else {
            lines.extend([
                "## 下一步".to_string(),
                "请确认以上接力上下文已就绪，并简要汇报当前状态等待指令。".to_string(),
            ]);
        }
        lines.join("\n")
    } else {
        let mut lines = vec![
            format!(
                "[Context Handoff] Continuing from high-context session `{src}` (launched via official MCP App `target:new` to reset the context window)."
            ),
            String::new(),
            "## Key Context, Modified Files & Constraints to Preserve".to_string(),
            if pts.is_empty() { "(No additional notes provided)" } else { pts }.to_string(),
        ];
        if !note.is_empty() {
            lines.extend([
                String::new(),
                "## Distilled Slice Summary (read on demand)".to_string(),
                format!("- `{note}`"),
            ]);
        }
        lines.push(String::new());
        if !nxt.is_empty() {
            lines.extend(["## Next Task to Execute".to_string(), nxt.to_string()]);
        } else {
            lines.extend([
                "## Next Step".to_string(),
                "Confirm the handoff context above is clear and report readiness for the next instruction.".to_string(),
            ]);
        }
        lines.join("\n")
    }
}

fn default_true() -> bool {
    true
}

fn default_ttl() -> f64 {
    GRANT_TTL_SEC
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PanelPrefs {
    #[serde(default = "default_true")]
    pub allow_auto_handoff: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
}

impl Default for PanelPrefs {
    fn default() -> Self {
        Self {
            allow_auto_handoff: true,
            lang: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayGrant {
    pub grant_id: String,
    pub kind: String,
    pub conversation_id: String,
    #[serde(default)]
    pub workspace: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workspaces: Vec<String>,
    #[serde(default)]
    pub title: String,
    pub created_at: f64,
    #[serde(default = "default_ttl")]
    pub ttl_sec: f64,
    #[serde(default)]
    pub created_turns: usize,
    #[serde(default)]
    pub created_checkpoints: usize,
    #[serde(default = "default_true")]
    pub auto_fire: bool,
    #[serde(default)]
    pub claimed: bool,
    #[serde(default)]
    pub claimed_at: f64,
    #[serde(default)]
    pub dismissed: bool,
    #[serde(default)]
    pub preserve_points: String,
    #[serde(default)]
    pub resume_task: String,
    #[serde(default)]
    pub scratch_note_path: String,
    #[serde(default)]
    pub compact_command: String,
    #[serde(default)]
    pub handoff_prompt: String,
    #[serde(default)]
    pub handoff_conversation_id: String,
    #[serde(default)]
    pub handoff_at: f64,
    #[serde(default)]
    pub compact_status: String,
    #[serde(default)]
    pub compact_dispatched_at: f64,
    #[serde(default)]
    pub acp_proxy_active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_subagent_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_auto_handoff: Option<bool>,
}

impl RelayGrant {
    pub(crate) fn display_until(&self) -> Option<f64> {
        let expires = self.created_at + self.ttl_sec;
        if !self.claimed {
            return Some(expires);
        }
        let recorded_at = if !self.handoff_conversation_id.is_empty() {
            self.handoff_at
        } else if !self.compact_status.is_empty() {
            self.compact_dispatched_at
        } else {
            return None;
        };
        let displayed_from = if recorded_at > 0.0 {
            recorded_at
        } else {
            self.claimed_at
        };
        Some(expires.min(displayed_from + RELAY_DISPLAY_SEC))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ClaimOutcome {
    pub claimed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grant_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compact_command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff_conversation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub running_subagent_count: Option<usize>,
}

impl ClaimOutcome {
    pub fn denied(reason: &str) -> Self {
        Self {
            claimed: false,
            reason: Some(reason.into()),
            grant_id: None,
            conversation_id: None,
            workspace: None,
            compact_command: None,
            handoff_prompt: None,
            handoff_conversation_id: None,
            running_subagent_count: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ActionOutcome {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grant_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff_conversation_id: Option<String>,
}

impl ActionOutcome {
    pub(crate) fn failed(reason: &str) -> Self {
        Self {
            ok: false,
            reason: Some(reason.into()),
            grant_id: None,
            handoff_conversation_id: None,
        }
    }
}
