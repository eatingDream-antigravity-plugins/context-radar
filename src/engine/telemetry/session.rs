//! Single-session telemetry metric builder and turn-table row formatter.

use std::collections::HashMap;
use std::path::Path;

use crate::engine::rates::RateTable;
use crate::engine::telemetry::classify::{
    canonical_model_key, classify_cold_cache_turns_detailed, compute_live_state,
};
use crate::engine::telemetry::types::{
    format_utc_iso, is_side_question_active, is_subagent_active, round_dp, ColdCacheBreakdown,
    ColdCacheKind, MidLoopBreakdown, MidLoopSubReason, SessionTelemetry, TurnViewRow,
};
use crate::engine::tiers::{
    effective_critical_threshold, model_cache_ttl_sec, resolve_budget_tier,
};
use crate::ledger::{LiveStepProbe, SummaryRecord, TurnSample};
use crate::settings::DEFAULT_CONTEXT_LIMIT;

fn median_u64(vals: &mut [u64]) -> u64 {
    if vals.is_empty() {
        return 0;
    }
    vals.sort_unstable();
    let n = vals.len();
    if n % 2 == 1 {
        vals[n / 2]
    } else {
        (((vals[n / 2 - 1] as f64) + (vals[n / 2] as f64)) / 2.0).round() as u64
    }
}

