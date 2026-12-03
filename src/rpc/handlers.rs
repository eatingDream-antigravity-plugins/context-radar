//! Tool and MCP App resource handlers (`overview`, `turns`, `hotspots`, `prepare_handoff`, `resources/read`).

use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Map, Value};

use crate::engine::budget::prepare_handoff_plan;
use crate::engine::pruner::distill_slice_with_lang;
use crate::engine::telemetry::{now_epoch_sec, OverviewSnapshot};
use crate::i18n::select_display_cost;
use crate::rpc::protocol::{McpDaemon, NonDefaultSnapCache, QueryCacheKey};
use crate::rpc::swr::{
    effective_theme, inject_boot_html, render_and_cache_panel_boot, SnapshotInputs,
    POLL_CACHE_MAX_AGE, RESOURCE_SWR_TTL, SWR_STALE_TTL,
};
use crate::rpc::tools::{
    fmt_k, format_live_status_tag, summarize_snapshot_text, APP_MIME, HANDOFF_URI, PANEL_URI,
};

pub(crate) fn str_arg(args: &Map<String, Value>, key: &str) -> String {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

pub(crate) fn str_arg_or(args: &Map<String, Value>, key: &str, default: &str) -> String {
    let s = str_arg(args, key);
    if s.is_empty() {
        default.to_string()
    } else {
        s
    }
}

pub(crate) fn bool_arg(args: &Map<String, Value>, key: &str, default: bool) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(default)
}

pub(crate) fn u64_arg(args: &Map<String, Value>, key: &str, default: u64) -> u64 {
    args.get(key)
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_i64().filter(|&n| n >= 0).map(|n| n as u64))
        })
        .unwrap_or(default)
}

pub(crate) enum OverviewDispatch {
    Json(Value),
    Snapshot {
        text: String,
        snap: Arc<OverviewSnapshot>,
        server_ms: u64,
    },
}

