//! Session/turn telemetry engine facade, caching, fast session resolution, and public re-exports.

pub mod classify;
pub mod overview;
mod rollup;
pub mod session;
pub mod types;

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::engine::grants::workspaces_overlap;
use crate::engine::rates::RateTable;
use crate::engine::telemetry::classify::{compute_live_state, overlap_signature};
use crate::engine::telemetry::overview::IncrementalOverviewState;
use crate::engine::telemetry::types::{is_side_question_active, SIDE_QUESTION_RECENT_PROBE_SEC};
use crate::engine::tiers::is_gemini_4_carbon;
use crate::i18n::Lang;
use crate::ledger::index_db::DbVersionSig;
use crate::ledger::journal_tail::JournalTailCache;
use crate::ledger::sqlite_ro::{stat_db_stamp, FileStamp, LedgerReader};
use crate::ledger::{is_safe_id, LiveStepProbe, SummaryRecord, TurnSample};
use crate::settings::{
    default_data_root_for_plugin_data, default_plugin_data_dir, expand_tilde, SettingsWatcher,
    CONVERSATION_ID_ENV, DISABLE_DISK_CACHE_ENV, INDEX_CACHE_PATH_ENV, WORKSPACE_ENV,
};

pub use crate::engine::telemetry::classify::{
    classify_cold_cache_turns, classify_cold_cache_turns_detailed, compute_overlap_counts,
    is_partial_prefix_drop, normalized_model_family,
};
pub use crate::engine::telemetry::session::{
    build_session_telemetry, build_session_telemetry_with_overlap,
    build_session_telemetry_with_probe, format_turn_rows, format_turn_rows_with_overlap,
};
pub use crate::engine::telemetry::types::{
    bucket_live_elapsed_sec, compute_snapshot_digest, format_utc_iso, is_subagent_active,
    now_epoch_ms, now_epoch_sec, parse_iso_ts, ActiveModelWindow, ColdCacheBreakdown,
    ColdCacheKind, ColdTurnClassification, MidLoopBreakdown, MidLoopSubReason, OverviewSnapshot,
    SessionTelemetry, SessionTurnsPayload, SnapshotSummary, SnapshotThresholds, TurnViewRow,
    UiSettingsSnapshot,
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct MetricsCacheKey {
    db_stamp: Option<(u64, u64, DbVersionSig)>,
    transcript_stamp: Option<(u64, u64, i128, u64)>,
    summary: Option<SummaryRecord>,
    fx_micros: i64,
    settings_gen: u64,
    lang: Lang,
    currency_code: String,
    overlap_sig: u64,
}

fn resolve_disk_cache_path(
    data_root: &Path,
    plugin_data_dir: Option<&Path>,
    rates: &mut RateTable,
    explicit: Option<Option<PathBuf>>,
) -> Option<PathBuf> {
    if let Ok(dis) = env::var(DISABLE_DISK_CACHE_ENV) {
        if matches!(
            dis.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes"
        ) {
            return None;
        }
    }
    if let Some(ov) = explicit {
        return ov;
    }
    let cfg = rates.current_settings();
    if !cfg.context.enable_disk_cache {
        return None;
    }
    if let Ok(env_p) = env::var(INDEX_CACHE_PATH_ENV) {
        let trimmed = env_p.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(expand_tilde(trimmed)));
        }
    }
    if !cfg.context.disk_cache_path.is_empty() {
        return Some(PathBuf::from(&cfg.context.disk_cache_path));
    }
    let base = plugin_data_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| default_plugin_data_dir(data_root));
    Some(base.join("index_cache.sqlite"))
}

fn detect_initial_workspace() -> (Option<String>, bool) {
    if let Ok(ov) = env::var(WORKSPACE_ENV) {
        let trimmed = ov.trim();
        if !trimmed.is_empty() {
            return (Some(expand_tilde(trimmed)), true);
        }
    }
    let cwd = env::current_dir()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty());
    (cwd, false)
}