fn median_f64(vals: &mut [f64]) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = vals.len();
    if n % 2 == 1 {
        vals[n / 2]
    } else {
        (vals[n / 2 - 1] + vals[n / 2]) / 2.0
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_session_telemetry(
    cid: &str,
    summary: Option<&SummaryRecord>,
    turns: &[TurnSample],
    eff_mtime: f64,
    fx_rate: f64,
    rates: &mut RateTable,
    now_ts: f64,
    transcript_step_types: Option<&HashMap<i64, String>>,
) -> SessionTelemetry {
    build_session_telemetry_with_probe(
        cid,
        summary,
        turns,
        eff_mtime,
        fx_rate,
        rates,
        now_ts,
        transcript_step_types,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_session_telemetry_with_overlap(
    cid: &str,
    summary: Option<&SummaryRecord>,
    turns: &[TurnSample],
    eff_mtime: f64,
    fx_rate: f64,
    rates: &mut RateTable,
    now_ts: f64,
    transcript_step_types: Option<&HashMap<i64, String>>,
    overlap_counts_by_turn: Option<&[usize]>,
) -> SessionTelemetry {
    build_session_telemetry_with_probe(
        cid,
        summary,
        turns,
        eff_mtime,
        fx_rate,
        rates,
        now_ts,
        transcript_step_types,
        overlap_counts_by_turn,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_session_telemetry_with_probe(
    cid: &str,
    summary: Option<&SummaryRecord>,
    turns: &[TurnSample],
    eff_mtime: f64,
    fx_rate: f64,
    rates: &mut RateTable,
    now_ts: f64,
    transcript_step_types: Option<&HashMap<i64, String>>,
    overlap_counts_by_turn: Option<&[usize]>,
    live_probe: Option<&LiveStepProbe>,
) -> SessionTelemetry {
    let cfg = rates.current_settings();
    let lang = rates.get_lang();
    let zh = lang.is_zh();
    let (currency_code, currency_sym) = rates.get_currency();

    let latest = turns.last();
    let latest_turn_step_idx = turns.iter().map(|t| t.step_idx).max().unwrap_or(-1);
    let mut sorted_t_indices: Vec<i64> = transcript_step_types
        .map(|m| {
            let mut ks: Vec<i64> = m.keys().copied().collect();
            ks.sort_unstable();
            ks
        })
        .unwrap_or_default();
    sorted_t_indices.dedup();

    let tmap_has_between = |lo_excl: i64, hi_excl: i64, pred: fn(&str) -> bool| -> bool {
        let Some(tmap) = transcript_step_types else {
            return false;
        };
        if sorted_t_indices.is_empty() || hi_excl <= lo_excl.saturating_add(1) {
            return false;
        }
        let lo = sorted_t_indices.partition_point(|&x| x <= lo_excl);
        let hi = sorted_t_indices.partition_point(|&x| x < hi_excl);
        sorted_t_indices[lo..hi]
            .iter()
            .any(|idx| tmap.get(idx).is_some_and(|s| pred(s.as_str())))
    };

    let mut checkpoint_count = 0usize;
    let mut last_ckpt_pos: Option<usize> = None;
    let mut first_post_ckpt_turn_pos: Option<usize> = None;
    let mut last_ckpt_pre_tokens: u64 = 0;

    for (i, t) in turns.iter().enumerate() {
        let prev_is_ckpt = i > 0 && turns[i - 1].is_checkpoint;
        let prev_step = if i > 0 { turns[i - 1].step_idx } else { -1 };
        let implicit_ckpt_before = !t.is_checkpoint
            && !prev_is_ckpt
            && (t.after_checkpoint
                || tmap_has_between(prev_step, t.step_idx, |s| s == "CHECKPOINT"));

        if implicit_ckpt_before {
            checkpoint_count += 1;
            first_post_ckpt_turn_pos = Some(i);
            last_ckpt_pre_tokens = turns[..i]
                .iter()
                .rev()
                .find(|p| p.context_tokens() > 0)
                .map_or(0, TurnSample::context_tokens);
        }
        if t.is_checkpoint {
            checkpoint_count += 1;
            last_ckpt_pos = Some(i);
            first_post_ckpt_turn_pos = Some(i + 1);
            last_ckpt_pre_tokens = if t.context_tokens() > 0 {
                t.context_tokens()
            } else {
                turns[..i]
                    .iter()
                    .rev()
                    .find(|p| p.context_tokens() > 0)
                    .map_or(0, TurnSample::context_tokens)
            };
        }
    }

    let is_compacting_now = live_probe.is_some_and(|p| p.live_phase == "compacting");
    let trailing_implicit_ckpt = !is_compacting_now
        && !latest.is_some_and(|t| t.is_checkpoint)
        && transcript_step_types.is_some_and(|tmap| {
            let lo = sorted_t_indices.partition_point(|&x| x <= latest_turn_step_idx);
            sorted_t_indices[lo..]
                .iter()
                .any(|idx| tmap.get(idx).map(String::as_str) == Some("CHECKPOINT"))
        });

    if trailing_implicit_ckpt {
        checkpoint_count += 1;
        first_post_ckpt_turn_pos = Some(turns.len());
        last_ckpt_pre_tokens = turns
            .iter()
            .rev()
            .find(|p| p.context_tokens() > 0)
            .map_or(0, TurnSample::context_tokens);
    }

    let turns_since_compact = match first_post_ckpt_turn_pos {
        Some(first_pos) => turns.len().saturating_sub(first_pos),
        None => turns.len(),
    };
    let just_compacted = latest.is_some_and(|t| t.is_checkpoint) || trailing_implicit_ckpt;

    let post_ckpt_slice = &turns[first_post_ckpt_turn_pos.unwrap_or(0).min(turns.len())..];
    let latest_active_ctx_turn = post_ckpt_slice
        .iter()
        .rev()
        .find(|t| !t.is_checkpoint && t.context_tokens() > 0);

    let compact_summary_bytes = live_probe.map_or(0, |p| p.compact_summary_bytes);
    let (pre_compact_tokens, latest_ctx) = if just_compacted {
        let summary_tok_est = if let Some(lt) = latest.filter(|t| t.is_checkpoint) {
            lt.output_tokens.clamp(2_500, 16_000)
        } else if compact_summary_bytes > 0 {
            ((compact_summary_bytes as u64) / 4).clamp(2_500, 16_000)
        } else {
            2_500
        };
        (
            last_ckpt_pre_tokens,
            cfg.context.est_post_compact_base + summary_tok_est,
        )
    } else {
        (
            last_ckpt_pre_tokens,
            latest_active_ctx_turn.map_or(0, TurnSample::context_tokens),
        )
    };

    let peak_ctx = turns
        .iter()
        .map(TurnSample::context_tokens)
        .max()
        .unwrap_or(0);
    let model_id = latest.map_or("unknown", |t| t.model.as_str());
    let default_disp = if zh { "未知模型" } else { "Unknown Model" };
    let model_disp = latest
        .map(|t| t.model_display.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default_disp);
    let price = rates.resolve_rate(model_id, model_disp);
    let ctx_limit = if price.context_limit > 0 {
        price.context_limit
    } else if cfg.context.default_limit > 0 {
        cfg.context.default_limit
    } else {
        DEFAULT_CONTEXT_LIMIT
    };
    let remaining_context_tokens = ctx_limit.saturating_sub(latest_ctx);
    let prof = resolve_budget_tier(model_id, model_disp, &cfg);

    let (mut total_in, mut total_cr, mut total_cw) = (0u64, 0u64, 0u64);
    let (mut total_out, mut total_thinking, mut total_response) = (0u64, 0u64, 0u64);
    let mut ttfts: Vec<u64> = Vec::with_capacity(turns.len());
    let mut tps_vals: Vec<f64> = Vec::with_capacity(turns.len());
    let mut e2e_tps_vals: Vec<f64> = Vec::with_capacity(turns.len());
    let mut total_usd = 0.0f64;

    for t in turns {
        total_in = total_in.saturating_add(t.input_tokens);
        total_cr = total_cr.saturating_add(t.cache_read);
        total_cw = total_cw.saturating_add(t.cache_write);
        total_out = total_out.saturating_add(t.output_tokens);
        let resp_tok = if t.thinking_tokens == 0 && t.response_tokens == 0 && t.output_tokens > 0 {
            t.output_tokens
        } else {
            t.response_tokens
        };
        total_thinking = total_thinking.saturating_add(t.thinking_tokens);
        total_response = total_response.saturating_add(resp_tok);
        if !t.is_checkpoint {
            if t.ttft_ms > 0 {
                ttfts.push(t.ttft_ms);
            }
            let tps = t.stream_tps();
            if tps > 0.0 {
                tps_vals.push(tps);
            }
            let e2e = t.e2e_tps();
            if e2e > 0.0 {
                e2e_tps_vals.push(e2e);
            }
        }
        total_usd += rates.calculate_cost_usd(
            &t.model,
            t.input_tokens,
            t.cache_read,
            t.cache_write,
            t.output_tokens,
            &t.model_display,
        );
    }

    let total_prompt = total_in.saturating_add(total_cr).saturating_add(total_cw);
    let cache_hit = if total_prompt > 0 {
        (total_cr as f64) / (total_prompt as f64) * 100.0
    } else {
        0.0
    };
    let thinking_share_pct = if total_out > 0 {
        round_dp(
            ((total_thinking as f64) / (total_out as f64) * 100.0).min(100.0),
            1,
        )
    } else {
        0.0
    };

    let latest_ttft_ms = turns
        .iter()
        .rev()
        .find(|t| !t.is_checkpoint && t.ttft_ms > 0)
        .map_or(0, |t| t.ttft_ms);
    let latest_stream_tps = turns
        .iter()
        .rev()
        .find(|t| !t.is_checkpoint && t.stream_tps() > 0.0)
        .map_or(0.0, |t| round_dp(t.stream_tps(), 1));

    let (mut last_loop_steps, mut last_loop_output_tokens, mut last_loop_thinking_tokens) =
        (0usize, 0u64, 0u64);
    let mut last_loop_cost_usd = 0.0f64;
    if !just_compacted {
        let active_start = first_post_ckpt_turn_pos.unwrap_or(0).min(turns.len());
        if let Some(rel_last) = turns[active_start..].iter().rposition(|t| !t.is_checkpoint) {
            let end_idx = active_start + rel_last;
            for idx in (active_start..=end_idx).rev() {
                let t = &turns[idx];
                if t.is_checkpoint {
                    break;
                }
                last_loop_steps += 1;
                last_loop_output_tokens = last_loop_output_tokens.saturating_add(t.output_tokens);
                last_loop_thinking_tokens =
                    last_loop_thinking_tokens.saturating_add(t.thinking_tokens);
                last_loop_cost_usd += rates.calculate_cost_usd(
                    &t.model,
                    t.input_tokens,
                    t.cache_read,
                    t.cache_write,
                    t.output_tokens,
                    &t.model_display,
                );
                let prev_step = if idx > 0 { turns[idx - 1].step_idx } else { -1 };
                let saw_loop_start_in_transcript = tmap_has_between(prev_step, t.step_idx, |s| {
                    matches!(s, "CHECKPOINT" | "USER_INPUT" | "SYSTEM_MESSAGE")
                });
                if t.after_turn_start == Some(true)
                    || t.after_checkpoint
                    || saw_loop_start_in_transcript
                {
                    break;
                }
            }
        }
    }

    let cold_classified =
        classify_cold_cache_turns_detailed(turns, transcript_step_types, overlap_counts_by_turn);
    let mut cold_breakdown = ColdCacheBreakdown::default();
    let mut mid_loop_breakdown = MidLoopBreakdown::default();
    for c in &cold_classified {
        match c.kind {
            ColdCacheKind::TurnStart => cold_breakdown.turn_start_cold += 1,
            ColdCacheKind::MidLoop => {
                cold_breakdown.mid_loop_cold += 1;
                match c.sub_reason {
                    MidLoopSubReason::SlowTurnSelfExpiry => {
                        mid_loop_breakdown.slow_turn_self_expiry += 1
                    }
                    MidLoopSubReason::ReplicaSpillover => mid_loop_breakdown.replica_spillover += 1,
                    MidLoopSubReason::ModelSwitchCold => mid_loop_breakdown.model_switch_cold += 1,
                    MidLoopSubReason::Other | MidLoopSubReason::None => {
                        mid_loop_breakdown.other += 1
                    }
                }
            }
            ColdCacheKind::PostCompact => cold_breakdown.post_compact_cold += 1,
            ColdCacheKind::None => {}
        }
    }
    let cold_cache_count = cold_breakdown.turn_start_cold
        + cold_breakdown.mid_loop_cold
        + cold_breakdown.post_compact_cold;

    let post_ckpt_start = match first_post_ckpt_turn_pos {
        Some(first_pos) => (first_pos + 1).min(turns.len()),
        None => 1.min(turns.len()),
    };
    let post_ckpt_turns = &turns[post_ckpt_start..];
    let post_ckpt_kinds = &cold_classified[post_ckpt_start..];
    let recent_start = post_ckpt_turns.len().saturating_sub(3);
    let recent_cold_rebuild = post_ckpt_turns[recent_start..]
        .iter()
        .zip(post_ckpt_kinds[recent_start..].iter())
        .any(|(t, c)| c.kind != ColdCacheKind::None && t.context_tokens() >= 60_000);

    let med_ttft = median_u64(&mut ttfts);
    let med_tps = round_dp(median_f64(&mut tps_vals), 1);
    let e2e_tps = round_dp(median_f64(&mut e2e_tps_vals), 1);
    let total_cny = total_usd * fx_rate;

    let crit_line = effective_critical_threshold(&prof, &cfg);
    let (level, suggest_compact) = if just_compacted {
        ("ok", false)
    } else if latest_ctx >= crit_line {
        ("critical", true)
    } else if latest_ctx >= prof.min_ctx {
        ("warn", latest_ctx >= prof.recommend_ctx)
    } else {
        ("ok", latest_ctx >= prof.recommend_ctx)
    };

    let killed = summary.is_some_and(|s| s.killed);
    let is_running = summary.is_some_and(|s| s.status == "CASCADE_RUN_STATUS_RUNNING" && !s.killed);
    let not_fully_idle = summary.is_some_and(|s| s.not_fully_idle && !s.killed);
    let is_side_question = summary.is_some_and(|s| s.is_side_question)
        || live_probe.is_some_and(|p| p.is_side_question);
    let is_subagent = is_side_question || summary.is_some_and(SummaryRecord::is_subagent);
    let agent_name = summary.map(|s| s.agent_name.clone()).unwrap_or_default();
    let parent_id = summary
        .map(|s| s.parent_conversation_id.clone())
        .unwrap_or_default();
    let archived = summary.is_some_and(|s| s.archived);
    let pinned = summary.is_some_and(|s| s.pinned);
    let workspace = summary.map(|s| s.workspace.clone()).unwrap_or_default();
    let workspaces = summary.map(|s| s.workspaces.clone()).unwrap_or_default();
    let workspace_name = if workspace.is_empty() {
        String::new()
    } else {
        let base = Path::new(workspace.trim_end_matches('/'))
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if workspaces.len() > 1 && !base.is_empty() {
            format!("{base} (+{})", workspaces.len() - 1)
        } else {
            base
        }
    };

    let short_id: String = cid.chars().take(8).collect();
    let title = if let Some(s) = summary.filter(|s| !s.title.is_empty()) {
        s.title.clone()
    } else if !agent_name.is_empty() {
        agent_name.clone()
    } else if let Some(s) = summary.filter(|s| !s.preview.is_empty()) {
        s.preview.chars().take(48).collect()
    } else if zh {
        format!("会话 {short_id}")
    } else {
        format!("Session {short_id}")
    };

    let summary_mod_ts = summary.map_or(0.0, SummaryRecord::last_modified_ts);
    let turn_ts = latest
        .filter(|t| t.timestamp > 0.0)
        .map_or(eff_mtime, |t| t.timestamp);
    let last_ts = if summary_mod_ts > 0.0 {
        summary_mod_ts.max(turn_ts)
    } else {
        turn_ts
    };

    let is_active = if is_side_question {
        is_side_question_active(killed, eff_mtime, now_ts, live_probe, latest_turn_step_idx)
    } else if is_subagent {
        is_subagent_active(
            summary,
            last_ts,
            now_ts,
            cfg.context.subagent_silent_timeout_sec,
        )
    } else {
        is_running || not_fully_idle
    };

    let run_state = if killed {
        "killed"
    } else if is_running {
        "running"
    } else if is_active {
        "active"
    } else {
        "idle"
    };

    let active_phase_str = if killed {
        ""
    } else {
        live_probe.map_or("", |p| p.live_phase.as_str())
    };
    let prev_non_ckpt_model = |slice: &[TurnSample]| {
        slice
            .iter()
            .rev()
            .find(|t| !t.is_checkpoint)
            .map(|t| canonical_model_key(&t.model, &t.model_display))
            .unwrap_or_default()
    };
    let cross_model_compact = if let Some(ckpt_pos) = last_ckpt_pos.filter(|_| just_compacted) {
        let mut ckpt_model =
            canonical_model_key(&turns[ckpt_pos].model, &turns[ckpt_pos].model_display);
        if ckpt_model.is_empty() && active_phase_str == "compacting" {
            ckpt_model = live_probe
                .map(|p| canonical_model_key(&p.live_model, ""))
                .unwrap_or_default();
        }
        let prev_model = prev_non_ckpt_model(&turns[..ckpt_pos]);
        !ckpt_model.is_empty() && !prev_model.is_empty() && ckpt_model != prev_model
    } else if active_phase_str == "compacting" {
        let active_model = live_probe
            .map(|p| canonical_model_key(&p.live_model, ""))
            .unwrap_or_default();
        let prev_model = prev_non_ckpt_model(turns);
        !active_model.is_empty() && !prev_model.is_empty() && active_model != prev_model
    } else {
        false
    };

    let effective_probe = if is_side_question && !is_active {
        None
    } else {
        live_probe
    };
    let (live_status, live_phase, live_elapsed_sec, live_error) = compute_live_state(
        effective_probe,
        is_active,
        summary.is_some(),
        killed,
        cross_model_compact,
        now_ts,
    );

    SessionTelemetry {
        id: cid.to_string(),
        conversation_id: cid.to_string(),
        short_id,
        title,
        agent_name,
        parent_id,
        is_subagent,
        is_side_question,
        is_running,
        not_fully_idle,
        is_active,
        run_state: run_state.to_string(),
        live_status,
        live_phase,
        live_elapsed_sec,
        live_error,
        killed,
        archived,
        pinned,
        status: summary.map(|s| s.status.clone()).unwrap_or_default(),
        workspace,
        workspaces,
        workspace_name,
        model: model_id.to_string(),
        model_display: model_disp.to_string(),
        model_short: rates.short_model_label(model_disp, model_id),
        cache_ttl_sec: model_cache_ttl_sec(model_id, model_disp) as u64,
        pricing_known: price.pricing_known,
        profile_label: prof.label,
        min_compact_tokens: prof.min_ctx,
        recommend_compact_tokens: prof.recommend_ctx,
        urgent_compact_tokens: crit_line,
        just_compacted,
        cross_model_compact,
        compact_summary_kb: if compact_summary_bytes > 0 {
            round_dp((compact_summary_bytes as f64) / 1024.0, 1)
        } else {
            0.0
        },
        pre_compact_tokens,
        checkpoint_count,
        turns_since_compact,
        recent_cold_rebuild,
        latest_context_tokens: latest_ctx,
        remaining_context_tokens,
        peak_context_tokens: peak_ctx,
        context_limit: ctx_limit,
        context_pct: if ctx_limit > 0 {
            round_dp((latest_ctx as f64) / (ctx_limit as f64) * 100.0, 1)
        } else {
            0.0
        },
        level: level.to_string(),
        suggest_compact,
        turns: turns.len(),
        cache_hit_rate: round_dp(cache_hit, 1),
        latest_cache_hit_rate: if just_compacted {
            latest.map_or(0.0, |t| round_dp(t.cache_hit_rate(), 1))
        } else {
            latest_active_ctx_turn
                .or(latest)
                .map_or(0.0, |t| round_dp(t.cache_hit_rate(), 1))
        },
        cold_cache_count,
        turn_start_cold_count: cold_breakdown.turn_start_cold,
        mid_loop_cold_count: cold_breakdown.mid_loop_cold,
        post_compact_cold_count: cold_breakdown.post_compact_cold,
        cold_cache_breakdown: cold_breakdown,
        mid_loop_breakdown,
        median_ttft_ms: med_ttft,
        median_stream_tps: med_tps,
        latest_ttft_ms,
        latest_stream_tps,
        e2e_tps,
        total_input_tokens: total_in,
        total_cache_read_tokens: total_cr,
        total_output_tokens: total_out,
        total_thinking_tokens: total_thinking,
        total_response_tokens: total_response,
        thinking_share_pct,
        last_loop_steps,
        last_loop_output_tokens,
        last_loop_thinking_tokens,
        last_loop_cost_usd: round_dp(last_loop_cost_usd, 4),
        last_loop_cost_cny: round_dp(last_loop_cost_usd * fx_rate, 2),
        cost_usd: round_dp(total_usd, 4),
        cost_cny: round_dp(total_cny, 2),
        currency_code,
        currency_symbol: currency_sym,
        summary_modified_ts: round_dp(summary_mod_ts, 3),
        sidebar_sort_ts: round_dp(last_ts, 3),
        last_active_ts: round_dp(last_ts, 3),
        last_active_iso: format_utc_iso(last_ts),
        subagents: Vec::new(),
        running_subagent_count: 0,
        history_subagent_count: 0,
        effective_last_active_ts: None,
        group_cost_usd: None,
        group_cost_cny: None,
    }
}

pub fn format_turn_rows(
    turns: &[TurnSample],
    limit: usize,
    fx_rate: f64,
    rates: &mut RateTable,
    transcript_step_types: Option<&HashMap<i64, String>>,
) -> Vec<TurnViewRow> {
    format_turn_rows_with_overlap(turns, limit, fx_rate, rates, transcript_step_types, None)
}

pub fn format_turn_rows_with_overlap(
    turns: &[TurnSample],
    limit: usize,
    fx_rate: f64,
    rates: &mut RateTable,
    transcript_step_types: Option<&HashMap<i64, String>>,
    overlap_counts_by_turn: Option<&[usize]>,
) -> Vec<TurnViewRow> {
    let cold_classified =
        classify_cold_cache_turns_detailed(turns, transcript_step_types, overlap_counts_by_turn);
    let lang = rates.get_lang();
    let (currency_code, currency_sym) = rates.get_currency();
    let start = turns.len().saturating_sub(limit);
    let mut rows = Vec::with_capacity(turns.len() - start);
    for (t, c) in turns[start..]
        .iter()
        .zip(cold_classified[start..].iter())
        .rev()
    {
        let usd = rates.calculate_cost_usd(
            &t.model,
            t.input_tokens,
            t.cache_read,
            t.cache_write,
            t.output_tokens,
            &t.model_display,
        );
        let c_kind = c.kind;
        let is_cold = c_kind != ColdCacheKind::None;
        let is_partial = is_cold && t.cache_read > 0;
        let ttl_sec = model_cache_ttl_sec(&t.model, &t.model_display) as u64;
        let (c_label, c_reason) = if c_kind == ColdCacheKind::MidLoop
            && !matches!(
                c.sub_reason,
                MidLoopSubReason::None | MidLoopSubReason::Other
            ) {
            c.sub_reason
                .label_and_reason_for_lang(lang, ttl_sec, is_partial)
        } else {
            c_kind.label_and_reason_for_lang_with_ttl(lang, is_partial, ttl_sec)
        };
        let (sub_reason_str, sub_label_str) = if c_kind == ColdCacheKind::MidLoop {
            let (sl, _) = c
                .sub_reason
                .label_and_reason_for_lang(lang, ttl_sec, is_partial);
            (c.sub_reason.as_str().to_string(), sl.to_string())
        } else {
            (String::new(), String::new())
        };
        let resp_tok = if t.thinking_tokens == 0 && t.response_tokens == 0 && t.output_tokens > 0 {
            t.output_tokens
        } else {
            t.response_tokens
        };
        rows.push(TurnViewRow {
            turn: t.turn_index,
            step_idx: t.step_idx,
            is_checkpoint: t.is_checkpoint,
            time_iso: format_utc_iso(t.timestamp),
            model: t.model.clone(),
            model_display: t.model_display.clone(),
            context_tokens: t.context_tokens(),
            input_tokens: t.input_tokens,
            cache_read_tokens: t.cache_read,
            cache_write_tokens: t.cache_write,
            output_tokens: t.output_tokens,
            thinking_tokens: t.thinking_tokens,
            response_tokens: resp_tok,
            cache_hit_rate: round_dp(t.cache_hit_rate(), 1),
            is_cold_cache: is_cold,
            is_partial_cold: is_partial,
            cold_cache_kind: c_kind.as_str().to_string(),
            cold_cache_label: c_label.to_string(),
            cold_cache_reason: c_reason.to_string(),
            cold_cache_sub_reason: sub_reason_str,
            cold_cache_sub_label: sub_label_str,
            ttft_ms: t.ttft_ms,
            total_ms: t.total_ms,
            stream_tps: round_dp(t.stream_tps(), 1),
            e2e_tps: round_dp(t.e2e_tps(), 1),
            cost_usd: round_dp(usd, 4),
            cost_cny: round_dp(usd * fx_rate, 3),
            currency_code: currency_code.clone(),
            currency_symbol: currency_sym.clone(),
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SettingsWatcher;

    fn sample_turn(
        turn_index: usize,
        step_idx: i64,
        ts: f64,
        in_tok: u64,
        cr_tok: u64,
        out_tok: u64,
        is_checkpoint: bool,
    ) -> TurnSample {
        TurnSample {
            turn_index,
            step_idx,
            timestamp: ts,
            model: "gemini-4-neon-high".into(),
            model_display: "Gemini 4 Standard (High)".into(),
            input_tokens: in_tok,
            cache_read: cr_tok,
            cache_write: 0,
            output_tokens: out_tok,
            thinking_tokens: out_tok / 2,
            response_tokens: out_tok - (out_tok / 2),
            ttft_ms: if out_tok > 0 { 900 } else { 0 },
            total_ms: if out_tok > 0 { 3_000 } else { 0 },
            response_id: format!("r{turn_index}"),
            step_type: if is_checkpoint { 23 } else { 15 },
            is_checkpoint,
            after_turn_start: None,
            after_checkpoint: false,
        }
    }

    #[test]
    fn telemetry_handles_zero_post_checkpoint_turns_and_trailing_partial_turn() {
        let mut rates = RateTable::new(SettingsWatcher::new(Some("none".into())), None, None);
        let cid = "80000000-0000-0000-0000-000000000801";

        let ckpt_turns = vec![
            sample_turn(1, 10, 1_000.0, 20_000, 350_000, 1_200, false),
            sample_turn(2, 11, 1_010.0, 5_000, 370_000, 4_000, true),
        ];
        let tel_ckpt = build_session_telemetry(
            cid,
            None,
            &ckpt_turns,
            1_010.0,
            7.2,
            &mut rates,
            1_020.0,
            None,
        );
        assert!(tel_ckpt.just_compacted);
        assert_eq!(tel_ckpt.turns_since_compact, 0);
        assert_eq!(tel_ckpt.last_loop_steps, 0);
        assert_eq!(tel_ckpt.last_loop_output_tokens, 0);
        assert!(!tel_ckpt.recent_cold_rebuild);

        let pre_turns = vec![sample_turn(1, 10, 1_000.0, 30_000, 360_000, 800, false)];
        let mut tmap = HashMap::new();
        tmap.insert(9, "USER_INPUT".to_string());
        tmap.insert(10, "PLANNER_RESPONSE".to_string());
        tmap.insert(11, "CHECKPOINT".to_string());

        let probe = LiveStepProbe {
            compact_summary_bytes: 16_000,
            ..LiveStepProbe::default()
        };
        let tel_tckpt = build_session_telemetry_with_probe(
            cid,
            None,
            &pre_turns,
            1_015.0,
            7.2,
            &mut rates,
            1_020.0,
            Some(&tmap),
            None,
            Some(&probe),
        );
        assert!(tel_tckpt.just_compacted);
        assert_eq!(tel_tckpt.checkpoint_count, 1);
        assert_eq!(tel_tckpt.turns_since_compact, 0);
        assert_eq!(tel_tckpt.pre_compact_tokens, 390_000);
        assert!(tel_tckpt.latest_context_tokens < 40_000);
        assert_eq!(tel_tckpt.level, "ok");
        assert!(!tel_tckpt.suggest_compact);
        assert_eq!(tel_tckpt.last_loop_steps, 0);

        let tel_empty = build_session_telemetry_with_probe(
            cid,
            None,
            &[],
            1_015.0,
            7.2,
            &mut rates,
            1_020.0,
            Some(&tmap),
            None,
            Some(&probe),
        );
        assert!(tel_empty.just_compacted);
        assert_eq!(tel_empty.turns_since_compact, 0);

        let mut partial_eof = sample_turn(2, 15, 1_600.0, 0, 0, 0, false);
        partial_eof.ttft_ms = 0;
        partial_eof.total_ms = 0;
        let turns_with_partial = vec![
            sample_turn(1, 10, 1_000.0, 20_000, 80_000, 600, false),
            partial_eof,
        ];
        let tel_partial = build_session_telemetry(
            cid,
            None,
            &turns_with_partial,
            1_600.0,
            7.2,
            &mut rates,
            1_605.0,
            None,
        );
        assert_eq!(tel_partial.latest_context_tokens, 100_000);
        assert!((tel_partial.latest_cache_hit_rate - 80.0).abs() < 0.1);
        assert_eq!(tel_partial.latest_ttft_ms, 900);
        assert!(tel_partial.latest_stream_tps > 0.0);

        let mut lagging_tmap = HashMap::new();
        lagging_tmap.insert(9, "USER_INPUT".to_string());
        lagging_tmap.insert(10, "PLANNER_RESPONSE".to_string());
        let turns_after_ttl = vec![
            sample_turn(1, 10, 1_000.0, 40_000, 0, 500, false),
            sample_turn(2, 15, 1_600.0, 50_000, 0, 500, false),
        ];
        let classified =
            classify_cold_cache_turns_detailed(&turns_after_ttl, Some(&lagging_tmap), None);
        assert_eq!(classified[1].kind, ColdCacheKind::TurnStart);
    }
}
