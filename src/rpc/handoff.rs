//! UI action & relay handoff RPC handlers (`claim_grant`, `set_prefs`, `record_relay/compact`, `commit_handoff`).

use serde_json::{json, Map, Value};

use crate::engine::budget::evaluate_handoff_gate;
use crate::engine::grants::{
    is_acp_proxy_active, paths_overlap, sanitize_scratch_note_path_in_root_for_lang,
    workspaces_overlap, ClaimOutcome, MAX_PRESERVE_POINTS_BYTES, MAX_RESUME_TASK_BYTES,
};
use crate::engine::pruner::distill_slice_with_lang;
use crate::i18n::parse_lang_tag;
use crate::rpc::handlers::{bool_arg, str_arg, str_arg_or, u64_arg};
use crate::rpc::protocol::McpDaemon;
use crate::rpc::swr::build_ui_settings_view;
use crate::settings::{
    update_settings_file_atomic, validate_pref_currency, validate_pref_lang,
    validate_pref_last_host_theme, validate_pref_theme, SettingsPatch,
};

fn claim_outcome_response(outcome: ClaimOutcome) -> Value {
    let text = if outcome.claimed {
        "ok".to_string()
    } else {
        outcome
            .reason
            .clone()
            .unwrap_or_else(|| "denied".to_string())
    };
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": outcome,
        "isError": false
    })
}

fn grant_storage_error(zh: bool) -> Value {
    let text = if zh {
        "授权存储写入失败，请重试。"
    } else {
        "Could not update grant storage. Retry the request."
    };
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": { "reason": "storage_error" },
        "isError": true
    })
}

fn pref_err(code: &str, msg: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": msg }],
        "structuredContent": { "mode": "prefs", "error": code },
        "isError": true
    })
}

impl McpDaemon {
    pub(crate) fn claim_with_live_check(
        &mut self,
        grant_id: &str,
        hint_cid: &str,
        hint_ws: &str,
        claim_mode: &str,
    ) -> Value {
        let is_auto = matches!(
            claim_mode,
            "auto_handoff" | "auto_compact" | "acp_auto_compact"
        );
        let is_manual = matches!(claim_mode, "manual" | "manual_handoff" | "manual_compact");
        if !is_auto && !is_manual {
            return claim_outcome_response(ClaimOutcome::denied("invalid_claim_mode"));
        }

        let grant_rec = self.grants.find_grant(grant_id);
        let cid = if !hint_cid.is_empty() {
            hint_cid.to_string()
        } else {
            grant_rec
                .as_ref()
                .map(|g| g.conversation_id.clone())
                .unwrap_or_default()
        };

        let daemon_ws = self.engine.effective_daemon_workspace();
        if let Some(dws) = daemon_ws.as_deref() {
            if !hint_ws.is_empty() && !paths_overlap(dws, hint_ws) {
                return claim_outcome_response(ClaimOutcome::denied("workspace_mismatch"));
            }
            if !hint_ws.is_empty() {
                if let Some(ref g) = grant_rec {
                    let has_grant_ws = !g.workspace.is_empty() || !g.workspaces.is_empty();
                    if has_grant_ws && !workspaces_overlap(&g.workspace, &g.workspaces, hint_ws) {
                        return claim_outcome_response(ClaimOutcome::denied("workspace_mismatch"));
                    }
                }
            }
        }
        let expected_ws = daemon_ws
            .as_deref()
            .or_else(|| (!hint_ws.is_empty()).then_some(hint_ws));
        let expected_cid = (!hint_cid.is_empty()).then_some(hint_cid);

        let (cur_turns, cur_ckpts) = if !cid.is_empty() {
            match self.engine.try_get_turn_and_checkpoint_counts(&cid) {
                Ok((t, c)) => (Some(t), Some(c)),
                Err(_) => {
                    return claim_outcome_response(ClaimOutcome::denied("telemetry_read_error"));
                }
            }
        } else {
            (None, None)
        };
        let running_subs = if !cid.is_empty() {
            match self.engine.try_get_running_subagent_count(&cid, None) {
                Ok(n) => n,
                Err(_) => {
                    return claim_outcome_response(ClaimOutcome::denied("telemetry_read_error"));
                }
            }
        } else {
            0
        };
        let outcome = self.grants.claim_grant_scoped(
            grant_id,
            expected_cid,
            expected_ws,
            cur_turns,
            cur_ckpts,
            Some(running_subs),
            is_auto,
        );
        claim_outcome_response(outcome)
    }

