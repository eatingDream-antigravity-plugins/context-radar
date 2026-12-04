//! Cold-cache attribution (3-way + partial prefix drop), indexed model overlap counts, and live state derivation.

use std::collections::HashMap;

use crate::engine::telemetry::types::{
    bucket_live_elapsed_sec, ActiveModelWindow, ColdCacheKind, ColdTurnClassification,
    MidLoopSubReason,
};
use crate::engine::tiers::model_cache_ttl_sec;
use crate::ledger::{LiveStepProbe, TurnSample};

/// Detect partial prefix cache drops where a small static prefix still hits (`cache_read > 0`),
/// but `cache_read` drops sharply (`>= 35%` and `>= 20k` tokens) relative to the prior turn's
/// cached prefix (`cache_read + cache_write >= 24k`) and triggers a large rebuild.
pub fn is_partial_prefix_drop(prev_t: Option<&TurnSample>, t: &TurnSample) -> bool {
    let Some(prev) = prev_t else { return false };
    if t.is_checkpoint || prev.is_checkpoint || t.after_checkpoint || t.cache_read == 0 {
        return false;
    }
    let prev_cached = prev.cache_read.saturating_add(prev.cache_write);
    if prev_cached < 24_000 {
        return false;
    }
    let drop_tokens = prev_cached.saturating_sub(t.cache_read);
    if drop_tokens < 20_000 || (t.cache_read as f64) > (prev_cached as f64) * 0.65 {
        return false;
    }
    t.cache_write >= 16_000
        || (t.cache_write.saturating_add(t.input_tokens) >= 24_000 && t.cache_hit_rate() < 65.0)
}

pub fn normalized_model_family(model: &str, model_display: &str) -> String {
    let mut s = if !model.trim().is_empty() && model.trim() != "unknown" {
        model.trim().to_ascii_lowercase()
    } else {
        model_display.trim().to_ascii_lowercase()
    };
    for suffix in ["-xhigh", "-high", "-medium", "-low"] {
        if let Some(stripped) = s.strip_suffix(suffix) {
            s = stripped.to_string();
            break;
        }
    }
    s
}

/// Fast indexed overlap counter eliminating O(S × T) string allocations and cross-model scans.
pub(crate) fn compute_overlap_counts_indexed(
    cid: &str,
    turns: &[TurnSample],
    windows_by_model: &HashMap<&str, Vec<&ActiveModelWindow>>,
) -> Vec<usize> {
    if windows_by_model.is_empty() || turns.is_empty() {
        return vec![1; turns.len()];
    }
    let mut out = Vec::with_capacity(turns.len());
    let mut last_raw: Option<(&str, &str)> = None;
    let mut last_key = String::new();

    for t in turns {
        let pair = (t.model.as_str(), t.model_display.as_str());
        if last_raw != Some(pair) {
            last_key = normalized_model_family(pair.0, pair.1);
            last_raw = Some(pair);
        }
        if last_key.is_empty() {
            out.push(1);
            continue;
        }
        let mut count = 1usize;
        if let Some(bucket) = windows_by_model.get(last_key.as_str()) {
            for w in bucket {
                if w.cid == cid {
                    continue;
                }
                let overlaps = if t.timestamp > 0.0 && w.min_ts > 0.0 {
                    w.min_ts - 60.0 <= t.timestamp
                        && (w.is_active || t.timestamp <= w.max_ts + 60.0)
                } else {
                    w.is_active
                };
                if overlaps {
                    count += 1;
                }
            }
        }
        out.push(count);
    }
    out
}

pub fn compute_overlap_counts(
    cid: &str,
    turns: &[TurnSample],
    windows: &[ActiveModelWindow],
) -> Vec<usize> {
    if windows.is_empty() {
        return vec![1; turns.len()];
    }
    let mut by_model: HashMap<&str, Vec<&ActiveModelWindow>> = HashMap::new();
    for w in windows {
        by_model.entry(w.model_key.as_str()).or_default().push(w);
    }
    compute_overlap_counts_indexed(cid, turns, &by_model)
}