pub struct TelemetryEngine {
    pub ledger: LedgerReader,
    pub rates: RateTable,
    #[cfg(test)]
    pub(crate) overview_build_count: usize,
    preferred_workspace: Option<String>,
    workspace_explicit: bool,
    cached_eff_workspace: Option<(u64, Option<String>)>,
    metrics_cache: HashMap<String, (MetricsCacheKey, LiveStepProbe, SessionTelemetry)>,
    pub(crate) overview_state: Option<IncrementalOverviewState>,
}

impl TelemetryEngine {
    pub fn new(
        data_root: Option<PathBuf>,
        rates: Option<RateTable>,
        explicit_disk_cache: Option<Option<PathBuf>>,
    ) -> Self {
        Self::new_with_plugin_data(data_root, None, rates, explicit_disk_cache)
    }

    pub fn new_with_plugin_data(
        data_root: Option<PathBuf>,
        plugin_data_dir: Option<PathBuf>,
        rates: Option<RateTable>,
        explicit_disk_cache: Option<Option<PathBuf>>,
    ) -> Self {
        let root = data_root
            .unwrap_or_else(|| default_data_root_for_plugin_data(plugin_data_dir.as_deref()));
        let mut rate_table = rates.unwrap_or_else(|| {
            RateTable::new(
                SettingsWatcher::new_with_plugin_data(None, plugin_data_dir.clone()),
                None,
                None,
            )
        });
        let disk_path = resolve_disk_cache_path(
            &root,
            plugin_data_dir.as_deref(),
            &mut rate_table,
            explicit_disk_cache,
        );
        let ledger = LedgerReader::new(root, disk_path);
        let (preferred_workspace, workspace_explicit) = detect_initial_workspace();
        Self {
            ledger,
            rates: rate_table,
            #[cfg(test)]
            overview_build_count: 0,
            preferred_workspace,
            workspace_explicit,
            cached_eff_workspace: None,
            metrics_cache: HashMap::new(),
            overview_state: None,
        }
    }

    pub fn set_preferred_workspace(&mut self, workspace: Option<String>, explicit: bool) {
        self.preferred_workspace = workspace.filter(|s| !s.trim().is_empty());
        self.workspace_explicit = explicit;
        self.cached_eff_workspace = None;
    }

    pub(crate) fn preferred_workspace_config(&self) -> (Option<String>, bool) {
        (self.preferred_workspace.clone(), self.workspace_explicit)
    }

    pub(crate) fn effective_daemon_workspace_with_summaries(
        &mut self,
        summaries: &HashMap<String, SummaryRecord>,
        summaries_ver: u64,
    ) -> Option<String> {
        let cand = self.preferred_workspace.as_deref()?.trim();
        if cand.is_empty() {
            return None;
        }
        if self.workspace_explicit {
            return Some(cand.to_string());
        }
        if let Some((ver, ref cached)) = self.cached_eff_workspace {
            if ver == summaries_ver {
                return cached.clone();
            }
        }
        let matched = summaries.values().any(|s| {
            (!s.workspace.is_empty() || !s.workspaces.is_empty())
                && workspaces_overlap(&s.workspace, &s.workspaces, cand)
        });
        let res = matched.then(|| cand.to_string());
        self.cached_eff_workspace = Some((summaries_ver, res.clone()));
        res
    }

    pub fn effective_daemon_workspace(&mut self) -> Option<String> {
        let cand = self.preferred_workspace.as_deref()?.trim();
        if cand.is_empty() {
            return None;
        }
        if self.workspace_explicit {
            return Some(cand.to_string());
        }
        let summaries = self.ledger.read_summaries();
        let ver = self.ledger.summaries_version();
        self.effective_daemon_workspace_with_summaries(&summaries, ver)
    }

    /// Variant for callers that have just called `ledger.poll_dir()` — avoids a redundant poll
    /// (which on macOS would prematurely attach deferred per-file watches during cold boot).
    pub(crate) fn effective_daemon_workspace_polled(&mut self) -> Option<String> {
        let cand = self.preferred_workspace.as_deref()?.trim();
        if cand.is_empty() {
            return None;
        }
        if self.workspace_explicit {
            return Some(cand.to_string());
        }
        let summaries = self
            .ledger
            .try_read_summaries_polled()
            .unwrap_or_else(|_| self.ledger.cached_summaries());
        let ver = self.ledger.summaries_version();
        self.effective_daemon_workspace_with_summaries(&summaries, ver)
    }