impl McpDaemon {
    pub(crate) fn handle_overview_dispatch(
        &mut self,
        args: &Map<String, Value>,
    ) -> OverviewDispatch {
        let act = str_arg_or(args, "action", "snapshot");
        if act == "turns" {
            return OverviewDispatch::Json(self.handle_turns_tool(args));
        }

        let t0 = Instant::now();
        let show_history = bool_arg(args, "show_history", false);
        let include_archived = bool_arg(args, "include_archived", false);
        let limit = u64_arg(args, "limit", 25) as usize;
        let ws_filter = str_arg(args, "workspace_filter");
        let cid_scope = str_arg(args, "conversation_id");
        let fresh = bool_arg(args, "fresh", false);
        let if_digest = {
            let d = str_arg(args, "if_digest");
            if !d.is_empty() {
                d
            } else {
                str_arg(args, "if_hash")
            }
        };
        let is_default_query = !show_history
            && !include_archived
            && limit == 25
            && ws_filter.is_empty()
            && cid_scope.is_empty();

        // Single O(Δ) OS watcher poll shared by SWR validation and telemetry snapshot building.
        let (inputs, dir_delta) =
            SnapshotInputs::capture_with_delta(&mut self.engine, &self.grants);
        let max_age = if if_digest.is_empty() {
            SWR_STALE_TTL
        } else {
            POLL_CACHE_MAX_AGE
        };
        let cur_lang = self.engine.rates.get_lang().as_str();
        let now_sec = now_epoch_sec();
        let eff_ws = self
            .engine
            .effective_daemon_workspace_polled()
            .unwrap_or_default();

        let cached = if fresh {
            None
        } else if is_default_query {
            self.swr
                .valid_snapshot(&inputs, cur_lang, max_age, now_sec)
                .filter(|s| s.daemon_workspace == eff_ws)
        } else {
            let qkey = QueryCacheKey {
                limit,
                show_history,
                include_archived,
                ws_filter: ws_filter.clone(),
                cid_scope: cid_scope.clone(),
            };
            self.non_default_cache.as_ref().and_then(|c| {
                (c.query == qkey
                    && c.built_at.elapsed() < max_age
                    && now_sec < c.snap.refresh_at
                    && c.snap.lang == cur_lang
                    && c.snap.daemon_workspace == eff_ws
                    && c.inputs == inputs)
                    .then(|| Arc::clone(&c.snap))
            })
        };

        let snap = if let Some(snap) = cached {
            snap
        } else {
            let mut snap = self.engine.build_overview_snapshot_polled(
                limit,
                show_history,
                include_archived,
                &ws_filter,
                None,
                &dir_delta,
                false,
            );
            let cid_opt = (!cid_scope.is_empty()).then_some(cid_scope.as_str());
            let ws_opt = (!ws_filter.is_empty()).then_some(ws_filter.as_str());
            self.attach_grant_and_rehash(&mut snap, cid_opt, ws_opt);
            snap.server_ms = t0.elapsed().as_millis() as u64;
            let snap = Arc::new(snap);
            if is_default_query {
                self.swr.put_cached(Arc::clone(&snap), inputs, t0);
            } else if now_epoch_sec() < snap.refresh_at {
                self.non_default_cache = Some(NonDefaultSnapCache {
                    query: QueryCacheKey {
                        limit,
                        show_history,
                        include_archived,
                        ws_filter,
                        cid_scope,
                    },
                    inputs,
                    snap: Arc::clone(&snap),
                    built_at: t0,
                });
            }
            snap
        };

        let server_ms = t0.elapsed().as_millis() as u64;
        if if_digest == snap.digest {
            return OverviewDispatch::Json(json!({
                "content": [{ "type": "text", "text": "unchanged" }],
                "structuredContent": {
                    "mode": "snapshot",
                    "unchanged": true,
                    "digest": snap.digest,
                    "server_ms": server_ms
                },
                "isError": false
            }));
        }

        let text = summarize_snapshot_text(&snap);
        OverviewDispatch::Snapshot {
            text,
            snap,
            server_ms,
        }
    }

