//! Configuration constants, path discovery, typed settings structs, and public re-exports.

pub mod io;
pub mod parse;

use std::collections::HashMap;
use std::env;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::settings::io::{
    load_settings_once, update_settings_file_atomic, SettingsSignature, SettingsWatcher,
};
pub(crate) use crate::settings::io::{
    read_line_bounded, read_line_bounded_with_term, read_regular_file_bounded, AdvisoryFileLock,
    BoundedLine,
};
pub use crate::settings::parse::parse_settings_value;

pub const CONFIG_ENV: &str = "CONTEXT_RADAR_CONFIG";
pub const DATA_ROOT_ENV: &str = "CONTEXT_RADAR_DATA_ROOT";
pub const PLUGIN_DATA_ENV: &str = "CONTEXT_RADAR_PLUGIN_DATA";
pub const DISABLE_DISK_CACHE_ENV: &str = "CONTEXT_RADAR_DISABLE_DISK_CACHE";
pub const INDEX_CACHE_PATH_ENV: &str = "CONTEXT_RADAR_INDEX_PATH";
pub const GRANTS_PATH_ENV: &str = "CONTEXT_RADAR_GRANTS_PATH";
pub const PANEL_HTML_ENV: &str = "CONTEXT_RADAR_PANEL_HTML";
pub const LANG_ENV: &str = "CONTEXT_RADAR_LANG";
pub const WORKSPACE_ENV: &str = "CONTEXT_RADAR_WORKSPACE";
pub const CONVERSATION_ID_ENV: &str = "CONTEXT_RADAR_CONVERSATION_ID";
pub const ACP_PROXY_ENV: &str = "CONTEXT_RADAR_ACP_PROXY";
pub const AGY_AUTO_COMPACT_OVERRIDE_ENV: &str = "AGY_CLI_AUTO_COMPACT_OVERRIDE";
pub const AGY_BIN_ENV: &str = "AGY_BIN";

#[cfg(all(
    unix,
    any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )
))]
pub(crate) const UNIX_O_NOFOLLOW: i32 = 0x0100;
#[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
pub(crate) const UNIX_O_NOFOLLOW: i32 = 0o100000;
#[cfg(all(
    target_os = "linux",
    not(any(target_arch = "aarch64", target_arch = "arm"))
))]
pub(crate) const UNIX_O_NOFOLLOW: i32 = 0o400000;

#[cfg(all(
    unix,
    any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )
))]
pub(crate) const UNIX_O_NONBLOCK: i32 = 0x0004;
#[cfg(target_os = "linux")]
pub(crate) const UNIX_O_NONBLOCK: i32 = 0o4000;

pub(crate) const MAX_CONFIG_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

pub const DEFAULT_CONTEXT_LIMIT: u64 = 512_000;
pub const DEFAULT_WARN_THRESHOLD: u64 = 300_000;
pub const DEFAULT_COMPACT_THRESHOLD: u64 = 360_000;
pub const DEFAULT_CRITICAL_THRESHOLD: u64 = 430_000;
pub const DEFAULT_POST_COMPACT_BASE: u64 = 20_500;
pub const DEFAULT_SUBAGENT_SILENT_TIMEOUT_SEC: f64 = 3600.0;
pub const DEFAULT_FX_RATE: f64 = 7.2;
pub const DEFAULT_CURRENCY_CODE: &str = "USD";
pub const DEFAULT_CURRENCY_SYMBOL: &str = "$";

const DATA_ROOT_CANDIDATES: &[&str] = &["antigravity", "antigravity-ide", "antigravity-cli"];
const DISABLE_TOKENS: &[&str] = &["none", "off", "disabled", "/dev/null"];

#[cfg(unix)]
pub(crate) fn current_euid() -> u32 {
    extern "C" {
        fn geteuid() -> u32;
    }
    unsafe { geteuid() }
}

pub(crate) fn is_safe_id(cid: &str) -> bool {
    let b = cid.as_bytes();
    if b.is_empty() || b.len() > 128 || b[0] == b'.' || cid.contains("..") {
        return false;
    }
    b.iter()
        .all(|&c| c.is_ascii_alphanumeric() || c == b'.' || c == b'_' || c == b'-')
}