#[inline]
pub(crate) fn overlap_signature(counts: &[usize]) -> u64 {
    let mut sig = 0u64;
    for &c in counts {
        sig = sig
            .wrapping_mul(0x0000_0100_0000_01b3)
            .wrapping_add(u64::from(c >= 3));
    }
    sig
}

pub fn classify_cold_cache_turns_detailed(
    turns: &[TurnSample],
    transcript_step_types: Option<&HashMap<i64, String>>,
    overlap_counts_by_turn: Option<&[usize]>,
) -> Vec<ColdTurnClassification> {
    let mut sorted_indices: Vec<i64> = transcript_step_types
        .map(|m| {
            let mut ks: Vec<i64> = m.keys().copied().collect();
            ks.sort_unstable();
            ks
        })
        .unwrap_or_default();
    sorted_indices.dedup();

    let mut results = Vec::with_capacity(turns.len());
    for (i, t) in turns.iter().enumerate() {
        let prev_t = (i > 0).then(|| &turns[i - 1]);
        let full_cold = t.is_cold_cache();
        let partial_cold = !full_cold && is_partial_prefix_drop(prev_t, t);
        if !full_cold && !partial_cold {
            results.push(ColdTurnClassification {
                kind: ColdCacheKind::None,
                sub_reason: MidLoopSubReason::None,
                partial: false,
            });
            continue;
        }

        let prev_step = prev_t.map_or(-1, |p| p.step_idx);
        let mut saw_ckpt_between = false;
        let mut saw_user_or_sys_between = false;
        if let Some(tmap) = transcript_step_types {
            if !sorted_indices.is_empty() {
                let lo = sorted_indices.partition_point(|&x| x <= prev_step);
                let hi = sorted_indices.partition_point(|&x| x < t.step_idx);
                if lo < hi {
                    for &idx in &sorted_indices[lo..hi] {
                        if let Some(st) = tmap.get(&idx) {
                            if st == "CHECKPOINT" {
                                saw_ckpt_between = true;
                            } else if st == "USER_INPUT" || st == "SYSTEM_MESSAGE" {
                                saw_user_or_sys_between = true;
                            }
                        }
                    }
                }
            }
        }
        let transcript_covers_gap = sorted_indices
            .last()
            .is_some_and(|&max_idx| max_idx >= t.step_idx.saturating_sub(1));

        let ttl_sec = model_cache_ttl_sec(&t.model, &t.model_display);
        let start_dt = prev_t.and_then(|p| t.start_delta_sec(p));
        let idle_gap = prev_t.and_then(|p| t.idle_gap_sec(p));
        let model_switched = prev_t.is_some_and(|p| t.is_model_or_effort_switch(p));
        let concurrent_same_model = overlap_counts_by_turn
            .and_then(|s| s.get(i).copied())
            .unwrap_or(1);
        let prefix_rollback = partial_cold
            && (turns[..i.saturating_sub(1)].iter().any(|e| {
                !e.is_checkpoint
                    && e.context_tokens() > 0
                    && t.cache_read.abs_diff(e.context_tokens()) <= 64
            }) || turns.first().is_some_and(|t0| {
                !t0.is_checkpoint
                    && t0.context_tokens() >= 8_000
                    && t.cache_read >= 8_000
                    && t.cache_read <= t0.context_tokens().saturating_add(512)
            }));

        let kind = if t.after_checkpoint
            || prev_t.is_some_and(|p| p.is_checkpoint)
            || saw_ckpt_between
        {
            ColdCacheKind::PostCompact
        } else if prev_t.is_none() || t.after_turn_start == Some(true) || saw_user_or_sys_between {
            if partial_cold && start_dt.unwrap_or(0.0) < ttl_sec {
                ColdCacheKind::MidLoop
            } else {
                ColdCacheKind::TurnStart
            }
        } else if t.after_turn_start == Some(false)
            || transcript_covers_gap
            || partial_cold
            || (idle_gap.is_some_and(|g| g < 60.0) && start_dt.is_some_and(|d| d >= ttl_sec))
        {
            ColdCacheKind::MidLoop
        } else if start_dt.is_some_and(|d| d >= ttl_sec) {
            ColdCacheKind::TurnStart
        } else {
            ColdCacheKind::MidLoop
        };

        let sub_reason = if kind == ColdCacheKind::MidLoop {
            if model_switched {
                MidLoopSubReason::ModelSwitchCold
            } else if idle_gap.is_some_and(|g| g < 60.0) && start_dt.is_some_and(|d| d >= ttl_sec) {
                MidLoopSubReason::SlowTurnSelfExpiry
            } else if prefix_rollback
                || (idle_gap.is_some_and(|g| g < 60.0) && concurrent_same_model >= 3)
            {
                MidLoopSubReason::ReplicaSpillover
            } else {
                MidLoopSubReason::Other
            }
        } else {
            MidLoopSubReason::None
        };

        results.push(ColdTurnClassification {
            kind,
            sub_reason,
            partial: partial_cold,
        });
    }
    results
}

