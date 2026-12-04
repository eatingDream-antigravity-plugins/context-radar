//! Official Agent Client Protocol (ACP v1) pure-protocol thin client proxy and headless runner.
//!
//! Enables autonomous in-place `/compact` (and compact-and-continue) on `agy acp`
//! sessions with zero local SQLite, Protobuf, or `relay_grants.json` coupling.

mod coordinator;
mod runner;

use std::path::PathBuf;

use serde::Serialize;
use serde_json::Value;

use crate::settings::resolve_agy_bin;

pub use coordinator::{
    extract_compact_command_from_output, is_commit_handoff_tool_name, prompt_starts_with_compact,
    Outbound, PendingCompact, ProxyCoordinator, SessionState,
};
pub use runner::{
    append_proxy_log_line, parse_and_run_acp_headless, parse_and_run_acp_proxy, run_acp_headless,
    run_acp_proxy,
};

pub const DEFAULT_MAX_AUTO_COMPACTS: usize = 2;
pub const MAX_COMPACT_COMMAND_BYTES: usize = 4096;
pub(crate) const ACP_CHANNEL_BOUND: usize = 256;
pub(crate) const CLIENT_NAME: &str = "context-radar-mcp";
pub(crate) const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct AcpProxyConfig {
    pub agy_bin: PathBuf,
    pub agy_args: Vec<String>,
    pub max_auto_compacts: usize,
    pub auto_compact_threshold: u64,
    pub threshold_compact_prompt: String,
    pub native_auto_compact: Option<String>,
    pub quiet_notices: bool,
    pub log_file: Option<PathBuf>,
}

impl AcpProxyConfig {
    pub fn default_with_args(agy_args: Vec<String>) -> Self {
        Self {
            agy_bin: resolve_agy_bin(None),
            agy_args,
            max_auto_compacts: DEFAULT_MAX_AUTO_COMPACTS,
            auto_compact_threshold: 0,
            threshold_compact_prompt: "/compact".to_string(),
            native_auto_compact: None,
            quiet_notices: false,
            log_file: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AcpRunConfig {
    pub proxy: AcpProxyConfig,
    pub cwd: PathBuf,
    pub prompt: String,
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub mode: Option<String>,
    pub auto_approve: bool,
    pub json_output: bool,
    pub extra_mcp_servers: Vec<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AcpRunReport {
    pub session_id: String,
    pub stop_reason: String,
    pub response: String,
    pub auto_compacts: usize,
    pub final_used_tokens: u64,
    pub context_size: u64,
    pub usage: Value,
}
