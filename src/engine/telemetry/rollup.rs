//! Overview priority sorting, parent/subagent rollup, summary aggregation, and refresh deadlines.

use crate::engine::grants::workspaces_overlap;
use crate::engine::telemetry::types::{
    round_dp, subagent_idle_at, OverviewSnapshot, SessionTelemetry,
};
use crate::i18n::{carbon_concurrency_warning_text, Lang};
use crate::ledger::{LiveStepProbe, SummaryRecord};

pub(crate) fn sort_sessions_by_priority(sessions: &mut [SessionTelemetry], daemon_workspace: &str) {
    sessions.sort_by(|a, b| {
        let a_ws = !daemon_workspace.is_empty()
            && workspaces_overlap(&a.workspace, &a.workspaces, daemon_workspace);
        let b_ws = !daemon_workspace.is_empty()
            && workspaces_overlap(&b.workspace, &b.workspaces, daemon_workspace);
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| (b.is_active && b_ws).cmp(&(a.is_active && a_ws)))
            .then_with(|| {
                b.sidebar_sort_ts
                    .partial_cmp(&a.sidebar_sort_ts)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.id.cmp(&b.id))
    });
}

pub(crate) fn recompute_parent_rollup(parent: &mut SessionTelemetry) {
    let run_subs = parent.subagents.iter().filter(|x| x.is_active).count();
    let hist_subs = parent.subagents.len() - run_subs;
    let eff_ts = parent
        .subagents
        .iter()
        .map(|x| x.last_active_ts)
        .fold(parent.last_active_ts, f64::max);
    let sort_ts = parent.summary_modified_ts.max(eff_ts);
    let group_usd = parent.cost_usd + parent.subagents.iter().map(|x| x.cost_usd).sum::<f64>();
    let group_cny = parent.cost_cny + parent.subagents.iter().map(|x| x.cost_cny).sum::<f64>();

    parent.running_subagent_count = run_subs;
    parent.history_subagent_count = hist_subs;
    parent.is_active = parent.is_active || run_subs > 0;
    if parent.is_active && parent.live_status == "ready" {
        parent.live_status = "running".to_string();
    }
    parent.effective_last_active_ts = Some(round_dp(eff_ts, 3));
    parent.sidebar_sort_ts = round_dp(sort_ts, 3);
    parent.group_cost_usd = Some(round_dp(group_usd, 4));
    parent.group_cost_cny = Some(round_dp(group_cny, 2));
}

pub(crate) fn recompute_summary_aggregates(
    snap: &mut OverviewSnapshot,
    active_carbon_count: usize,
    lang: Lang,
) {
    let running_main_count = snap.sessions.iter().filter(|s| s.is_active).count();
    let mut running_subagent_count = 0usize;
    let mut compact_needed_count = 0usize;
    let mut critical_count = 0usize;
    let mut compacting_count = 0usize;
    let mut error_session_count = 0usize;
    let mut total_cost_usd = 0.0f64;
    let mut total_cost_cny = 0.0f64;

    let mut accum = |item: &SessionTelemetry| {
        if item.is_subagent && item.is_active {
            running_subagent_count += 1;
        }
        if item.suggest_compact {
            compact_needed_count += 1;
        }
        if item.level == "critical" {
            critical_count += 1;
        }
        if item.live_phase == "compacting" {
            compacting_count += 1;
        }
        if item.live_status == "error" {
            error_session_count += 1;
        }
        total_cost_usd += item.cost_usd;
        total_cost_cny += item.cost_cny;
    };
    for s in &snap.sessions {
        accum(s);
        for sub in &s.subagents {
            accum(sub);
        }
    }
    for o in &snap.orphan_subagents {
        accum(o);
    }

    let carbon_warning = active_carbon_count >= 3;
    snap.active_carbon_count = active_carbon_count;
    snap.carbon_concurrency_warning = carbon_warning;
    snap.carbon_concurrency_note =
        carbon_warning.then(|| carbon_concurrency_warning_text(lang, active_carbon_count));
    snap.summary.running_main_count = running_main_count;
    snap.summary.running_subagent_count = running_subagent_count;
    snap.summary.active_carbon_count = active_carbon_count;
    snap.summary.carbon_concurrency_warning = carbon_warning;
    snap.summary.compact_needed_count = compact_needed_count;
    snap.summary.critical_count = critical_count;
    snap.summary.compacting_count = compacting_count;
    snap.summary.error_session_count = error_session_count;
    snap.summary.total_cost_usd = round_dp(total_cost_usd, 4);
    snap.summary.total_cost_cny = round_dp(total_cost_cny, 2);
}

pub(crate) fn per_cid_refresh_deadline(
    tel: &SessionTelemetry,
    probe: &LiveStepProbe,
    summary: Option<&SummaryRecord>,
    silent_timeout_sec: f64,
) -> f64 {
    let mut deadline = f64::INFINITY;
    if !tel.live_phase.is_empty() && probe.live_started_ts > 0.0 {
        let bucket_width = if tel.live_elapsed_sec < 60 { 5 } else { 10 };
        let next_bucket = tel.live_elapsed_sec + bucket_width;
        deadline = deadline.min(probe.live_started_ts + next_bucket as f64);
    }
    if tel.is_subagent && tel.is_active {
        if let Some(d) =
            summary.and_then(|s| subagent_idle_at(s, tel.last_active_ts, silent_timeout_sec))
        {
            deadline = deadline.min(d - 0.001);
        }
    }
    deadline
}