    pub(crate) fn handle_hotspots_tool(&mut self, args: &Map<String, Value>) -> Value {
        let lang = self.engine.rates.get_lang();
        let zh = lang.is_zh();
        let cid_arg = str_arg(args, "conversation_id");
        let target = self.engine.resolve_session_fast(&cid_arg, None);
        let cid = target
            .as_ref()
            .map(|t| t.id.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or(cid_arg);
        if cid.is_empty() {
            return json!({
                "content": [{ "type": "text", "text": if zh { "未找到目标会话" } else { "Target session not found" } }],
                "isError": true
            });
        }
        let turns = self.engine.ledger.read_turns(&cid, None);
        let mode = str_arg_or(args, "mode", "hotspots");
        let start_step = args.get("start_step").and_then(Value::as_i64);
        let end_step = args.get("end_step").and_then(Value::as_i64);
        let save_note = bool_arg(args, "save_note", false);
        let top_k = u64_arg(args, "top_k", 8) as usize;
        let root = self.engine.ledger.data_root.clone();
        let res = distill_slice_with_lang(
            &root,
            &cid,
            &turns,
            &mode,
            start_step,
            end_step,
            save_note,
            top_k,
            &mut self.engine.ledger.journal_cache,
            lang,
        );
        if !res.found || res.error.is_some() {
            return json!({
                "content": [{ "type": "text", "text": res.error.clone().unwrap_or_else(|| if zh { "提炼失败".into() } else { "Distillation failed".into() }) }],
                "structuredContent": res,
                "isError": true
            });
        }
        let txt = if res.mode == "hotspots" {
            let active_rng = res.active_step_range.unwrap_or([0, 0]);
            let rec_rng = res.recommended_distill_range.unwrap_or([0, 0]);
            let rows: Vec<String> = res
                .hotspots
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .map(|h| {
                    if zh {
                        format!(
                            "  · 轮 #{} (step {}，归因步 {}–{}): +{} → {} | {}",
                            h.turn,
                            h.step_idx,
                            h.cause_step_range[0],
                            h.cause_step_range[1],
                            fmt_k(h.delta_tokens),
                            fmt_k(h.context_after),
                            h.cause
                        )
                    } else {
                        format!(
                            "  · Turn #{} (step {}, caused by steps {}–{}): +{} → {} | {}",
                            h.turn,
                            h.step_idx,
                            h.cause_step_range[0],
                            h.cause_step_range[1],
                            fmt_k(h.delta_tokens),
                            fmt_k(h.context_after),
                            h.cause
                        )
                    }
                })
                .collect();
            if zh {
                format!(
                    "会话 {cid} 上下文膨胀热点（活跃步 {}–{}，建议旁路提炼区间 start_step={}, end_step={}）：\n{}",
                    active_rng[0],
                    active_rng[1],
                    rec_rng[0],
                    rec_rng[1],
                    if rows.is_empty() {
                        "  · 当前检查点后尚无明显单步膨胀".to_string()
                    } else {
                        rows.join("\n")
                    }
                )
            } else {
                format!(
                    "Context bloat hotspots for {cid} (active steps {}–{}, recommended slice start_step={}, end_step={}):\n{}",
                    active_rng[0],
                    active_rng[1],
                    rec_rng[0],
                    rec_rng[1],
                    if rows.is_empty() {
                        "  · No significant single-turn spikes since last checkpoint".to_string()
                    } else {
                        rows.join("\n")
                    }
                )
            }
        } else {
            let mut s = res.digest.clone().unwrap_or_default();
            if let Some(p) = res.saved_note_path.as_deref().filter(|x| !x.is_empty()) {
                s.push_str(&if zh {
                    format!("\n- 已存备忘：{p}")
                } else {
                    format!("\n- Saved note: {p}")
                });
            }
            if let Some(h) = res.handoff_hint.as_deref().filter(|x| !x.is_empty()) {
                s.push_str(&if zh {
                    format!("\n- 复用建议：{h}")
                } else {
                    format!("\n- Next step: {h}")
                });
            }
            s
        };
        json!({
            "content": [{ "type": "text", "text": txt }],
            "structuredContent": res,
            "isError": false
        })
    }

    pub(crate) fn handle_prepare_handoff_tool(&mut self, args: &Map<String, Value>) -> Value {
        let cid_arg = str_arg(args, "conversation_id");
        let rem_turns = u64_arg(args, "estimated_remaining_turns", 12) as usize;
        let noisy = u64_arg(args, "upcoming_noisy_tokens", 0);
        let target = self.engine.resolve_session_fast(&cid_arg, None);
        let plan = prepare_handoff_plan(target.as_ref(), rem_turns, noisy, &mut self.engine.rates);
        if !plan.found {
            return json!({
                "content": [{ "type": "text", "text": plan.reason.clone().unwrap_or_else(|| plan.headline.clone()) }],
                "structuredContent": plan,
                "isError": false
            });
        }
        let zh = plan.lang == "zh-CN";
        let prof = plan.profile.as_ref().unwrap();
        let rcp = plan.partial_compaction_recipes.as_ref().unwrap();
        let sym = if plan.currency_symbol.is_empty() {
            if zh {
                "¥"
            } else {
                "$"
            }
        } else {
            plan.currency_symbol.as_str()
        };
        let ovh = select_display_cost(
            plan.compact_overhead_usd,
            plan.compact_overhead_cny,
            &plan.currency_code,
        );
        let sav = select_display_cost(
            plan.per_turn_saving_usd,
            plan.per_turn_saving_cny,
            &plan.currency_code,
        );
        let econ_line = if plan.pricing_known {
            if zh {
                format!(
                    "冷缓存+摘要约 {sym}{ovh:.2}，后续每轮省 {sym}{sav:.3}，需 >= {} 轮回本。",
                    plan.break_even_turns
                )
            } else {
                format!("compaction + rebuild ~{sym}{ovh:.2}, saves ~{sym}{sav:.3}/turn, break-even >= {} turns.", plan.break_even_turns)
            }
        } else if zh {
            format!(
                "模型单价未配置，按 KV 缓存物理模型估算需 >= {} 轮回本。",
                plan.break_even_turns
            )
        } else {
            format!(
                "unpriced model; token-physics break-even >= {} turns.",
                plan.break_even_turns
            )
        };
        let txt = if zh {
            format!(
                "{}\n- 会话：{} ({}) | {} | 档位：{}\n- 上下文：{} / {}（下限 {} · 推荐 {} · 紧急 {}）\n- 回本估算：{econ_line}\n- 切片摘要：{}\n- 分支隔离：{}\n- 接力新会话：{}",
                plan.headline, plan.title, plan.conversation_id, plan.model_display, prof.label,
                fmt_k(plan.current_context_tokens), fmt_k(plan.context_limit),
                fmt_k(prof.min_ctx), fmt_k(prof.recommend_ctx), fmt_k(prof.urgent_ctx),
                rcp.past_slice_distill, rcp.future_branch_fold, rcp.official_handoff_new
            )
        } else {
            format!(
                "{}\n- Session: {} ({}) | {} | Tier: {}\n- Context: {} / {} (floor {} · target {} · urgent {})\n- Break-even: {econ_line}\n- Slice notes: {}\n- Branch isolation: {}\n- Session handoff: {}",
                plan.headline, plan.title, plan.conversation_id, plan.model_display, prof.label,
                fmt_k(plan.current_context_tokens), fmt_k(plan.context_limit),
                fmt_k(prof.min_ctx), fmt_k(prof.recommend_ctx), fmt_k(prof.urgent_ctx),
                rcp.past_slice_distill, rcp.future_branch_fold, rcp.official_handoff_new
            )
        };
        json!({
            "content": [{ "type": "text", "text": txt }],
            "structuredContent": plan,
            "isError": false
        })
    }

    pub(crate) fn handle_turns_tool(&mut self, args: &Map<String, Value>) -> Value {
        let zh = self.engine.rates.get_lang().is_zh();
        let cid = str_arg(args, "conversation_id");
        let limit = u64_arg(args, "limit", 30) as usize;
        let detail = self.engine.get_session_turns(&cid, limit);
        if let Some(ref err) = detail.error {
            return json!({
                "content": [{ "type": "text", "text": err }],
                "structuredContent": detail,
                "isError": true
            });
        }
        let short: String = detail.conversation_id.chars().take(8).collect();
        let mut extra_parts: Vec<String> = Vec::new();
        if let Some(ref sess) = detail.session {
            let live_tag = format_live_status_tag(sess, zh);
            if !live_tag.is_empty()
                && (matches!(sess.live_status.as_str(), "error" | "waiting")
                    || sess.live_phase == "compacting")
            {
                extra_parts.push(live_tag.trim().to_string());
            }
            if sess.context_limit > 0 {
                extra_parts.push(if zh {
                    format!("余 {}", fmt_k(sess.remaining_context_tokens))
                } else {
                    format!("{} left", fmt_k(sess.remaining_context_tokens))
                });
            }
            if sess.total_thinking_tokens > 0 {
                extra_parts.push(if zh {
                    format!("思考 {:.0}%", sess.thinking_share_pct)
                } else {
                    format!("think {:.0}%", sess.thinking_share_pct)
                });
            }
            if sess.cross_model_compact {
                extra_parts.push(
                    if zh {
                        "跨模型压缩"
                    } else {
                        "cross-model compact"
                    }
                    .to_string(),
                );
            }
        }
        let extra_note = if extra_parts.is_empty() {
            String::new()
        } else {
            format!(" | {}", extra_parts.join(" · "))
        };
        let mid_note = detail
            .mid_loop_breakdown
            .as_ref()
            .filter(|m| {
                m.slow_turn_self_expiry > 0 || m.replica_spillover > 0 || m.model_switch_cold > 0
            })
            .map(|m| {
                if zh {
                    format!(
                        "（中途断缓：慢轮 {} / 副本溢出 {} / 切换模型 {}）",
                        m.slow_turn_self_expiry, m.replica_spillover, m.model_switch_cold
                    )
                } else {
                    format!(
                        " (mid-loop: slow-turn {}, replica-spillover {}, model-switch {})",
                        m.slow_turn_self_expiry, m.replica_spillover, m.model_switch_cold
                    )
                }
            })
            .unwrap_or_default();
        let text = if zh {
            format!(
                "会话 {short} 最近 {} 轮明细{extra_note}{mid_note}",
                detail.turns.len()
            )
        } else {
            format!(
                "Last {} turn(s) for session {short}{extra_note}{mid_note}",
                detail.turns.len()
            )
        };
        json!({
            "content": [{ "type": "text", "text": text }],
            "structuredContent": detail,
            "isError": false
        })
    }

    pub(crate) fn read_resource(
        &mut self,
        params: &Map<String, Value>,
    ) -> Result<Value, (i64, String)> {
        self.sync_panel_lang();
        let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
        if uri.is_empty() {
            return Err((-32602, "uri must be a non-empty string".to_string()));
        }
        if uri != PANEL_URI && uri != HANDOFF_URI {
            return Err((-32002, format!("Resource not found: {uri}")));
        }

        let panel_path = self.resolve_panel_path();
        let html = if uri == PANEL_URI {
            let built_at = Instant::now();
            let (inputs, dir_delta) =
                SnapshotInputs::capture_with_delta(&mut self.engine, &self.grants);
            let eff_ws = self
                .engine
                .effective_daemon_workspace_polled()
                .unwrap_or_default();
            let cached_snap = self
                .swr
                .valid_snapshot(
                    &inputs,
                    self.engine.rates.get_lang().as_str(),
                    RESOURCE_SWR_TTL,
                    now_epoch_sec(),
                )
                .filter(|s| s.daemon_workspace == eff_ws);
            let snap = if let Some(s) = cached_snap {
                s
            } else {
                let mut snap = self
                    .engine
                    .build_overview_snapshot_polled(25, false, false, "", None, &dir_delta, false);
                self.attach_grant_and_rehash(&mut snap, None, None);
                snap.stale = false;
                let snap = Arc::new(snap);
                self.swr.put_cached(Arc::clone(&snap), inputs, built_at);
                snap
            };

            let (templates, mtime_ns, size) =
                self.swr.load_html(&panel_path).map_err(|e| (-32603, e))?;

            if let Some(cached_html) =
                self.swr
                    .get_rendered_panel(&panel_path, mtime_ns, size, &snap.digest, false)
            {
                cached_html
            } else {
                render_and_cache_panel_boot(
                    &self.swr,
                    panel_path,
                    &templates,
                    mtime_ns,
                    size,
                    snap.as_ref(),
                )
            }
        } else {
            let (templates, _, _) = self.swr.load_html(&panel_path).map_err(|e| (-32603, e))?;
            let lang = self.engine.rates.get_lang().as_str();
            let settings = self.engine.rates.current_settings();
            let eff_theme = effective_theme(&settings.ui.theme, &settings.ui.last_host_theme);
            inject_boot_html(
                &templates,
                &json!({
                    "view": "handoff",
                    "lang": lang,
                    "theme": settings.ui.theme,
                    "lastHostTheme": settings.ui.last_host_theme
                }),
                eff_theme,
            )
            .replacen("<html ", "<html data-view=\"handoff\" ", 1)
        };

        Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": APP_MIME,
                "text": html,
                "_meta": { "ui": { "prefersBorder": false } }
            }]
        }))
    }
}
