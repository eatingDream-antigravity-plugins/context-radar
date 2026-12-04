//! O(Δ) incremental overview builder with parallel cold-scan prefetch and exact full-build parity.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use crate::engine::telemetry::classify::{compute_overlap_counts_indexed, overlap_signature};
use crate::engine::telemetry::rollup::{
    per_cid_refresh_deadline, recompute_parent_rollup, recompute_summary_aggregates,
    sort_sessions_by_priority,
};
use crate::engine::telemetry::types::{
    compute_snapshot_digest, format_utc_iso, is_side_question_active, is_subagent_active,
    now_epoch_sec, round_dp, subagent_idle_at, ActiveModelWindow, OverviewSnapshot,
    SessionTelemetry, SnapshotSummary, SnapshotThresholds, SIDE_QUESTION_RECENT_PROBE_SEC,
};
use crate::engine::telemetry::TelemetryEngine;
use crate::i18n::Lang;
use crate::ledger::dir_scan::DirPollDelta;
use crate::ledger::journal_tail::JournalTailCache;
use crate::ledger::{LiveStepProbe, SummaryRecord, TurnSample};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OverviewCacheKey {
    limit: usize,
    show_history: bool,
    include_archived: bool,
    ws_filter: String,
    lang: Lang,
    fx_micros: i64,
    fx_source: String,
    currency_code: String,
    currency_explicit: bool,
    settings_gen: u64,
    daemon_workspace: String,
    summaries_ver: u64,
}

type TranscriptStamp = Option<(u64, u64, i128, u64)>;

fn collect_turn_models(turns: &[TurnSample]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in turns {
        let m =
            crate::engine::telemetry::classify::normalized_model_family(&t.model, &t.model_display);
        if !m.is_empty() && !out.iter().any(|existing| existing == &m) {
            out.push(m);
        }
    }
    out
}

pub(crate) struct IncrementalOverviewState {
    key: OverviewCacheKey,
    selected_set: HashSet<String>,
    selected_main_mtimes: HashMap<String, f64>,
    max_unselected_main_mtime: f64,
    max_unselected_arch_mtime: f64,
    running_ids: HashSet<String>,
    model_windows: HashMap<String, ActiveModelWindow>,
    turn_models: HashMap<String, Vec<String>>,
    turns_cache: HashMap<String, (Arc<Vec<TurnSample>>, LiveStepProbe)>,
    overlap_sigs: HashMap<String, u64>,
    legacy_transcript_stamps: Vec<(String, TranscriptStamp)>,
    cid_refresh_at: HashMap<String, f64>,
    global_refresh_at: f64,
    session_json_by_cid: HashMap<String, Arc<str>>,
    snap: OverviewSnapshot,
}