pub(crate) fn validate_pref_lang(raw: &str) -> Result<Option<&'static str>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        Ok(None)
    } else if trimmed.eq_ignore_ascii_case("en") {
        Ok(Some("en"))
    } else if trimmed.eq_ignore_ascii_case("zh-cn") {
        Ok(Some("zh-CN"))
    } else {
        Err("invalid lang preference; expected auto, en, or zh-CN".to_string())
    }
}

pub(crate) fn validate_pref_currency(raw: &str) -> Result<Option<&'static str>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        Ok(None)
    } else if trimmed.eq_ignore_ascii_case("USD") {
        Ok(Some("USD"))
    } else if trimmed.eq_ignore_ascii_case("CNY") {
        Ok(Some("CNY"))
    } else {
        Err("invalid currency_code; expected auto, USD, or CNY".to_string())
    }
}

pub(crate) fn validate_pref_theme(raw: &str) -> Result<&'static str, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("system")
        || trimmed.eq_ignore_ascii_case("auto")
    {
        Ok("system")
    } else if trimmed.eq_ignore_ascii_case("light") {
        Ok("light")
    } else if trimmed.eq_ignore_ascii_case("dark") {
        Ok("dark")
    } else {
        Err("invalid theme; expected system, auto, light, or dark".to_string())
    }
}

pub(crate) fn validate_pref_last_host_theme(raw: &str) -> Result<&'static str, String> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("light") {
        Ok("light")
    } else if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("dark") {
        Ok("dark")
    } else {
        Err("invalid last_host_theme; expected light or dark".to_string())
    }
}

pub fn user_home_dir() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn expand_tilde(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed == "~" {
        return user_home_dir().to_string_lossy().into_owned();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return user_home_dir().join(rest).to_string_lossy().into_owned();
    }
    trimmed.to_string()
}

#[inline]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Canonical workspace URI/path normalizer shared across ledger, grants, and boot guard.
pub fn normalize_workspace_uri(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let decoded = if let Some(rest) = trimmed.strip_prefix("file://") {
        percent_decode(rest)
    } else {
        trimmed.to_string()
    };
    if decoded.len() > 1 {
        decoded.trim_end_matches('/').to_string()
    } else {
        decoded
    }
}

fn candidate_root_activity_ns(root: &Path) -> Option<i128> {
    if !root.is_dir() {
        return None;
    }
    let mut best_ns: Option<i128> = None;
    for rel in [
        "conversation_summaries.db",
        "conversation_summaries.db-wal",
        "conversations",
    ] {
        if let Ok(m) = fs::metadata(root.join(rel)) {
            let ns = (m.mtime() as i128) * 1_000_000_000 + (m.mtime_nsec() as i128);
            best_ns = Some(best_ns.map_or(ns, |prev| prev.max(ns)));
        }
    }
    best_ns
}

pub fn select_data_root_from_home(home: &Path) -> PathBuf {
    let gemini_dir = home.join(".gemini");
    let mut best_active: Option<(i128, usize, PathBuf)> = None;
    let mut first_existing_dir: Option<PathBuf> = None;

    for (idx, name) in DATA_ROOT_CANDIDATES.iter().enumerate() {
        let cand = gemini_dir.join(name);
        if cand.is_dir() && first_existing_dir.is_none() {
            first_existing_dir = Some(cand.clone());
        }
        if let Some(ts) = candidate_root_activity_ns(&cand) {
            if best_active
                .as_ref()
                .is_none_or(|(pts, pidx, _)| ts > *pts || (ts == *pts && idx < *pidx))
            {
                best_active = Some((ts, idx, cand));
            }
        }
    }

    best_active
        .map(|(_, _, chosen)| chosen)
        .or(first_existing_dir)
        .unwrap_or_else(|| gemini_dir.join("antigravity"))
}

pub fn default_data_root() -> PathBuf {
    default_data_root_for_plugin_data(None)
}

pub fn infer_data_root_from_plugin_data(plugin_data_dir: &Path) -> Option<PathBuf> {
    let parent = plugin_data_dir.parent()?;
    if parent.file_name().and_then(|s| s.to_str()) != Some("plugin_data") {
        return None;
    }
    let root = parent.parent()?;
    let root_name = root.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let looks_like_host = DATA_ROOT_CANDIDATES.contains(&root_name)
        || root.join("conversations").is_dir()
        || root.join("conversation_summaries.db").is_file();
    looks_like_host.then(|| root.to_path_buf())
}