pub fn classify_cold_cache_turns(
    turns: &[TurnSample],
    transcript_step_types: Option<&HashMap<i64, String>>,
) -> Vec<ColdCacheKind> {
    classify_cold_cache_turns_detailed(turns, transcript_step_types, None)
        .into_iter()
        .map(|c| c.kind)
        .collect()
}

pub(crate) fn canonical_model_key(model: &str, model_display: &str) -> String {
    let m = model.trim().to_ascii_lowercase();
    if !m.is_empty() && m != "unknown" {
        return m;
    }
    let d = model_display.trim().to_ascii_lowercase();
    if !d.is_empty() && d != "未知模型" && d != "unknown model" {
        return d;
    }
    String::new()
}

pub(crate) fn compute_live_state(
    probe: Option<&LiveStepProbe>,
    is_active: bool,
    has_summary: bool,
    killed: bool,
    cross_model_compact: bool,
    now_ts: f64,
) -> (String, String, u64, String) {
    if killed {
        let live_error = probe.map(|p| p.live_error.clone()).unwrap_or_default();
        let live_status = if !live_error.is_empty() {
            "error"
        } else {
            "ready"
        };
        return (live_status.to_string(), String::new(), 0, live_error);
    }

    let raw_phase = probe.map(|p| p.live_phase.clone()).unwrap_or_default();
    let live_phase = if has_summary && !is_active && raw_phase != "compacting" {
        String::new()
    } else {
        raw_phase
    };
    let raw_elapsed = if !live_phase.is_empty() {
        probe
            .filter(|p| p.live_started_ts > 0.0)
            .map_or(0, |p| (now_ts - p.live_started_ts).max(0.0) as u64)
    } else {
        0
    };
    let live_elapsed_sec = bucket_live_elapsed_sec(raw_elapsed);

    let has_newer_active = !live_phase.is_empty()
        && probe.is_some_and(|p| {
            p.live_active_step_idx > p.live_error_step_idx || live_phase == "compacting"
        });
    let live_error = if has_newer_active {
        String::new()
    } else {
        probe.map(|p| p.live_error.clone()).unwrap_or_default()
    };

    let live_status = if !live_error.is_empty() {
        "error"
    } else if !live_phase.is_empty()
        && (live_elapsed_sec >= 45 || (live_phase == "compacting" && cross_model_compact))
    {
        "waiting"
    } else if !live_phase.is_empty() || is_active {
        "running"
    } else {
        "ready"
    };

    (
        live_status.to_string(),
        live_phase,
        live_elapsed_sec,
        live_error,
    )
}