impl TelemetryEngine {
    pub fn build_overview_snapshot(
        &mut self,
        limit: usize,
        show_history: bool,
        include_archived: bool,
        workspace_filter: &str,
        now_override: Option<f64>,
    ) -> OverviewSnapshot {
        let dir_delta = self.ledger.poll_dir();
        self.build_overview_snapshot_polled(
            limit,
            show_history,
            include_archived,
            workspace_filter,
            now_override,
            &dir_delta,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_overview_snapshot_polled(
        &mut self,
        limit: usize,
        show_history: bool,
        include_archived: bool,
        workspace_filter: &str,
        now_override: Option<f64>,
        dir_delta: &DirPollDelta,
        compute_digest: bool,
    ) -> OverviewSnapshot {
        #[cfg(test)]
        {
            self.overview_build_count += 1;
        }
        let t0 = Instant::now();
        let limit = limit.clamp(1, 60);
        let ref_now = now_override.unwrap_or_else(now_epoch_sec);
        let ws_filter = workspace_filter.trim().to_ascii_lowercase();
        let cfg = self.rates.current_settings();
        let lang = self.rates.get_lang();
        let (fx_rate, fx_source) = self.rates.get_fx_rate();
        let (currency_code, currency_sym) = self.rates.get_currency();
        let currency_explicit = self.rates.is_currency_explicit();
        let summaries = match self.ledger.try_read_summaries_polled() {
            Ok(s) => s,
            Err(_) => self.ledger.read_summaries(),
        };
        let summaries_ver = self.ledger.summaries_version();
        let daemon_workspace = self
            .effective_daemon_workspace_with_summaries(&summaries, summaries_ver)
            .unwrap_or_default();

        let key = OverviewCacheKey {
            limit,
            show_history,
            include_archived,
            ws_filter: ws_filter.clone(),
            lang,
            fx_micros: (fx_rate * 1_000_000.0).round() as i64,
            fx_source: fx_source.clone(),
            currency_code: currency_code.clone(),
            currency_explicit,
            settings_gen: cfg.generation,
            daemon_workspace: daemon_workspace.clone(),
            summaries_ver,
        };

        // Fast O(Δ) incremental path when only a few known sessions mutated on disk.
        if let Some(snap) = self.try_incremental_overview_patch(
            &key,
            &summaries,
            dir_delta,
            ref_now,
            fx_rate,
            cfg.context.subagent_silent_timeout_sec,
            t0,
            compute_digest,
        ) {
            return snap;
        }

        // Full rebuild path (cold start, query change, directory structural change, or new top-N entry).
        let file_mtimes = self.ledger.cached_dir_mtimes().clone();
        let file_stamps = self.ledger.cached_dir_stamps().clone();
        let mut refresh_at = f64::INFINITY;

        let mut total_main_count = 0usize;
        let mut total_subagent_count = 0usize;
        let mut total_archived_count = 0usize;
        for cid in file_mtimes.keys() {
            let s = summaries.get(cid);
            if !ws_filter.is_empty() && !s.is_some_and(|r| r.matches_workspace_filter(&ws_filter)) {
                continue;
            }
            if s.is_some_and(SummaryRecord::is_subagent) {
                total_subagent_count += 1;
            } else if s.is_some_and(|r| r.archived) {
                total_archived_count += 1;
            } else {
                total_main_count += 1;
            }
        }

        let mut running_ids: HashSet<String> = HashSet::new();
        for (cid, s) in summaries.iter() {
            let Some(&mtime) = file_mtimes.get(cid) else {
                continue;
            };
            if s.is_side_question {
                if !s.killed && (ref_now - mtime).max(0.0) <= SIDE_QUESTION_RECENT_PROBE_SEC {
                    let stamp = file_stamps.get(cid);
                    match self.ledger.try_read_turns_and_probe(cid, stamp) {
                        Ok((turns, probe)) => {
                            let latest_step = turns.iter().map(|t| t.step_idx).max().unwrap_or(-1);
                            if is_side_question_active(
                                s.killed,
                                mtime,
                                ref_now,
                                Some(&probe),
                                latest_step,
                            ) {
                                running_ids.insert(cid.clone());
                                refresh_at = refresh_at.min(mtime + SIDE_QUESTION_RECENT_PROBE_SEC);
                            }
                        }
                        Err(_) => {
                            refresh_at = ref_now;
                        }
                    }
                }
            } else if s.is_subagent() {
                let eff_ts = s.last_modified_ts().max(mtime);
                if is_subagent_active(
                    Some(s),
                    eff_ts,
                    ref_now,
                    cfg.context.subagent_silent_timeout_sec,
                ) {
                    running_ids.insert(cid.clone());
                    if let Some(deadline) =
                        subagent_idle_at(s, eff_ts, cfg.context.subagent_silent_timeout_sec)
                    {
                        refresh_at = refresh_at.min(deadline);
                    }
                }
            } else if !s.killed && (s.status == "CASCADE_RUN_STATUS_RUNNING" || s.not_fully_idle) {
                running_ids.insert(cid.clone());
            }
        }

        let mut priority_ids: HashSet<String> = running_ids.clone();
        for cid in &running_ids {
            if let Some(s) = summaries.get(cid) {
                if !s.parent_conversation_id.is_empty()
                    && file_mtimes.contains_key(&s.parent_conversation_id)
                {
                    priority_ids.insert(s.parent_conversation_id.clone());
                }
            }
        }

        let mut sorted_cids: Vec<String> = file_mtimes.keys().cloned().collect();
        sorted_cids.sort_by(|a, b| {
            let ma = file_mtimes.get(a).copied().unwrap_or(0.0);
            let mb = file_mtimes.get(b).copied().unwrap_or(0.0);
            mb.partial_cmp(&ma)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.cmp(b))
        });

        let mut candidate_order: Vec<String> = Vec::with_capacity(sorted_cids.len());
        let mut prio_sorted: Vec<String> = priority_ids.iter().cloned().collect();
        prio_sorted.sort();
        candidate_order.extend(prio_sorted);
        for c in sorted_cids {
            if !priority_ids.contains(&c) {
                candidate_order.push(c);
            }
        }

        let mut selected_mains: Vec<String> = Vec::new();
        let mut selected_unarchived_mains = 0usize;
        let mut selected_archived_mains = 0usize;
        let mut selected_subs: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        for cid in candidate_order {
            if seen.contains(&cid) {
                continue;
            }
            let s = summaries.get(&cid);
            if !ws_filter.is_empty() && !s.is_some_and(|r| r.matches_workspace_filter(&ws_filter)) {
                continue;
            }
            if s.is_some_and(SummaryRecord::is_subagent) {
                if !show_history && !running_ids.contains(&cid) {
                    continue;
                }
                if selected_subs.len() < limit * 3 || running_ids.contains(&cid) {
                    selected_subs.push(cid.clone());
                    seen.insert(cid);
                }
            } else {
                let is_arch = s.is_some_and(|r| r.archived);
                if is_arch && !include_archived && !running_ids.contains(&cid) {
                    continue;
                }
                if is_arch {
                    if selected_archived_mains < limit || priority_ids.contains(&cid) {
                        selected_mains.push(cid.clone());
                        selected_archived_mains += 1;
                        seen.insert(cid);
                    }
                } else if selected_unarchived_mains < limit || priority_ids.contains(&cid) {
                    selected_mains.push(cid.clone());
                    selected_unarchived_mains += 1;
                    seen.insert(cid);
                }
            }
            let mains_done = if include_archived {
                selected_unarchived_mains >= limit && selected_archived_mains >= limit
            } else {
                selected_unarchived_mains >= limit
            };
            if mains_done && selected_subs.len() >= limit * 3 {
                break;
            }
        }

        for cid in selected_subs.clone() {
            if let Some(s) = summaries.get(&cid) {
                let pid = &s.parent_conversation_id;
                if !pid.is_empty() && file_mtimes.contains_key(pid) && !seen.contains(pid) {
                    let parent_arch = summaries.get(pid).is_some_and(|p| p.archived);
                    if parent_arch && !include_archived && !running_ids.contains(&cid) {
                        continue;
                    }
                    selected_mains.push(pid.clone());
                    seen.insert(pid.clone());
                }
            }
        }

        // Parallel cold-scan prefetch across uncached DBs (no-op on warm/incremental polls).
        let mut prefetch_list: Vec<String> = selected_mains
            .iter()
            .chain(selected_subs.iter())
            .cloned()
            .collect();
        for cid in &running_ids {
            if !seen.contains(cid) {
                prefetch_list.push(cid.clone());
            }
        }
        self.ledger.prefetch_cold_cids(&prefetch_list, &file_stamps);

        let mut turns_by_cid: HashMap<String, (Arc<Vec<TurnSample>>, LiveStepProbe)> =
            HashMap::with_capacity(prefetch_list.len());
        let mut model_windows: HashMap<String, ActiveModelWindow> =
            HashMap::with_capacity(prefetch_list.len());
        for cid in selected_mains.iter().chain(selected_subs.iter()) {
            let stamp = file_stamps.get(cid);
            let Ok((turns, probe)) = self.ledger.try_read_turns_and_probe(cid, stamp) else {
                refresh_at = ref_now;
                continue;
            };
            if turns.is_empty()
                && !running_ids.contains(cid)
                && probe.live_phase.is_empty()
                && probe.live_error.is_empty()
            {
                continue;
            }
            if let Some(w) = Self::make_model_window(
                cid,
                &turns,
                summaries.get(cid),
                stamp.map_or(0.0, |s| s.eff_mtime),
                running_ids.contains(cid),
            ) {
                model_windows.insert(cid.clone(), w);
            }
            turns_by_cid.insert(cid.clone(), (turns, probe));
        }
        for cid in &running_ids {
            if turns_by_cid.contains_key(cid) {
                continue;
            }
            let stamp = file_stamps.get(cid);
            let Ok((turns, _)) = self.ledger.try_read_turns_and_probe(cid, stamp) else {
                refresh_at = ref_now;
                continue;
            };
            if let Some(w) = Self::make_model_window(
                cid,
                &turns,
                summaries.get(cid),
                stamp.map_or(0.0, |s| s.eff_mtime),
                true,
            ) {
                model_windows.insert(cid.clone(), w);
            }
        }

        let mut windows_by_model: HashMap<&str, Vec<&ActiveModelWindow>> = HashMap::new();
        for w in model_windows.values() {
            windows_by_model
                .entry(w.model_key.as_str())
                .or_default()
                .push(w);
        }
        let active_carbon_count = model_windows
            .values()
            .filter(|w| w.is_active && w.is_carbon)
            .count();

        let global_refresh_at = refresh_at;
        let mut cid_refresh_at: HashMap<String, f64> = HashMap::with_capacity(turns_by_cid.len());
        let mut overlap_sigs: HashMap<String, u64> = HashMap::with_capacity(turns_by_cid.len());
        let mut metrics_by_id: HashMap<String, SessionTelemetry> =
            HashMap::with_capacity(turns_by_cid.len());

        for cid in selected_mains.iter().chain(selected_subs.iter()) {
            let Some((turns, probe)) = turns_by_cid.get(cid) else {
                continue;
            };
            let stamp = file_stamps.get(cid);
            let summary = summaries.get(cid);
            let overlaps = compute_overlap_counts_indexed(cid, turns, &windows_by_model);
            overlap_sigs.insert(cid.clone(), overlap_signature(&overlaps));
            let tel = self.build_metrics_cached(
                cid,
                summary,
                turns,
                stamp,
                fx_rate,
                ref_now,
                Some(&overlaps),
                Some(probe),
            );
            let dl = per_cid_refresh_deadline(
                &tel,
                probe,
                summary,
                cfg.context.subagent_silent_timeout_sec,
            );
            cid_refresh_at.insert(cid.clone(), dl);
            refresh_at = refresh_at.min(dl);
            metrics_by_id.insert(cid.clone(), tel);
        }

        let mut children_map: HashMap<String, Vec<SessionTelemetry>> = HashMap::new();
        let mut orphans: Vec<SessionTelemetry> = Vec::new();
        let mut discovered_subs: Vec<String> = Vec::new();
        for cid in &selected_mains {
            if metrics_by_id.get(cid).is_some_and(|m| m.is_subagent) {
                discovered_subs.push(cid.clone());
                if !summaries.get(cid).is_some_and(SummaryRecord::is_subagent) {
                    total_subagent_count += 1;
                    total_main_count = total_main_count.saturating_sub(1);
                }
            }
        }
        for cid in selected_mains.iter().chain(selected_subs.iter()) {
            if !metrics_by_id.contains_key(cid) {
                let s = summaries.get(cid);
                if s.is_some_and(SummaryRecord::is_subagent) {
                    total_subagent_count = total_subagent_count.saturating_sub(1);
                } else if s.is_some_and(|r| r.archived) {
                    total_archived_count = total_archived_count.saturating_sub(1);
                } else {
                    total_main_count = total_main_count.saturating_sub(1);
                }
            }
        }
        for cid in selected_subs.iter().chain(discovered_subs.iter()) {
            let Some(m) = metrics_by_id.get(cid).cloned() else {
                continue;
            };
            if !show_history && !m.is_active {
                continue;
            }
            let attach_parent = !m.parent_id.is_empty()
                && metrics_by_id
                    .get(&m.parent_id)
                    .is_some_and(|p| !p.is_subagent);
            if attach_parent {
                children_map.entry(m.parent_id.clone()).or_default().push(m);
            } else if m.is_active || show_history {
                orphans.push(m);
            }
        }

        let mut sessions: Vec<SessionTelemetry> = Vec::with_capacity(selected_mains.len());
        for cid in &selected_mains {
            let Some(mut m) = metrics_by_id.get(cid).cloned() else {
                continue;
            };
            if m.is_subagent {
                continue;
            }
            let mut subs = children_map.remove(cid).unwrap_or_default();
            subs.sort_by(|a, b| {
                b.is_active
                    .cmp(&a.is_active)
                    .then_with(|| {
                        b.sidebar_sort_ts
                            .partial_cmp(&a.sidebar_sort_ts)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .then_with(|| a.id.cmp(&b.id))
            });
            m.subagents = subs;
            recompute_parent_rollup(&mut m);
            sessions.push(m);
        }

        sort_sessions_by_priority(&mut sessions, &daemon_workspace);
        orphans.sort_by(|a, b| {
            b.last_active_ts
                .partial_cmp(&a.last_active_ts)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        });

        let shown_subagent_count: usize =
            sessions.iter().map(|s| s.subagents.len()).sum::<usize>() + orphans.len();
        let shown_archived_count = sessions.iter().filter(|s| s.archived).count();
        let shown_unarchived_main_count = sessions.len().saturating_sub(shown_archived_count);
        let total_main_count = total_main_count.max(shown_unarchived_main_count);
        let total_subagent_count = total_subagent_count.max(shown_subagent_count);
        let total_archived_count = total_archived_count.max(shown_archived_count);

        let mut snap = OverviewSnapshot {
            mode: "snapshot".to_string(),
            unchanged: false,
            stale: false,
            digest: String::new(),
            server_ms: t0.elapsed().as_millis() as u64,
            generated_at: format_utc_iso(now_epoch_sec()),
            generated_ts: round_dp(ref_now, 3),
            refresh_at,
            lang: lang.as_str().to_string(),
            fx_rate: round_dp(fx_rate, 4),
            fx_source,
            currency_code,
            currency_symbol: currency_sym,
            currency_explicit,
            daemon_workspace,
            show_history_subagents: show_history,
            thresholds: SnapshotThresholds {
                warn: cfg.context.warn_threshold,
                compact: cfg.context.compact_threshold,
                critical: cfg.context.critical_threshold,
                max: cfg.context.default_limit,
            },
            summary: SnapshotSummary {
                total_db_files: file_mtimes.len(),
                total_main_count,
                total_subagent_count,
                total_archived_count,
                archived_hidden_count: total_archived_count.saturating_sub(shown_archived_count),
                history_subagents_hidden_count: total_subagent_count
                    .saturating_sub(shown_subagent_count),
                shown_main_count: sessions.len(),
                shown_subagent_count,
                running_main_count: 0,
                running_subagent_count: 0,
                active_carbon_count: 0,
                carbon_concurrency_warning: false,
                compact_needed_count: 0,
                critical_count: 0,
                compacting_count: 0,
                error_session_count: 0,
                total_cost_usd: 0.0,
                total_cost_cny: 0.0,
            },
            active_carbon_count: 0,
            carbon_concurrency_warning: false,
            carbon_concurrency_note: None,
            sessions,
            cached_session_jsons: None,
            orphan_subagents: orphans,
            settings: None,
            ui_settings: None,
            settings_path: None,
            settings_error: cfg.settings_error.clone(),
            pending_grant: None,
        };
        recompute_summary_aggregates(&mut snap, active_carbon_count, lang);

        let mut session_json_by_cid: HashMap<String, Arc<str>> =
            HashMap::with_capacity(snap.sessions.len());
        let mut ordered_jsons: Vec<Arc<str>> = Vec::with_capacity(snap.sessions.len());
        for s in &snap.sessions {
            let encoded: Arc<str> = serde_json::to_string(s).unwrap_or_default().into();
            session_json_by_cid.insert(s.id.clone(), Arc::clone(&encoded));
            ordered_jsons.push(encoded);
        }
        snap.cached_session_jsons = Some(Arc::new(ordered_jsons));

        let selected_set: HashSet<String> =
            selected_mains.into_iter().chain(selected_subs).collect();
        let mut selected_main_mtimes: HashMap<String, f64> =
            HashMap::with_capacity(snap.sessions.len());
        for s in &snap.sessions {
            if let Some(&m) = file_mtimes.get(&s.id) {
                selected_main_mtimes.insert(s.id.clone(), m);
            }
        }
        let mut max_unselected_main_mtime = 0.0f64;
        let mut max_unselected_arch_mtime = 0.0f64;
        for (cid, &mtime) in &file_mtimes {
            if selected_set.contains(cid) {
                continue;
            }
            let s = summaries.get(cid);
            if !ws_filter.is_empty() && !s.is_some_and(|r| r.matches_workspace_filter(&ws_filter)) {
                continue;
            }
            if s.is_some_and(SummaryRecord::is_subagent) {
                continue;
            }
            if s.is_some_and(|r| r.archived) {
                if include_archived && mtime > max_unselected_arch_mtime {
                    max_unselected_arch_mtime = mtime;
                }
            } else if mtime > max_unselected_main_mtime {
                max_unselected_main_mtime = mtime;
            }
        }
        let turn_models: HashMap<String, Vec<String>> = turns_by_cid
            .iter()
            .map(|(cid, (turns, _))| (cid.clone(), collect_turn_models(turns)))
            .collect();
        let legacy_transcript_stamps: Vec<(String, TranscriptStamp)> = turns_by_cid
            .iter()
            .filter(|(_, (turns, _))| turns.iter().any(|t| t.after_turn_start.is_none()))
            .map(|(cid, _)| {
                (
                    cid.clone(),
                    JournalTailCache::stat_transcript_stamp(&self.ledger.data_root, cid),
                )
            })
            .collect();
        self.overview_state = Some(IncrementalOverviewState {
            key,
            selected_set,
            selected_main_mtimes,
            max_unselected_main_mtime,
            max_unselected_arch_mtime,
            running_ids,
            model_windows,
            turn_models,
            turns_cache: turns_by_cid,
            overlap_sigs,
            legacy_transcript_stamps,
            cid_refresh_at,
            global_refresh_at,
            session_json_by_cid,
            snap: snap.clone(),
        });

        if compute_digest {
            snap.digest = compute_snapshot_digest(&snap);
        }
        snap
    }

    #[allow(clippy::too_many_arguments)]
    fn try_incremental_overview_patch(
        &mut self,
        key: &OverviewCacheKey,
        summaries: &HashMap<String, SummaryRecord>,
        dir_delta: &DirPollDelta,
        ref_now: f64,
        fx_rate: f64,
        silent_timeout_sec: f64,
        t0: Instant,
        compute_digest: bool,
    ) -> Option<OverviewSnapshot> {
        if dir_delta.full_rescan
            || !dir_delta.removed_cids.is_empty()
            || dir_delta.dirty_cids.len() > 8
        {
            return None;
        }
        let mut st = self.overview_state.take()?;
        if st.key != *key || ref_now >= st.snap.refresh_at {
            return None;
        }
        // Invalidate if any selected legacy DB (missing `step_type`) has a changed `transcript.jsonl`.
        for (lcid, old_tstamp) in &st.legacy_transcript_stamps {
            if JournalTailCache::stat_transcript_stamp(&self.ledger.data_root, lcid) != *old_tstamp
            {
                return None;
            }
        }

        // Fast no-change refresh (only wall clock / generated_at changed, 0 dirty files).
        if dir_delta.dirty_cids.is_empty() {
            st.snap.generated_at = format_utc_iso(now_epoch_sec());
            st.snap.generated_ts = round_dp(ref_now, 3);
            st.snap.server_ms = t0.elapsed().as_millis() as u64;
            let mut out = st.snap.clone();
            self.overview_state = Some(st);
            if compute_digest {
                out.digest = compute_snapshot_digest(&out);
            }
            return Some(out);
        }

        // Verify every dirty CID can be handled incrementally without altering top-N selection.
        let mut in_selection_dirty: Vec<String> = Vec::with_capacity(dir_delta.dirty_cids.len());
        for cid in &dir_delta.dirty_cids {
            let s = summaries.get(cid);
            if s.is_some_and(|r| r.is_side_question) {
                // Side questions can flip running status on mtime bump -> full rebuild.
                return None;
            }
            if st.selected_set.contains(cid) {
                // Only patch sessions already materialized in `sessions` (top-level mains);
                // rare structural/empty-to-nonempty/subagent changes fall back cleanly.
                if st.snap.sessions.iter().any(|m| m.id == *cid) {
                    in_selection_dirty.push(cid.clone());
                } else {
                    return None;
                }
            } else {
                // Running sessions contribute to global model_windows / active_carbon_count even
                // when outside ws_filter; force full rebuild if any unselected running session changed.
                if st.running_ids.contains(cid) {
                    return None;
                }
                // Unselected CID modified: if filtered out by workspace/archived/subagent rules,
                // it cannot enter selection; otherwise its new mtime may promote it into top-N!
                let filtered_out = (!key.ws_filter.is_empty()
                    && !s.is_some_and(|r| r.matches_workspace_filter(&key.ws_filter)))
                    || (s.is_some_and(SummaryRecord::is_subagent) && !key.show_history)
                    || (s.is_some_and(|r| r.archived) && !key.include_archived);
                if !filtered_out {
                    return None;
                }
            }
        }

        let mut affected_models: HashSet<String> = HashSet::new();
        for cid in &in_selection_dirty {
            let stamp = self.ledger.cached_dir_stamps().get(cid).cloned();
            let new_mtime = stamp.as_ref().map_or(0.0, |s| s.eff_mtime);
            let is_arch = summaries.get(cid).is_some_and(|r| r.archived);
            let max_unsel = if is_arch {
                st.max_unselected_arch_mtime
            } else {
                st.max_unselected_main_mtime
            };
            if let Some(&old_mtime) = st.selected_main_mtimes.get(cid) {
                if new_mtime < old_mtime && max_unsel > 0.0 && new_mtime <= max_unsel {
                    return None;
                }
            }
            let Ok((turns, probe)) = self.ledger.try_read_turns_and_probe(cid, stamp.as_ref())
            else {
                return None;
            };
            if turns.is_empty()
                && !st.running_ids.contains(cid)
                && probe.live_phase.is_empty()
                && probe.live_error.is_empty()
            {
                return None;
            }
            st.selected_main_mtimes.insert(cid.clone(), new_mtime);
            let old_w = st.model_windows.remove(cid);
            let new_w = Self::make_model_window(
                cid,
                &turns,
                summaries.get(cid),
                new_mtime,
                st.running_ids.contains(cid),
            );
            let bounds_unchanged = match (&old_w, &new_w) {
                (Some(o), Some(n)) => {
                    o.model_key == n.model_key
                        && o.is_active == n.is_active
                        && o.min_ts == n.min_ts
                        && (n.is_active || o.max_ts == n.max_ts)
                }
                (None, None) => true,
                _ => false,
            };
            if !bounds_unchanged {
                if let Some(ref o) = old_w {
                    affected_models.insert(o.model_key.clone());
                }
                if let Some(ref n) = new_w {
                    affected_models.insert(n.model_key.clone());
                }
            }
            if let Some(w) = new_w {
                st.model_windows.insert(cid.clone(), w);
            }
            st.turn_models
                .insert(cid.clone(), collect_turn_models(&turns));
            st.turns_cache.insert(cid.clone(), (turns, probe));
        }

        // Build indexed model windows and detect if any sibling session's overlap_sig changed.
        let mut windows_by_model: HashMap<&str, Vec<&ActiveModelWindow>> = HashMap::new();
        for w in st.model_windows.values() {
            windows_by_model
                .entry(w.model_key.as_str())
                .or_default()
                .push(w);
        }

        let mut to_recompute: HashMap<String, Vec<usize>> = HashMap::new();
        for cid in &in_selection_dirty {
            if let Some((turns, _)) = st.turns_cache.get(cid) {
                let overlaps = compute_overlap_counts_indexed(cid, turns, &windows_by_model);
                st.overlap_sigs
                    .insert(cid.clone(), overlap_signature(&overlaps));
                to_recompute.insert(cid.clone(), overlaps);
            }
        }
        if !affected_models.is_empty() {
            for (cid, models) in &st.turn_models {
                if to_recompute.contains_key(cid)
                    || !models.iter().any(|m| affected_models.contains(m))
                {
                    continue;
                }
                if let Some((turns, _)) = st.turns_cache.get(cid) {
                    let overlaps = compute_overlap_counts_indexed(cid, turns, &windows_by_model);
                    let new_sig = overlap_signature(&overlaps);
                    if st.overlap_sigs.get(cid).copied() != Some(new_sig) {
                        if !st.snap.sessions.iter().any(|m| m.id == *cid) {
                            return None;
                        }
                        st.overlap_sigs.insert(cid.clone(), new_sig);
                        to_recompute.insert(cid.clone(), overlaps);
                    }
                }
            }
        }

        for (cid, overlaps) in to_recompute {
            let (turns, probe) = st.turns_cache.get(&cid)?;
            let stamp = self.ledger.cached_dir_stamps().get(&cid).cloned();
            let summary = summaries.get(&cid);
            let mut new_tel = self.build_metrics_cached(
                &cid,
                summary,
                turns,
                stamp.as_ref(),
                fx_rate,
                ref_now,
                Some(&overlaps),
                Some(probe),
            );
            if new_tel.is_subagent {
                return None;
            }
            let dl = per_cid_refresh_deadline(&new_tel, probe, summary, silent_timeout_sec);
            st.cid_refresh_at.insert(cid.clone(), dl);
            let pos = st.snap.sessions.iter().position(|m| m.id == cid)?;
            new_tel.subagents = std::mem::take(&mut st.snap.sessions[pos].subagents);
            recompute_parent_rollup(&mut new_tel);
            let encoded: Arc<str> = serde_json::to_string(&new_tel).unwrap_or_default().into();
            st.session_json_by_cid.insert(cid, encoded);
            st.snap.sessions[pos] = new_tel;
        }

        sort_sessions_by_priority(&mut st.snap.sessions, &key.daemon_workspace);
        let ordered_jsons: Vec<Arc<str>> = st
            .snap
            .sessions
            .iter()
            .map(|s| {
                st.session_json_by_cid
                    .get(&s.id)
                    .cloned()
                    .unwrap_or_else(|| serde_json::to_string(s).unwrap_or_default().into())
            })
            .collect();
        st.snap.cached_session_jsons = Some(Arc::new(ordered_jsons));
        let active_carbon_count = st
            .model_windows
            .values()
            .filter(|w| w.is_active && w.is_carbon)
            .count();
        recompute_summary_aggregates(&mut st.snap, active_carbon_count, key.lang);

        let refresh_at = st
            .cid_refresh_at
            .values()
            .copied()
            .fold(st.global_refresh_at, f64::min);
        st.snap.refresh_at = refresh_at;
        st.snap.generated_at = format_utc_iso(now_epoch_sec());
        st.snap.generated_ts = round_dp(ref_now, 3);
        st.snap.server_ms = t0.elapsed().as_millis() as u64;

        let mut out = st.snap.clone();
        self.overview_state = Some(st);
        if compute_digest {
            out.digest = compute_snapshot_digest(&out);
        }
        Some(out)
    }
}