    pub fn close(&mut self) {
        self.overview_state = None;
        self.ledger.close();
    }

    fn transcript_types_if_needed(
        &mut self,
        cid: &str,
        turns: &[TurnSample],
    ) -> Option<HashMap<i64, String>> {
        let needs_scan = turns.iter().enumerate().any(|(i, t)| {
            let prev = (i > 0).then(|| &turns[i - 1]);
            (t.is_cold_cache() || is_partial_prefix_drop(prev, t)) && t.after_turn_start.is_none()
        });
        if needs_scan {
            let root = self.ledger.data_root.clone();
            Some(self.ledger.journal_cache.get_step_types(&root, cid))
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_metrics_cached(
        &mut self,
        cid: &str,
        summary: Option<&SummaryRecord>,
        turns: &[TurnSample],
        stamp: Option<&FileStamp>,
        fx_rate: f64,
        ref_now: f64,
        overlap_counts_by_turn: Option<&[usize]>,
        live_probe: Option<&LiveStepProbe>,
    ) -> SessionTelemetry {
        let cfg = self.rates.current_settings();
        let lang = self.rates.get_lang();
        let (currency_code, _) = self.rates.get_currency();
        let overlap_sig = overlap_counts_by_turn.map_or(0, overlap_signature);
        let transcript_stamp = if turns.iter().any(|t| t.after_turn_start.is_none()) {
            JournalTailCache::stat_transcript_stamp(&self.ledger.data_root, cid)
        } else {
            None
        };
        let cache_key = MetricsCacheKey {
            db_stamp: stamp.map(|s| (s.dev, s.ino, s.sig.clone())),
            transcript_stamp,
            summary: summary.cloned(),
            fx_micros: (fx_rate * 1_000_000.0).round() as i64,
            settings_gen: cfg.generation,
            lang,
            currency_code,
            overlap_sig,
        };
        let owned_probe = live_probe.cloned().unwrap_or_default();
        if let Some((prev_key, prev_probe, prev_tel)) = self.metrics_cache.get(cid) {
            if *prev_key == cache_key && *prev_probe == owned_probe {
                let mut out = prev_tel.clone();
                let eff_mtime = stamp.map_or(out.last_active_ts, |s| s.eff_mtime);
                let latest_turn_step_idx = turns.iter().map(|t| t.step_idx).max().unwrap_or(-1);
                if out.is_subagent {
                    let is_act = if out.is_side_question {
                        is_side_question_active(
                            out.killed,
                            eff_mtime,
                            ref_now,
                            Some(prev_probe),
                            latest_turn_step_idx,
                        )
                    } else {
                        is_subagent_active(
                            summary,
                            out.last_active_ts,
                            ref_now,
                            cfg.context.subagent_silent_timeout_sec,
                        )
                    };
                    out.is_active = is_act;
                    out.run_state = if out.killed {
                        "killed"
                    } else if out.is_running {
                        "running"
                    } else if is_act {
                        "active"
                    } else {
                        "idle"
                    }
                    .to_string();
                }
                let eff_probe = if out.is_side_question && !out.is_active {
                    None
                } else {
                    Some(prev_probe)
                };
                let (ls, lp, le, lerr) = compute_live_state(
                    eff_probe,
                    out.is_active,
                    summary.is_some(),
                    out.killed,
                    out.cross_model_compact,
                    ref_now,
                );
                out.live_status = ls;
                out.live_phase = lp;
                out.live_elapsed_sec = le;
                out.live_error = lerr;
                return out;
            }
        }

        let t_types = self.transcript_types_if_needed(cid, turns);
        let eff_mtime = stamp.map_or(0.0, |s| s.eff_mtime);
        let tel = build_session_telemetry_with_probe(
            cid,
            summary,
            turns,
            eff_mtime,
            fx_rate,
            &mut self.rates,
            ref_now,
            t_types.as_ref(),
            overlap_counts_by_turn,
            live_probe,
        );
        self.metrics_cache
            .insert(cid.to_string(), (cache_key, owned_probe, tel.clone()));
        tel
    }

    pub(crate) fn make_model_window(
        cid: &str,
        turns: &[TurnSample],
        summary: Option<&SummaryRecord>,
        eff_mtime: f64,
        is_active: bool,
    ) -> Option<ActiveModelWindow> {
        let latest = turns.last()?;
        let model_key = normalized_model_family(&latest.model, &latest.model_display);
        let min_ts = turns
            .iter()
            .map(|t| t.timestamp)
            .filter(|&ts| ts > 0.0)
            .fold(f64::INFINITY, f64::min);
        let min_ts = if min_ts.is_finite() {
            min_ts
        } else {
            eff_mtime
        };
        let summary_mod = summary.map_or(0.0, SummaryRecord::last_modified_ts);
        let max_ts = latest.ended_ts().max(eff_mtime).max(summary_mod);
        Some(ActiveModelWindow {
            cid: cid.to_string(),
            model_key,
            min_ts,
            max_ts,
            is_active,
            is_carbon: is_gemini_4_carbon(&latest.model, &latest.model_display),
        })
    }

    pub fn try_get_turn_and_checkpoint_counts(
        &mut self,
        cid: &str,
    ) -> rusqlite::Result<(usize, usize)> {
        if cid.is_empty() || !is_safe_id(cid) {
            return Ok((0, 0));
        }
        let (turns, _) = self.ledger.try_read_turns_and_probe(cid, None)?;
        Ok((
            turns.len(),
            turns.iter().filter(|t| t.is_checkpoint).count(),
        ))
    }

    pub fn get_turn_and_checkpoint_counts(&mut self, cid: &str) -> (usize, usize) {
        if cid.is_empty() || !is_safe_id(cid) {
            return (0, 0);
        }
        let turns = self.ledger.read_turns(cid, None);
        (
            turns.len(),
            turns.iter().filter(|t| t.is_checkpoint).count(),
        )
    }

    fn count_running_subagents_impl(
        &mut self,
        parent_cid: &str,
        now_override: Option<f64>,
        fallible: bool,
    ) -> rusqlite::Result<usize> {
        if parent_cid.is_empty() || !is_safe_id(parent_cid) {
            return Ok(0);
        }
        let ref_now = now_override.unwrap_or_else(now_epoch_sec);
        let silent_sec = self
            .rates
            .current_settings()
            .context
            .subagent_silent_timeout_sec;
        let summaries = if fallible {
            self.ledger.try_read_summaries()?
        } else {
            self.ledger.read_summaries()
        };
        let candidates: Vec<(String, SummaryRecord)> = summaries
            .iter()
            .filter(|(_, s)| s.parent_conversation_id == parent_cid && s.is_subagent())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();

        let mut count = 0usize;
        for (cid, s) in candidates {
            let Some(stamp) = stat_db_stamp(&self.ledger.db_path(&cid)) else {
                continue;
            };
            if s.is_side_question {
                if !s.killed
                    && (ref_now - stamp.eff_mtime).max(0.0) <= SIDE_QUESTION_RECENT_PROBE_SEC
                {
                    let (turns, probe) = if fallible {
                        self.ledger.try_read_turns_and_probe(&cid, Some(&stamp))?
                    } else {
                        self.ledger.read_turns_and_probe(&cid, Some(&stamp))
                    };
                    let latest_step = turns.iter().map(|t| t.step_idx).max().unwrap_or(-1);
                    if is_side_question_active(
                        s.killed,
                        stamp.eff_mtime,
                        ref_now,
                        Some(&probe),
                        latest_step,
                    ) {
                        count += 1;
                    }
                }
                continue;
            }
            let eff_ts = s.last_modified_ts().max(stamp.eff_mtime);
            if is_subagent_active(Some(&s), eff_ts, ref_now, silent_sec) {
                count += 1;
            }
        }
        Ok(count)
    }

    pub fn try_get_running_subagent_count(
        &mut self,
        parent_cid: &str,
        now_override: Option<f64>,
    ) -> rusqlite::Result<usize> {
        self.count_running_subagents_impl(parent_cid, now_override, true)
    }

    pub fn get_running_subagent_count(
        &mut self,
        parent_cid: &str,
        now_override: Option<f64>,
    ) -> usize {
        self.count_running_subagents_impl(parent_cid, now_override, false)
            .unwrap_or(0)
    }

    pub fn ambiguous_running_mains_in_scope(&mut self, now_override: Option<f64>) -> Vec<String> {
        let ref_now = now_override.unwrap_or_else(now_epoch_sec);
        let eff_ws = self.effective_daemon_workspace();
        let summaries = self.ledger.read_summaries();
        let (file_mtimes, _) = self.ledger.scan_dir();
        let mut ids: Vec<(f64, String)> = Vec::new();
        for (cid, s) in summaries.iter() {
            if s.is_subagent() || s.killed || s.status != "CASCADE_RUN_STATUS_RUNNING" {
                continue;
            }
            let Some(&mtime) = file_mtimes.get(cid) else {
                continue;
            };
            let ts = s.last_modified_ts().max(mtime);
            if ref_now > 0.0 && ts > 0.0 && (ref_now - ts) > 120.0 {
                continue;
            }
            if let Some(ref ws) = eff_ws {
                if (!s.workspace.is_empty() || !s.workspaces.is_empty())
                    && !workspaces_overlap(&s.workspace, &s.workspaces, ws)
                {
                    continue;
                }
            }
            ids.push((ts, cid.clone()));
        }
        ids.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(&b.1))
        });
        ids.into_iter().map(|(_, c)| c).collect()
    }

    pub fn resolve_session_fast(
        &mut self,
        cid: &str,
        now_override: Option<f64>,
    ) -> Option<SessionTelemetry> {
        let ref_now = now_override.unwrap_or_else(now_epoch_sec);
        let (fx_rate, _) = self.rates.get_fx_rate();
        let eff_ws = self.effective_daemon_workspace();
        let summaries = self.ledger.read_summaries();
        let target = cid.trim();

        let mut resolved_cid = String::new();
        let mut prefetched: Option<FileStamp> = None;

        if !target.is_empty() {
            if is_safe_id(target) {
                if let Some(st) = stat_db_stamp(&self.ledger.db_path(target)) {
                    resolved_cid = target.to_string();
                    prefetched = Some(st);
                }
            }
            if resolved_cid.is_empty() {
                let mut matches: Vec<(bool, f64, String, FileStamp)> = Vec::new();
                for (scid, srec) in summaries.iter() {
                    if is_safe_id(scid) && scid.starts_with(target) {
                        if let Some(st) = stat_db_stamp(&self.ledger.db_path(scid)) {
                            let is_act = !srec.killed
                                && (srec.status == "CASCADE_RUN_STATUS_RUNNING"
                                    || srec.not_fully_idle);
                            let ts = srec.last_modified_ts().max(st.eff_mtime);
                            matches.push((is_act, ts, scid.clone(), st));
                        }
                    }
                }
                if !matches.is_empty() {
                    matches.sort_by(|a, b| {
                        b.0.cmp(&a.0)
                            .then_with(|| {
                                b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .then_with(|| a.2.cmp(&b.2))
                    });
                    let (_, _, best_cid, best_st) = matches.remove(0);
                    resolved_cid = best_cid;
                    prefetched = Some(best_st);
                }
            }
            if resolved_cid.is_empty() {
                if let Ok(entries) = fs::read_dir(&self.ledger.conv_dir) {
                    for entry in entries.flatten() {
                        let fname = entry.file_name();
                        let Some(name) = fname.to_str() else { continue };
                        if let Some(cand) = name.strip_suffix(".db") {
                            if is_safe_id(cand) && cand.starts_with(target) {
                                if let Some(st) = stat_db_stamp(&entry.path()) {
                                    resolved_cid = cand.to_string();
                                    prefetched = Some(st);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        } else {
            if let Ok(env_cid) = env::var(CONVERSATION_ID_ENV) {
                let trimmed = env_cid.trim();
                if is_safe_id(trimmed) {
                    if let Some(st) = stat_db_stamp(&self.ledger.db_path(trimmed)) {
                        resolved_cid = trimmed.to_string();
                        prefetched = Some(st);
                    }
                }
            }
            if resolved_cid.is_empty() {
                let (file_mtimes, file_stamps) = self.ledger.scan_dir();
                let (mut ws_active, mut ws_mains, mut any_active, mut any_mains) =
                    (Vec::new(), Vec::new(), Vec::new(), Vec::new());

                for (scid, mtime) in &file_mtimes {
                    let s = summaries.get(scid);
                    if s.is_some_and(|r| r.is_side_question) {
                        continue;
                    }
                    let is_sub = s.is_some_and(SummaryRecord::is_subagent);
                    let strictly_running =
                        s.is_some_and(|r| !r.killed && r.status == "CASCADE_RUN_STATUS_RUNNING");
                    if is_sub && !strictly_running {
                        continue;
                    }
                    let ts = s.map_or(0.0, SummaryRecord::last_modified_ts).max(*mtime);
                    let is_act = if is_sub {
                        strictly_running
                    } else {
                        s.is_some_and(|r| {
                            !r.killed
                                && (r.status == "CASCADE_RUN_STATUS_RUNNING" || r.not_fully_idle)
                        })
                    };
                    let in_ws = match (&eff_ws, s) {
                        (Some(ws), Some(r))
                            if !r.workspace.is_empty() || !r.workspaces.is_empty() =>
                        {
                            workspaces_overlap(&r.workspace, &r.workspaces, ws)
                        }
                        _ => false,
                    };
                    let item = (strictly_running, *mtime, ts, scid.clone());
                    if is_act {
                        if in_ws {
                            ws_active.push(item.clone());
                        }
                        any_active.push(item.clone());
                    }
                    if !is_sub {
                        if in_ws {
                            ws_mains.push(item.clone());
                        }
                        any_mains.push(item);
                    }
                }

                let pool = if !ws_active.is_empty() {
                    &mut ws_active
                } else if !ws_mains.is_empty() {
                    &mut ws_mains
                } else if !any_active.is_empty() {
                    &mut any_active
                } else {
                    &mut any_mains
                };

                if !pool.is_empty() {
                    pool.sort_by(|a, b| {
                        b.0.cmp(&a.0)
                            .then_with(|| {
                                b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .then_with(|| {
                                b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .then_with(|| b.3.cmp(&a.3))
                    });
                    for (_, _, _, cand_cid) in pool.iter() {
                        let cand_st = file_stamps.get(cand_cid).cloned();
                        if !summaries.contains_key(cand_cid) {
                            let (_, probe) =
                                self.ledger.read_turns_and_probe(cand_cid, cand_st.as_ref());
                            if probe.is_side_question {
                                continue;
                            }
                        }
                        resolved_cid = cand_cid.clone();
                        prefetched = cand_st;
                        break;
                    }
                }
            }
        }

        if resolved_cid.is_empty() {
            return None;
        }
        let (turns, probe) = self
            .ledger
            .read_turns_and_probe(&resolved_cid, prefetched.as_ref());
        let summary = summaries.get(&resolved_cid);
        let mut tel = self.build_metrics_cached(
            &resolved_cid,
            summary,
            &turns,
            prefetched.as_ref(),
            fx_rate,
            ref_now,
            None,
            Some(&probe),
        );
        if !tel.is_subagent {
            let run_subs = self.get_running_subagent_count(&resolved_cid, Some(ref_now));
            tel.running_subagent_count = run_subs;
            tel.is_active = tel.is_active || run_subs > 0;
            if tel.is_active && tel.live_status == "ready" {
                tel.live_status = "running".to_string();
            }
        }
        Some(tel)
    }

    pub fn get_session_turns(&mut self, cid: &str, limit: usize) -> SessionTurnsPayload {
        let lang = self.rates.get_lang();
        let zh = lang.is_zh();
        let trimmed = cid.trim();
        let resolved = if trimmed.is_empty() {
            match self.resolve_session_fast("", None) {
                Some(s) => s.id,
                None => {
                    return SessionTurnsPayload {
                        mode: "turns".into(),
                        error: Some(
                            if zh {
                                "未找到目标会话"
                            } else {
                                "Target session not found"
                            }
                            .into(),
                        ),
                        conversation_id: String::new(),
                        session: None,
                        total_turns: 0,
                        cold_cache_breakdown: None,
                        mid_loop_breakdown: None,
                        turns: Vec::new(),
                    };
                }
            }
        } else {
            trimmed.to_string()
        };

        if !is_safe_id(&resolved) {
            return SessionTurnsPayload {
                mode: "turns".into(),
                error: Some(
                    if zh {
                        "无效的会话 ID"
                    } else {
                        "Invalid conversation ID"
                    }
                    .into(),
                ),
                conversation_id: resolved,
                session: None,
                total_turns: 0,
                cold_cache_breakdown: None,
                mid_loop_breakdown: None,
                turns: Vec::new(),
            };
        }

        let limit = limit.clamp(1, 200);
        let ref_now = now_epoch_sec();
        let cfg = self.rates.current_settings();
        let (fx_rate, _) = self.rates.get_fx_rate();
        let summaries = self.ledger.read_summaries();
        let (file_mtimes, file_stamps) = self.ledger.scan_dir();
        let stamp = stat_db_stamp(&self.ledger.db_path(&resolved));
        let (turns, probe) = self.ledger.read_turns_and_probe(&resolved, stamp.as_ref());
        let mut model_windows: Vec<ActiveModelWindow> = Vec::new();
        for (cid, s) in summaries.iter() {
            let Some(&mtime) = file_mtimes.get(cid) else {
                continue;
            };
            let is_act = if s.is_side_question {
                if !s.killed && (ref_now - mtime).max(0.0) <= SIDE_QUESTION_RECENT_PROBE_SEC {
                    let (ct, p) = self.ledger.read_turns_and_probe(cid, file_stamps.get(cid));
                    let latest_step = ct.iter().map(|t| t.step_idx).max().unwrap_or(-1);
                    is_side_question_active(s.killed, mtime, ref_now, Some(&p), latest_step)
                } else {
                    false
                }
            } else if s.is_subagent() {
                let eff_ts = s.last_modified_ts().max(mtime);
                is_subagent_active(
                    Some(s),
                    eff_ts,
                    ref_now,
                    cfg.context.subagent_silent_timeout_sec,
                )
            } else {
                !s.killed && (s.status == "CASCADE_RUN_STATUS_RUNNING" || s.not_fully_idle)
            };
            if is_act || cid == &resolved {
                let st = file_stamps.get(cid);
                let c_turns = if cid == &resolved {
                    turns.clone()
                } else {
                    self.ledger.read_turns(cid, st)
                };
                if let Some(w) = Self::make_model_window(
                    cid,
                    &c_turns,
                    Some(s),
                    st.map_or(mtime, |x| x.eff_mtime),
                    is_act,
                ) {
                    model_windows.push(w);
                }
            }
        }
        let overlaps = compute_overlap_counts(&resolved, &turns, &model_windows);
        let t_types = self.transcript_types_if_needed(&resolved, &turns);
        let session = self.build_metrics_cached(
            &resolved,
            summaries.get(&resolved),
            &turns,
            stamp.as_ref(),
            fx_rate,
            ref_now,
            Some(&overlaps),
            Some(&probe),
        );
        let rows = format_turn_rows_with_overlap(
            &turns,
            limit,
            fx_rate,
            &mut self.rates,
            t_types.as_ref(),
            Some(&overlaps),
        );
        let cb = session.cold_cache_breakdown.clone();
        let mb = session.mid_loop_breakdown.clone();
        SessionTurnsPayload {
            mode: "turns".into(),
            error: None,
            conversation_id: resolved,
            session: Some(session),
            total_turns: turns.len(),
            cold_cache_breakdown: Some(cb),
            mid_loop_breakdown: Some(mb),
            turns: rows,
        }
    }
}