    pub(crate) fn handle_ui_action(&mut self, act: &str, args: &Map<String, Value>) -> Value {
        let lang = self.engine.rates.get_lang();
        let zh = lang.is_zh();
        match act {
            "set_prefs" => self.handle_set_prefs(args, zh),
            "record_relay" => {
                let res = self.grants.record_relay(
                    &str_arg(args, "grant_id"),
                    &str_arg(args, "handoff_conversation_id"),
                );
                let txt = if res.ok {
                    "ok".to_string()
                } else {
                    res.reason.clone().unwrap_or_else(|| "error".to_string())
                };
                let is_input_err = !res.ok
                    && res
                        .reason
                        .as_deref()
                        .is_some_and(|r| r.starts_with("invalid_"));
                json!({
                    "content": [{ "type": "text", "text": txt }],
                    "structuredContent": res,
                    "isError": is_input_err
                })
            }
            "record_compact" => {
                let res = self.grants.record_compact(
                    &str_arg(args, "grant_id"),
                    &str_arg_or(args, "status", "sent"),
                );
                let txt = res
                    .reason
                    .clone()
                    .unwrap_or_else(|| if res.ok { "ok" } else { "error" }.to_string());
                let is_input_err = !res.ok
                    && res
                        .reason
                        .as_deref()
                        .is_some_and(|r| r.starts_with("invalid_"));
                json!({
                    "content": [{ "type": "text", "text": txt }],
                    "structuredContent": res,
                    "isError": is_input_err
                })
            }
            "dismiss_grant" => {
                let res = self.grants.dismiss_grant(&str_arg(args, "grant_id"));
                let txt = if res.ok {
                    "ok".to_string()
                } else {
                    res.reason.clone().unwrap_or_else(|| "error".to_string())
                };
                json!({
                    "content": [{ "type": "text", "text": txt }],
                    "structuredContent": res,
                    "isError": false
                })
            }
            "claim_grant" => self.claim_with_live_check(
                &str_arg(args, "grant_id"),
                &str_arg(args, "conversation_id"),
                &str_arg(args, "workspace"),
                &str_arg_or(args, "claim_mode", "manual"),
            ),
            "distill_slice" => {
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
                let start_step = args.get("start_step").and_then(Value::as_i64);
                let end_step = args.get("end_step").and_then(Value::as_i64);
                let root = self.engine.ledger.data_root.clone();
                let res = distill_slice_with_lang(
                    &root,
                    &cid,
                    &turns,
                    "distill",
                    start_step,
                    end_step,
                    true,
                    8,
                    &mut self.engine.ledger.journal_cache,
                    lang,
                );
                let is_err = !res.found || res.error.is_some();
                let txt = if is_err {
                    res.error.clone().unwrap_or_else(|| {
                        if zh {
                            "提炼失败"
                        } else {
                            "Distillation failed"
                        }
                        .into()
                    })
                } else {
                    res.saved_note_path.clone().unwrap_or_default()
                };
                json!({
                    "content": [{ "type": "text", "text": txt }],
                    "structuredContent": res,
                    "isError": is_err
                })
            }
            "create_handoff" => {
                let mut synth = args.clone();
                let cid_arg = str_arg(args, "conversation_id");
                if str_arg(args, "preserve_points").is_empty() {
                    let target = self.engine.resolve_session_fast(&cid_arg, None);
                    let title = target
                        .as_ref()
                        .map(|t| t.title.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(if zh {
                            "当前会话"
                        } else {
                            "current session"
                        });
                    let default_pts = if zh {
                        format!("保留会话「{title}」当前进展、已修改文件、验证结果与约束")
                    } else {
                        format!("Preserve progress, modified files, verification state, and constraints from '{title}'")
                    };
                    synth.insert("preserve_points".into(), Value::String(default_pts));
                }
                if !synth.contains_key("auto_fire") {
                    synth.insert("auto_fire".into(), Value::Bool(false));
                }
                let kind = str_arg_or(&synth, "kind", "handoff");
                self.prepare_commit_handoff(&synth, &kind)
            }
            _ => json!({
                "content": [{ "type": "text", "text": if zh { format!("未知 UI 操作：{act}") } else { format!("Unknown UI action: {act}") } }],
                "isError": true
            }),
        }
    }

    fn handle_set_prefs(&mut self, args: &Map<String, Value>, zh: bool) -> Value {
        let allow = args.get("allow_auto_handoff").and_then(Value::as_bool);
        let lang_pref = match args.get("lang").and_then(Value::as_str) {
            Some(raw) => match validate_pref_lang(raw) {
                Ok(None) => Some("auto".to_string()),
                Ok(Some(norm)) => Some(norm.to_string()),
                Err(msg) => return pref_err("invalid_lang", msg),
            },
            None => None,
        };
        let currency_code = match args.get("currency_code").and_then(Value::as_str) {
            Some(raw) => match validate_pref_currency(raw) {
                Ok(None) => Some("auto".to_string()),
                Ok(Some(norm)) => Some(norm.to_string()),
                Err(msg) => return pref_err("invalid_currency_code", msg),
            },
            None => None,
        };
        let fx_rate = args
            .get("fx_rate")
            .and_then(|v| v.as_f64().or_else(|| v.as_i64().map(|n| n as f64)));
        let poll_interval_sec = args.get("poll_interval_sec").and_then(Value::as_u64);
        let bg_poll_interval_sec = args.get("bg_poll_interval_sec").and_then(Value::as_i64);
        let compact_threshold = args.get("compact_threshold").and_then(Value::as_u64);
        let theme = match args.get("theme").and_then(Value::as_str) {
            Some(raw) => match validate_pref_theme(raw) {
                Ok(norm) => Some(norm.to_string()),
                Err(msg) => return pref_err("invalid_theme", msg),
            },
            None => None,
        };
        let last_host_theme = match args.get("last_host_theme").and_then(Value::as_str) {
            Some(raw) => match validate_pref_last_host_theme(raw) {
                Ok(norm) => Some(norm.to_string()),
                Err(msg) => return pref_err("invalid_last_host_theme", msg),
            },
            None => None,
        };

        if (allow.is_some() || lang_pref.is_some())
            && self
                .grants
                .update_settings_with_lang(allow, lang_pref.as_deref())
                .is_err()
        {
            return grant_storage_error(zh);
        }

        let patch = SettingsPatch {
            lang: lang_pref,
            currency_code,
            fx_rate,
            poll_interval_sec,
            bg_poll_interval_sec,
            allow_auto_handoff: allow,
            compact_threshold,
            theme,
            last_host_theme,
        };
        let has_patch = patch.lang.is_some()
            || patch.currency_code.is_some()
            || patch.fx_rate.is_some()
            || patch.poll_interval_sec.is_some()
            || patch.bg_poll_interval_sec.is_some()
            || patch.allow_auto_handoff.is_some()
            || patch.compact_threshold.is_some()
            || patch.theme.is_some()
            || patch.last_host_theme.is_some();

        if has_patch {
            if let Some(target_path) = self.engine.rates.watcher.target_path() {
                if let Err(err) = update_settings_file_atomic(&target_path, &patch) {
                    let err_msg = if err == "invalid_json" {
                        if zh {
                            "配置文件有误，暂时沿用上次的有效设置。".to_string()
                        } else {
                            "settings.json has an error. Using your last good settings.".to_string()
                        }
                    } else if zh {
                        format!("保存失败：{err}")
                    } else {
                        format!("Couldn't save: {err}")
                    };
                    return pref_err(&err, err_msg);
                }
            }
        }

        let (updated, ui_settings, settings_path, settings_error) =
            build_ui_settings_view(&mut self.engine, &mut self.grants);
        self.engine
            .rates
            .set_lang_override(parse_lang_tag(&updated.lang));
        let zh = self.engine.rates.get_lang().is_zh();
        let msg = if zh {
            format!(
                "设置已保存。自动接续：{}。",
                if updated.allow_auto_handoff {
                    "已开启"
                } else {
                    "已关闭"
                }
            )
        } else {
            format!(
                "Settings saved. Auto handoff: {}.",
                if updated.allow_auto_handoff {
                    "on"
                } else {
                    "off"
                }
            )
        };
        json!({
            "content": [{ "type": "text", "text": msg }],
            "structuredContent": {
                "mode": "prefs",
                "settings": updated,
                "ui_settings": ui_settings,
                "settings_path": settings_path,
                "settings_error": settings_error
            },
            "isError": false
        })
    }

    pub(crate) fn prepare_commit_handoff(
        &mut self,
        args: &Map<String, Value>,
        kind: &str,
    ) -> Value {
        let lang = self.engine.rates.get_lang();
        let zh = lang.is_zh();
        if kind != "handoff" && kind != "compact" {
            return json!({
                "content": [{ "type": "text", "text": if zh { "无效的 kind 参数（仅支持 handoff 或 compact）。" } else { "Invalid kind; expected 'handoff' or 'compact'." } }],
                "isError": true
            });
        }
        let preserve = str_arg(args, "preserve_points");
        if preserve.is_empty() {
            return json!({
                "content": [{ "type": "text", "text": if zh { "请至少写一条要保留的内容。" } else { "Add at least one thing to keep." } }],
                "isError": true
            });
        }
        if preserve.len() > MAX_PRESERVE_POINTS_BYTES {
            return json!({
                "content": [{ "type": "text", "text": if zh { "preserve_points 过长（上限 8192 字节）。" } else { "preserve_points exceeds 8192-byte maximum." } }],
                "isError": true
            });
        }
        let resume_task = str_arg(args, "resume_task");
        if resume_task.len() > MAX_RESUME_TASK_BYTES {
            return json!({
                "content": [{ "type": "text", "text": if zh { "resume_task 过长（上限 4096 字节）。" } else { "resume_task exceeds 4096-byte maximum." } }],
                "isError": true
            });
        }

        let auto_fire = bool_arg(args, "auto_fire", true);
        let acp_env_active = is_acp_proxy_active();
        let acp_strict_error = acp_env_active && kind == "compact" && auto_fire;

        let cid_arg = str_arg(args, "conversation_id");
        let target = self.engine.resolve_session_fast(&cid_arg, None);
        let resolved_cid = target
            .as_ref()
            .map(|t| t.id.as_str())
            .filter(|s| !s.is_empty());

        let raw_scratch = str_arg(args, "scratch_note_path");
        let scratch_path = match sanitize_scratch_note_path_in_root_for_lang(
            &raw_scratch,
            &self.engine.ledger.data_root,
            resolved_cid,
            lang,
        ) {
            Ok(p) => p,
            Err(err) => {
                return json!({ "content": [{ "type": "text", "text": err }], "isError": true });
            }
        };

        if cid_arg.is_empty() && target.as_ref().is_none_or(|t| !t.is_subagent) {
            let concurrent_mains = self.engine.ambiguous_running_mains_in_scope(None);
            if concurrent_mains.len() >= 2 {
                let joined = concurrent_mains.join(", ");
                let reason = if zh {
                    format!("检测到同一工作区有多个主会话同时运行（{joined}）；请显式传入 conversation_id 以免签发到错误窗口。")
                } else {
                    format!("Multiple main sessions are concurrently running in this workspace ({joined}); pass conversation_id explicitly to avoid targeting the wrong chat.")
                };
                return json!({
                    "content": [{ "type": "text", "text": reason }],
                    "structuredContent": {
                        "mode": "handoff_blocked", "kind": kind, "blocked": true,
                        "conversation_id": "", "current_context_tokens": 0,
                        "running_subagent_count": 0, "reasons": [reason],
                    },
                    "isError": acp_strict_error
                });
            }
        }

        let rem_turns = u64_arg(args, "estimated_remaining_turns", 12) as usize;
        let gate = evaluate_handoff_gate(target.as_ref(), rem_turns, &mut self.engine.rates);
        if !gate.allowed {
            let msg_txt = if zh {
                format!(
                    "暂不能接续：\n- {}\n请先继续当前会话，或先把要点存进笔记文件。",
                    gate.reasons.join("\n- ")
                )
            } else {
                format!("Can't hand off yet:\n- {}\nKeep going, or save key points to a notes file first.", gate.reasons.join("\n- "))
            };
            return json!({
                "content": [{ "type": "text", "text": msg_txt }],
                "structuredContent": {
                    "mode": "handoff_blocked", "kind": kind, "blocked": true,
                    "conversation_id": target.as_ref().map_or("", |t| t.id.as_str()),
                    "workspace": target.as_ref().map_or("", |t| t.workspace.as_str()),
                    "current_context_tokens": target.as_ref().map_or(0, |t| t.latest_context_tokens),
                    "running_subagent_count": target.as_ref().map_or(0, |t| t.running_subagent_count),
                    "reasons": gate.reasons, "profile": gate.profile
                },
                "isError": acp_strict_error
            });
        }

        let Ok(settings) = self.grants.try_get_settings() else {
            return grant_storage_error(zh);
        };
        let allow_auto = self
            .engine
            .rates
            .current_settings()
            .ui
            .allow_auto_handoff
            .unwrap_or(settings.allow_auto_handoff);
        if acp_strict_error && !allow_auto {
            let reason = if zh {
                "「自动接续」已关闭，暂不自动执行 /compact。"
            } else {
                "Auto handoff is turned off; skipping automatic /compact."
            };
            return json!({
                "content": [{ "type": "text", "text": reason }],
                "structuredContent": {
                    "mode": "handoff_blocked", "kind": kind, "blocked": true,
                    "allow_auto_handoff": false,
                    "conversation_id": target.as_ref().map_or("", |t| t.id.as_str()),
                    "workspace": target.as_ref().map_or("", |t| t.workspace.as_str()),
                    "current_context_tokens": target.as_ref().map_or(0, |t| t.latest_context_tokens),
                    "running_subagent_count": target.as_ref().map_or(0, |t| t.running_subagent_count),
                    "reasons": [reason],
                },
                "isError": true
            });
        }

        let cid = target.as_ref().map(|t| t.id.clone()).unwrap_or_default();
        let workspace = target
            .as_ref()
            .map(|t| t.workspace.clone())
            .unwrap_or_default();
        let workspaces = target
            .as_ref()
            .map(|t| t.workspaces.clone())
            .unwrap_or_default();
        let title = target.as_ref().map(|t| t.title.clone()).unwrap_or_default();
        let turns_count = target.as_ref().map_or(0, |t| t.turns);
        let ckpt_count = target.as_ref().map_or(0, |t| t.checkpoint_count);
        let running_subs = target.as_ref().map_or(0, |t| t.running_subagent_count);

        let Ok(grant) = self.grants.create_grant_scoped(
            &preserve,
            &resume_task,
            auto_fire,
            &cid,
            &workspace,
            &workspaces,
            turns_count,
            ckpt_count,
            kind,
            &scratch_path,
            &title,
            lang,
        ) else {
            return grant_storage_error(zh);
        };
        let acp_proxy_active = grant.acp_proxy_active;
        let card = json!({
            "mode": "handoff_card", "kind": kind, "blocked": false, "lang": lang.as_str(),
            "conversation_id": cid, "workspace": grant.workspace, "title": title,
            "grant_id": grant.grant_id, "auto_fire": grant.auto_fire,
            "allow_auto_handoff": allow_auto, "acp_proxy_active": acp_proxy_active,
            "running_subagent_count": running_subs, "preserve_points": grant.preserve_points,
            "resume_task": grant.resume_task, "scratch_note_path": grant.scratch_note_path,
            "compact_command": grant.compact_command, "handoff_prompt": grant.handoff_prompt,
            "handoff_conversation_id": "", "compact_status": ""
        });
        let guide = if zh {
            let auto_line = if kind == "compact"
                && acp_proxy_active
                && allow_auto
                && grant.auto_fire
            {
                "检测到 ACP 自动压缩代理已开启：请直接结束本轮回复，代理会自动原地执行下方 `/compact` 指令并继续（运行中的子代理不受影响）。"
            } else if allow_auto && grant.auto_fire {
                "自动接续已开启：面板处于可见状态时会自动继续（运行中的子代理不受影响）；在命令行环境中可使用 `context-radar-mcp acp-proxy` / `acp-run`，或直接复制下方 `/compact` 指令。"
            } else {
                "自动接续未开启：保留当前会话窗口，可在面板中点击执行/复制 `/compact`，或手动开新会话。"
            };
            format!(
                "检查通过，已生成接续。\n- `/compact` 指令：`{}`\n- 执行说明：{auto_line}",
                grant.compact_command
            )
        } else {
            let auto_line = if kind == "compact"
                && acp_proxy_active
                && allow_auto
                && grant.auto_fire
            {
                "ACP auto-compact proxy is active: end this turn cleanly now so the proxy can run `/compact` in-place and resume (active subagents continue unaffected)."
            } else if allow_auto && grant.auto_fire {
                "Auto handoff is on: an open visible panel will dispatch it automatically (active subagents continue unaffected); in headless CLI use `context-radar-mcp acp-proxy` / `acp-run`, or copy the `/compact` command below."
            } else {
                "Auto handoff is off for this request: the current window stays open; run or copy `/compact`, or click 'New chat' in the panel when ready."
            };
            format!("Checks passed. Handoff created.\n- Ready `/compact` command: `{}`\n- Status: {auto_line}", grant.compact_command)
        };
        json!({
            "content": [{ "type": "text", "text": guide }],
            "structuredContent": card,
            "isError": false
        })
    }
}
