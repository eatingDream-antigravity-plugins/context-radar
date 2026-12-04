//! Telemetry data types, time/rounding utilities, and zero-alloc streaming FNV-1a snapshot digest.

use std::io::{self, Write};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::engine::grants::{PanelPrefs, RelayGrant};
use crate::i18n::{resolve_active_lang, Lang};
use crate::ledger::{parse_iso_ts_secs, LiveStepProbe, SummaryRecord};

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ColdCacheBreakdown {
    pub turn_start_cold: usize,
    pub mid_loop_cold: usize,
    pub post_compact_cold: usize,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct MidLoopBreakdown {
    pub slow_turn_self_expiry: usize,
    pub replica_spillover: usize,
    pub model_switch_cold: usize,
    pub other: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidLoopSubReason {
    None,
    SlowTurnSelfExpiry,
    ReplicaSpillover,
    ModelSwitchCold,
    Other,
}

impl MidLoopSubReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "",
            Self::SlowTurnSelfExpiry => "slow_turn_self_expiry",
            Self::ReplicaSpillover => "replica_spillover",
            Self::ModelSwitchCold => "model_switch_cold",
            Self::Other => "other",
        }
    }

    pub fn label_and_reason_for_lang(
        self,
        lang: Lang,
        ttl_sec: u64,
        partial: bool,
    ) -> (&'static str, &'static str) {
        let zh = lang.is_zh();
        match self {
            Self::None => ("", ""),
            Self::SlowTurnSelfExpiry => match (zh, ttl_sec) {
                (true, 180) => (
                    "缓存过期",
                    "这一轮超过了缓存有效期（约 3 分钟），只能重算。",
                ),
                (false, 180) => (
                    "Cache expired",
                    "This turn ran past the cache lifetime (~3 min), so it was rebuilt.",
                ),
                (true, 240) => (
                    "缓存过期",
                    "这一轮超过了缓存有效期（约 4 分钟），只能重算。",
                ),
                (false, 240) => (
                    "Cache expired",
                    "This turn ran past the cache lifetime (~4 min), so it was rebuilt.",
                ),
                (true, _) => (
                    "缓存过期",
                    "这一轮超过了缓存有效期（约 5 分钟），只能重算。",
                ),
                (false, _) => (
                    "Cache expired",
                    "This turn ran past the cache lifetime (~5 min), so it was rebuilt.",
                ),
            },
            Self::ReplicaSpillover => {
                if zh {
                    ("缓存被清", "服务端繁忙，缓存被清掉了。")
                } else {
                    ("Cache dropped", "The server cleared the cache under load.")
                }
            }
            Self::ModelSwitchCold => {
                if zh {
                    ("换了模型", "换模型后用不上之前的缓存。")
                } else {
                    (
                        "Model switched",
                        "A different model can't reuse the old cache.",
                    )
                }
            }
            Self::Other => {
                ColdCacheKind::MidLoop.label_and_reason_for_lang_with_ttl(lang, partial, ttl_sec)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColdCacheKind {
    None,
    TurnStart,
    MidLoop,
    PostCompact,
}

impl ColdCacheKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "",
            Self::TurnStart => "turn_start_cold",
            Self::MidLoop => "mid_loop_cold",
            Self::PostCompact => "post_compact_cold",
        }
    }

    pub fn label_and_reason(self) -> (&'static str, &'static str) {
        self.label_and_reason_for_lang(resolve_active_lang(""), false)
    }

    pub fn label_and_reason_for_lang(
        self,
        lang: Lang,
        partial: bool,
    ) -> (&'static str, &'static str) {
        self.label_and_reason_for_lang_with_ttl(lang, partial, 300)
    }

    pub fn label_and_reason_for_lang_with_ttl(
        self,
        lang: Lang,
        partial: bool,
        ttl_sec: u64,
    ) -> (&'static str, &'static str) {
        let zh = lang.is_zh();
        match self {
            Self::None => ("", ""),
            Self::TurnStart => {
                if zh {
                    (
                        "新一轮未命中",
                        if partial {
                            "只用上了开头一部分缓存。"
                        } else if ttl_sec == 180 {
                            "新一轮超过了约 3 分钟的缓存有效期，没有用上缓存。"
                        } else if ttl_sec == 240 {
                            "新一轮超过了约 4 分钟的缓存有效期，没有用上缓存。"
                        } else {
                            "新一轮没有用上缓存。"
                        },
                    )
                } else {
                    (
                        "New-turn miss",
                        if partial {
                            "Only the start of the context was reused."
                        } else if ttl_sec == 180 {
                            "The new turn ran past the ~3 min cache lifetime."
                        } else if ttl_sec == 240 {
                            "The new turn ran past the ~4 min cache lifetime."
                        } else {
                            "The new turn didn't hit the cache."
                        },
                    )
                }
            }
            Self::MidLoop => {
                if partial {
                    if zh {
                        ("部分复用", "只用上了开头一部分缓存。")
                    } else {
                        ("Partly reused", "Only the start of the context was reused.")
                    }
                } else if zh {
                    ("中途失效", "这一轮中途缓存失效了。")
                } else {
                    ("Lost mid-turn", "The cache broke during the turn.")
                }
            }
            Self::PostCompact => {
                if zh {
                    ("压缩后重建", "/compact 之后需要重建，属正常。")
                } else {
                    ("After compact", "Expected rebuild after /compact.")
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveModelWindow {
    pub cid: String,
    pub model_key: String,
    pub min_ts: f64,
    pub max_ts: f64,
    pub is_active: bool,
    pub is_carbon: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColdTurnClassification {
    pub kind: ColdCacheKind,
    pub sub_reason: MidLoopSubReason,
    pub partial: bool,
}

#[inline]
pub fn now_epoch_sec() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[inline]
pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[inline]
pub(crate) fn round_dp(v: f64, decimals: i32) -> f64 {
    let f = 10f64.powi(decimals);
    (v * f).round() / f
}

pub fn parse_iso_ts(raw: &str) -> f64 {
    parse_iso_ts_secs(raw)
}

pub(crate) const SIDE_QUESTION_RECENT_PROBE_SEC: f64 = 60.0;

#[inline]
pub(crate) fn is_side_question_active(
    killed: bool,
    eff_mtime: f64,
    now_ts: f64,
    probe: Option<&LiveStepProbe>,
    latest_turn_step_idx: i64,
) -> bool {
    if killed {
        return false;
    }
    let Some(p) = probe else { return false };
    if p.live_phase.is_empty() || p.live_active_step_idx < latest_turn_step_idx {
        return false;
    }
    eff_mtime > 0.0 && (now_ts - eff_mtime).max(0.0) <= SIDE_QUESTION_RECENT_PROBE_SEC
}

pub fn format_utc_iso(ts_sec: f64) -> String {
    if !ts_sec.is_finite() || ts_sec <= 0.0 {
        return String::new();
    }
    let secs = ts_sec.trunc() as i64;
    let nanos = ((ts_sec.fract().max(0.0)) * 1_000_000_000.0).min(999_999_999.0) as u32;
    DateTime::<Utc>::from_timestamp(secs, nanos)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_default()
}

pub(crate) fn subagent_idle_at(
    summary: &SummaryRecord,
    last_ts: f64,
    silent_timeout_sec: f64,
) -> Option<f64> {
    (!summary.killed
        && summary.status != "CASCADE_RUN_STATUS_RUNNING"
        && summary.not_fully_idle
        && last_ts > 0.0)
        .then_some(last_ts + silent_timeout_sec)
}

pub fn is_subagent_active(
    summary: Option<&SummaryRecord>,
    last_ts: f64,
    now_ts: f64,
    silent_timeout_sec: f64,
) -> bool {
    let Some(s) = summary else { return false };
    !s.killed
        && (s.status == "CASCADE_RUN_STATUS_RUNNING" || s.not_fully_idle)
        && subagent_idle_at(s, last_ts, silent_timeout_sec).is_none_or(|until| now_ts <= until)
}

#[inline]
pub fn bucket_live_elapsed_sec(raw_sec: u64) -> u64 {
    if raw_sec < 5 {
        0
    } else if raw_sec < 60 {
        (raw_sec / 5) * 5
    } else {
        (raw_sec / 10) * 10
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionTelemetry {
    pub id: String,
    pub conversation_id: String,
    pub short_id: String,
    pub title: String,
    pub agent_name: String,
    pub parent_id: String,
    pub is_subagent: bool,
    pub is_side_question: bool,
    pub is_running: bool,
    pub not_fully_idle: bool,
    pub is_active: bool,
    pub run_state: String,
    pub live_status: String,
    pub live_phase: String,
    pub live_elapsed_sec: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub live_error: String,
    pub killed: bool,
    pub archived: bool,
    pub pinned: bool,
    pub status: String,
    pub workspace: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub workspaces: Vec<String>,
    pub workspace_name: String,
    pub model: String,
    pub model_display: String,
    pub model_short: String,
    pub cache_ttl_sec: u64,
    pub pricing_known: bool,
    pub profile_label: String,
    pub min_compact_tokens: u64,
    pub recommend_compact_tokens: u64,
    pub urgent_compact_tokens: u64,
    pub just_compacted: bool,
    pub cross_model_compact: bool,
    pub compact_summary_kb: f64,
    pub pre_compact_tokens: u64,
    pub checkpoint_count: usize,
    pub turns_since_compact: usize,
    pub recent_cold_rebuild: bool,
    pub latest_context_tokens: u64,
    pub remaining_context_tokens: u64,
    pub peak_context_tokens: u64,
    pub context_limit: u64,
    pub context_pct: f64,
    pub level: String,
    pub suggest_compact: bool,
    pub turns: usize,
    pub cache_hit_rate: f64,
    pub latest_cache_hit_rate: f64,
    pub cold_cache_count: usize,
    pub cold_cache_breakdown: ColdCacheBreakdown,
    pub mid_loop_breakdown: MidLoopBreakdown,
    pub turn_start_cold_count: usize,
    pub mid_loop_cold_count: usize,
    pub post_compact_cold_count: usize,
    pub median_ttft_ms: u64,
    pub median_stream_tps: f64,
    pub latest_ttft_ms: u64,
    pub latest_stream_tps: f64,
    pub e2e_tps: f64,
    pub total_input_tokens: u64,
    pub total_cache_read_tokens: u64,
    pub total_output_tokens: u64,
    pub total_thinking_tokens: u64,
    pub total_response_tokens: u64,
    pub thinking_share_pct: f64,
    pub last_loop_steps: usize,
    pub last_loop_output_tokens: u64,
    pub last_loop_thinking_tokens: u64,
    pub last_loop_cost_usd: f64,
    pub last_loop_cost_cny: f64,
    pub cost_usd: f64,
    pub cost_cny: f64,
    pub currency_code: String,
    pub currency_symbol: String,
    pub summary_modified_ts: f64,
    pub sidebar_sort_ts: f64,
    pub last_active_ts: f64,
    pub last_active_iso: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subagents: Vec<SessionTelemetry>,
    pub running_subagent_count: usize,
    pub history_subagent_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effective_last_active_ts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_cost_usd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_cost_cny: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TurnViewRow {
    pub turn: usize,
    pub step_idx: i64,
    pub is_checkpoint: bool,
    pub time_iso: String,
    pub model: String,
    pub model_display: String,
    pub context_tokens: u64,
    pub input_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    pub thinking_tokens: u64,
    pub response_tokens: u64,
    pub cache_hit_rate: f64,
    pub is_cold_cache: bool,
    pub is_partial_cold: bool,
    pub cold_cache_kind: String,
    pub cold_cache_label: String,
    pub cold_cache_reason: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cold_cache_sub_reason: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cold_cache_sub_label: String,
    pub ttft_ms: u64,
    pub total_ms: u64,
    pub stream_tps: f64,
    pub e2e_tps: f64,
    pub cost_usd: f64,
    pub cost_cny: f64,
    pub currency_code: String,
    pub currency_symbol: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SnapshotThresholds {
    pub warn: u64,
    pub compact: u64,
    pub critical: u64,
    pub max: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SnapshotSummary {
    pub total_db_files: usize,
    pub total_main_count: usize,
    pub total_subagent_count: usize,
    pub total_archived_count: usize,
    pub archived_hidden_count: usize,
    pub history_subagents_hidden_count: usize,
    pub shown_main_count: usize,
    pub shown_subagent_count: usize,
    pub running_main_count: usize,
    pub running_subagent_count: usize,
    pub active_carbon_count: usize,
    pub carbon_concurrency_warning: bool,
    pub compact_needed_count: usize,
    pub critical_count: usize,
    pub compacting_count: usize,
    pub error_session_count: usize,
    pub total_cost_usd: f64,
    pub total_cost_cny: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UiSettingsSnapshot {
    pub lang: String,
    pub currency_code: String,
    pub fx_rate: f64,
    pub poll_interval_sec: u64,
    pub bg_poll_interval_sec: i64,
    pub allow_auto_handoff: bool,
    pub compact_threshold: u64,
    pub theme: String,
    pub last_host_theme: String,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Serialize)]
pub struct OverviewSnapshot {
    pub mode: String,
    pub unchanged: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub stale: bool,
    pub digest: String,
    pub server_ms: u64,
    pub generated_at: String,
    pub generated_ts: f64,
    #[serde(skip)]
    pub(crate) refresh_at: f64,
    pub lang: String,
    pub fx_rate: f64,
    pub fx_source: String,
    pub currency_code: String,
    pub currency_symbol: String,
    pub currency_explicit: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub daemon_workspace: String,
    pub show_history_subagents: bool,
    pub thresholds: SnapshotThresholds,
    pub summary: SnapshotSummary,
    #[serde(skip_serializing_if = "is_zero")]
    pub active_carbon_count: usize,
    #[serde(skip_serializing_if = "is_false")]
    pub carbon_concurrency_warning: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carbon_concurrency_note: Option<String>,
    pub sessions: Vec<SessionTelemetry>,
    #[serde(skip)]
    pub(crate) cached_session_jsons: Option<Arc<Vec<Arc<str>>>>,
    pub orphan_subagents: Vec<SessionTelemetry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<PanelPrefs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ui_settings: Option<UiSettingsSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_grant: Option<RelayGrant>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionTurnsPayload {
    pub mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub conversation_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionTelemetry>,
    pub total_turns: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cold_cache_breakdown: Option<ColdCacheBreakdown>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mid_loop_breakdown: Option<MidLoopBreakdown>,
    pub turns: Vec<TurnViewRow>,
}

/// Zero-allocation streaming FNV-1a 64-bit writer for `serde_json::to_writer`.
struct FnvWriter(u64);

impl Write for FnvWriter {
    #[inline]
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut h = self.0;
        for &b in buf {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        self.0 = h;
        Ok(buf.len())
    }

    #[inline]
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn write_json_field<W: Write, T: Serialize + ?Sized>(
    w: &mut W,
    prefix: &[u8],
    val: &T,
) -> io::Result<()> {
    w.write_all(prefix)?;
    serde_json::to_writer(&mut *w, val).map_err(io::Error::other)
}

fn write_raw_json_array<W: Write>(w: &mut W, items: &[Arc<str>]) -> io::Result<()> {
    w.write_all(b"[")?;
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            w.write_all(b",")?;
        }
        w.write_all(item.as_bytes())?;
    }
    w.write_all(b"]")
}

/// Streams an [`OverviewSnapshot`] as JSON directly to `w`, splicing pre-serialized per-session
/// JSON slices verbatim when cached so steady-state deltas serialize only O(Δ) sessions.
pub fn write_overview_snapshot_json<W: Write>(
    w: &mut W,
    snap: &OverviewSnapshot,
) -> io::Result<()> {
    write_overview_snapshot_json_with_ms(w, snap, None)
}

pub fn write_overview_snapshot_json_with_ms<W: Write>(
    w: &mut W,
    snap: &OverviewSnapshot,
    server_ms_override: Option<u64>,
) -> io::Result<()> {
    let eff_ms = server_ms_override.unwrap_or(snap.server_ms);
    let Some(ref jsons) = snap.cached_session_jsons else {
        if server_ms_override.is_none() || eff_ms == snap.server_ms {
            return serde_json::to_writer(w, snap).map_err(io::Error::other);
        }
        let mut owned = snap.clone();
        owned.server_ms = eff_ms;
        return serde_json::to_writer(w, &owned).map_err(io::Error::other);
    };
    if jsons.len() != snap.sessions.len() {
        if server_ms_override.is_none() || eff_ms == snap.server_ms {
            return serde_json::to_writer(w, snap).map_err(io::Error::other);
        }
        let mut owned = snap.clone();
        owned.server_ms = eff_ms;
        return serde_json::to_writer(w, &owned).map_err(io::Error::other);
    }
    write_json_field(w, b"{\"mode\":", &snap.mode)?;
    write_json_field(w, b",\"unchanged\":", &snap.unchanged)?;
    if snap.stale {
        w.write_all(b",\"stale\":true")?;
    }
    write_json_field(w, b",\"digest\":", &snap.digest)?;
    write_json_field(w, b",\"server_ms\":", &eff_ms)?;
    write_json_field(w, b",\"generated_at\":", &snap.generated_at)?;
    write_json_field(w, b",\"generated_ts\":", &snap.generated_ts)?;
    write_json_field(w, b",\"lang\":", &snap.lang)?;
    write_json_field(w, b",\"fx_rate\":", &snap.fx_rate)?;
    write_json_field(w, b",\"fx_source\":", &snap.fx_source)?;
    write_json_field(w, b",\"currency_code\":", &snap.currency_code)?;
    write_json_field(w, b",\"currency_symbol\":", &snap.currency_symbol)?;
    write_json_field(w, b",\"currency_explicit\":", &snap.currency_explicit)?;
    if !snap.daemon_workspace.is_empty() {
        write_json_field(w, b",\"daemon_workspace\":", &snap.daemon_workspace)?;
    }
    write_json_field(
        w,
        b",\"show_history_subagents\":",
        &snap.show_history_subagents,
    )?;
    write_json_field(w, b",\"thresholds\":", &snap.thresholds)?;
    write_json_field(w, b",\"summary\":", &snap.summary)?;
    if snap.active_carbon_count != 0 {
        write_json_field(w, b",\"active_carbon_count\":", &snap.active_carbon_count)?;
    }
    if snap.carbon_concurrency_warning {
        w.write_all(b",\"carbon_concurrency_warning\":true")?;
    }
    if let Some(ref note) = snap.carbon_concurrency_note {
        write_json_field(w, b",\"carbon_concurrency_note\":", note)?;
    }
    w.write_all(b",\"sessions\":")?;
    write_raw_json_array(w, jsons)?;
    write_json_field(w, b",\"orphan_subagents\":", &snap.orphan_subagents)?;
    if let Some(ref s) = snap.settings {
        write_json_field(w, b",\"settings\":", s)?;
    }
    if let Some(ref u) = snap.ui_settings {
        write_json_field(w, b",\"ui_settings\":", u)?;
    }
    if let Some(ref p) = snap.settings_path {
        write_json_field(w, b",\"settings_path\":", p)?;
    }
    if let Some(ref e) = snap.settings_error {
        write_json_field(w, b",\"settings_error\":", e)?;
    }
    if let Some(ref g) = snap.pending_grant {
        write_json_field(w, b",\"pending_grant\":", g)?;
    }
    w.write_all(b"}")
}

/// Deterministic 16-hex content digest ignoring volatile clock fields (`generated_at`/`server_ms`),
/// computed in a single streaming pass with zero heap allocation and O(Δ) session splicing.
pub fn compute_snapshot_digest(snap: &OverviewSnapshot) -> String {
    let mut fnv = FnvWriter(0xcbf2_9ce4_8422_2325);
    if let Some(ref jsons) = snap.cached_session_jsons {
        if jsons.len() == snap.sessions.len() {
            let _ = write_json_field(&mut fnv, b"{\"lang\":", &snap.lang);
            let _ = write_json_field(&mut fnv, b",\"fx_rate\":", &snap.fx_rate);
            let _ = write_json_field(&mut fnv, b",\"currency_code\":", &snap.currency_code);
            let _ = write_json_field(&mut fnv, b",\"currency_symbol\":", &snap.currency_symbol);
            let _ = write_json_field(
                &mut fnv,
                b",\"currency_explicit\":",
                &snap.currency_explicit,
            );
            let _ = write_json_field(&mut fnv, b",\"daemon_workspace\":", &snap.daemon_workspace);
            let _ = write_json_field(
                &mut fnv,
                b",\"show_history_subagents\":",
                &snap.show_history_subagents,
            );
            let _ = write_json_field(&mut fnv, b",\"thresholds\":", &snap.thresholds);
            let _ = write_json_field(&mut fnv, b",\"summary\":", &snap.summary);
            let _ = fnv.write_all(b",\"sessions\":");
            let _ = write_raw_json_array(&mut fnv, jsons);
            let _ = write_json_field(&mut fnv, b",\"orphan_subagents\":", &snap.orphan_subagents);
            let _ = write_json_field(&mut fnv, b",\"settings\":", &snap.settings);
            let _ = write_json_field(&mut fnv, b",\"ui_settings\":", &snap.ui_settings);
            let _ = write_json_field(&mut fnv, b",\"settings_path\":", &snap.settings_path);
            let _ = write_json_field(&mut fnv, b",\"settings_error\":", &snap.settings_error);
            let _ = write_json_field(&mut fnv, b",\"pending_grant\":", &snap.pending_grant);
            let _ = fnv.write_all(b"}");
            return format!("{:016x}", fnv.0);
        }
    }

    #[derive(Serialize)]
    struct StableView<'a> {
        lang: &'a str,
        fx_rate: f64,
        currency_code: &'a str,
        currency_symbol: &'a str,
        currency_explicit: bool,
        daemon_workspace: &'a str,
        show_history_subagents: bool,
        thresholds: &'a SnapshotThresholds,
        summary: &'a SnapshotSummary,
        sessions: &'a [SessionTelemetry],
        orphan_subagents: &'a [SessionTelemetry],
        settings: &'a Option<PanelPrefs>,
        ui_settings: &'a Option<UiSettingsSnapshot>,
        settings_path: &'a Option<String>,
        settings_error: &'a Option<String>,
        pending_grant: &'a Option<RelayGrant>,
    }

    let stable = StableView {
        lang: &snap.lang,
        fx_rate: snap.fx_rate,
        currency_code: &snap.currency_code,
        currency_symbol: &snap.currency_symbol,
        currency_explicit: snap.currency_explicit,
        daemon_workspace: &snap.daemon_workspace,
        show_history_subagents: snap.show_history_subagents,
        thresholds: &snap.thresholds,
        summary: &snap.summary,
        sessions: &snap.sessions,
        orphan_subagents: &snap.orphan_subagents,
        settings: &snap.settings,
        ui_settings: &snap.ui_settings,
        settings_path: &snap.settings_path,
        settings_error: &snap.settings_error,
        pending_grant: &snap.pending_grant,
    };
    let _ = serde_json::to_writer(&mut fnv, &stable);
    format!("{:016x}", fnv.0)
}