pub fn default_data_root_for_plugin_data(plugin_data_dir: Option<&Path>) -> PathBuf {
    if let Ok(val) = env::var(DATA_ROOT_ENV) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(expand_tilde(trimmed));
        }
    }
    if let Some(inferred) = plugin_data_dir.and_then(infer_data_root_from_plugin_data) {
        return inferred;
    }
    select_data_root_from_home(&user_home_dir())
}

pub fn resolve_agy_bin(explicit: Option<&str>) -> PathBuf {
    if let Some(raw) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return PathBuf::from(expand_tilde(raw));
    }
    if let Ok(env_bin) = env::var(AGY_BIN_ENV) {
        let trimmed = env_bin.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(expand_tilde(trimmed));
        }
    }
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            let cand = dir.join("agy");
            if cand.is_file() {
                return cand;
            }
        }
    }
    let local_bin = user_home_dir().join(".local").join("bin").join("agy");
    if local_bin.is_file() {
        return local_bin;
    }
    PathBuf::from("agy")
}

pub fn default_plugin_data_dir(data_root: &Path) -> PathBuf {
    if let Ok(val) = env::var(PLUGIN_DATA_ENV) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(expand_tilde(trimmed));
        }
    }
    data_root.join("plugin_data").join("context-radar-mcp")
}

pub fn is_disable_token(val: &str) -> bool {
    let lower = val.trim().to_ascii_lowercase();
    DISABLE_TOKENS.iter().any(|t| *t == lower)
}

pub fn abbreviate_home_path(path: &Path) -> String {
    let home = user_home_dir();
    if let Ok(rel) = path.strip_prefix(&home) {
        if rel.as_os_str().is_empty() {
            "~".to_string()
        } else {
            format!("~/{}", rel.to_string_lossy())
        }
    } else {
        path.to_string_lossy().into_owned()
    }
}

pub fn resolve_settings_path(explicit: Option<&str>) -> Option<PathBuf> {
    resolve_settings_path_with_plugin_data(explicit, None)
}

pub fn resolve_settings_path_with_plugin_data(
    explicit: Option<&str>,
    plugin_data_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(raw) = explicit {
        let trimmed = raw.trim();
        return (!trimmed.is_empty() && !is_disable_token(trimmed))
            .then(|| PathBuf::from(expand_tilde(trimmed)));
    }
    if let Ok(env_val) = env::var(CONFIG_ENV) {
        let trimmed = env_val.trim();
        if !trimmed.is_empty() {
            return (!is_disable_token(trimmed)).then(|| PathBuf::from(expand_tilde(trimmed)));
        }
    }
    let plugin_cand = plugin_data_dir
        .filter(|d| !d.as_os_str().is_empty())
        .map(|d| d.join("settings.json"));
    if let Some(ref p) = plugin_cand {
        if p.is_file() {
            return Some(p.clone());
        }
    }
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            let xdg_path = PathBuf::from(expand_tilde(trimmed))
                .join("context-radar-mcp")
                .join("settings.json");
            if xdg_path.is_file() {
                return Some(xdg_path);
            }
        }
    }
    let legacy_path = user_home_dir()
        .join(".config")
        .join("context-radar-mcp")
        .join("settings.json");
    if legacy_path.is_file() {
        return Some(legacy_path);
    }
    Some(plugin_cand.unwrap_or(legacy_path))
}

#[derive(Debug, Clone)]
pub struct ContextConfig {
    pub default_limit: u64,
    pub warn_threshold: u64,
    pub compact_threshold: u64,
    pub critical_threshold: u64,
    pub est_post_compact_base: u64,
    pub subagent_silent_timeout_sec: f64,
    pub enable_disk_cache: bool,
    pub disk_cache_path: String,
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            default_limit: DEFAULT_CONTEXT_LIMIT,
            warn_threshold: DEFAULT_WARN_THRESHOLD,
            compact_threshold: DEFAULT_COMPACT_THRESHOLD,
            critical_threshold: DEFAULT_CRITICAL_THRESHOLD,
            est_post_compact_base: DEFAULT_POST_COMPACT_BASE,
            subagent_silent_timeout_sec: DEFAULT_SUBAGENT_SILENT_TIMEOUT_SEC,
            enable_disk_cache: true,
            disk_cache_path: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RateOverrideRule {
    pub match_prefix: Vec<String>,
    pub match_exact: Vec<String>,
    pub match_contains: Vec<String>,
    pub input_per_m: f64,
    pub cache_read_per_m: f64,
    pub cache_write_per_m: f64,
    pub output_per_m: f64,
    pub context_limit: u64,
    pub source: String,
    pub tier_threshold: u64,
    pub tier_input: f64,
    pub tier_cache_read: f64,
    pub tier_cache_write: f64,
    pub tier_output: f64,
}

#[derive(Debug, Clone)]
pub struct ModelRateInput {
    pub input_per_m: f64,
    pub cache_read_per_m: f64,
    pub cache_write_per_m: f64,
    pub output_per_m: f64,
    pub context_limit: u64,
    pub source: String,
    pub tier_threshold: u64,
    pub tier_input: f64,
    pub tier_cache_read: f64,
    pub tier_cache_write: f64,
    pub tier_output: f64,
}

#[derive(Debug, Clone)]
pub struct PricingConfig {
    pub currency_code: String,
    pub currency_symbol: String,
    pub currency_configured: bool,
    pub fx_rate: f64,
    pub fx_rate_configured: bool,
    pub external_fxrate_path: String,
    pub external_models_path: String,
    pub overrides: Vec<RateOverrideRule>,
    pub models: HashMap<String, ModelRateInput>,
    pub short_labels: Vec<(String, String)>,
}

impl Default for PricingConfig {
    fn default() -> Self {
        Self {
            currency_code: String::new(),
            currency_symbol: String::new(),
            currency_configured: false,
            fx_rate: DEFAULT_FX_RATE,
            fx_rate_configured: false,
            external_fxrate_path: String::new(),
            external_models_path: String::new(),
            overrides: Vec::new(),
            models: HashMap::new(),
            short_labels: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BudgetTierSpec {
    pub profile_id: String,
    pub label: String,
    pub min_ctx: u64,
    pub recommend_ctx: u64,
    pub urgent_ctx: u64,
    pub min_turns_since_ckpt: usize,
    pub min_remaining_turns: usize,
}

#[derive(Debug, Clone)]
pub struct TierMatchRule {
    pub profile: String,
    pub match_any: Vec<String>,
    pub require_all: Vec<String>,
    pub exclude_any: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct BudgetsConfig {
    pub default_profile: String,
    pub profiles: HashMap<String, BudgetTierSpec>,
    pub profile_rules: Vec<TierMatchRule>,
}

impl Default for BudgetsConfig {
    fn default() -> Self {
        Self {
            default_profile: "standard".to_string(),
            profiles: HashMap::new(),
            profile_rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct GuardsConfig {
    pub boot: Value,
    pub exec_gate: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiConfig {
    pub poll_interval_sec: u64,
    pub bg_poll_interval_sec: i64,
    pub allow_auto_handoff: Option<bool>,
    pub theme: String,
    pub last_host_theme: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            poll_interval_sec: 0,
            bg_poll_interval_sec: 0,
            allow_auto_handoff: None,
            theme: "system".to_string(),
            last_host_theme: "dark".to_string(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub generation: u64,
    pub source_path: String,
    pub settings_error: Option<String>,
    pub lang: String,
    pub context: ContextConfig,
    pub pricing: PricingConfig,
    pub budgets: BudgetsConfig,
    pub guards: GuardsConfig,
    pub ui: UiConfig,
}

#[derive(Debug, Clone, Default)]
pub struct SettingsPatch {
    pub lang: Option<String>,
    pub currency_code: Option<String>,
    pub fx_rate: Option<f64>,
    pub poll_interval_sec: Option<u64>,
    pub bg_poll_interval_sec: Option<i64>,
    pub allow_auto_handoff: Option<bool>,
    pub compact_threshold: Option<u64>,
    pub theme: Option<String>,
    pub last_host_theme: Option<String>,
}
