//! JSON settings schema parser.

use std::collections::HashMap;

use serde_json::Value;

use crate::settings::{
    expand_tilde, validate_pref_last_host_theme, validate_pref_theme, BudgetTierSpec,
    BudgetsConfig, ContextConfig, GuardsConfig, ModelRateInput, PricingConfig, RateOverrideRule,
    Settings, TierMatchRule, UiConfig, DEFAULT_COMPACT_THRESHOLD, DEFAULT_CONTEXT_LIMIT,
    DEFAULT_CRITICAL_THRESHOLD, DEFAULT_FX_RATE, DEFAULT_POST_COMPACT_BASE,
    DEFAULT_SUBAGENT_SILENT_TIMEOUT_SEC, DEFAULT_WARN_THRESHOLD,
};

fn val_u64(v: Option<&Value>, default: u64, min: u64) -> u64 {
    let Some(val) = v else { return default };
    let parsed = val
        .as_u64()
        .or_else(|| val.as_i64().filter(|&n| n >= 0).map(|n| n as u64))
        .or_else(|| {
            val.as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0)
                .map(|f| f as u64)
        });
    parsed.filter(|&n| n >= min).unwrap_or(default)
}

fn val_f64(v: Option<&Value>, default: f64, min: f64) -> f64 {
    let Some(val) = v else { return default };
    let parsed = val
        .as_f64()
        .or_else(|| val.as_i64().map(|x| x as f64))
        .or_else(|| val.as_u64().map(|x| x as f64));
    parsed
        .filter(|n| n.is_finite() && *n >= min)
        .unwrap_or(default)
}

fn val_str(v: Option<&Value>) -> String {
    v.and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

fn str_vec_lower(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn resolve_auto_handoff_flag(candidates: [Option<&Value>; 4]) -> Option<bool> {
    candidates
        .into_iter()
        .flatten()
        .next()
        .map(|cand| cand.as_bool().unwrap_or(false))
}

fn parse_rate_fields(
    obj: &serde_json::Map<String, Value>,
    default_limit: u64,
    default_source: &str,
) -> Option<ModelRateInput> {
    let in_p = val_f64(obj.get("input_per_m"), -1.0, 0.0);
    let out_p = val_f64(obj.get("output_per_m"), -1.0, 0.0);
    if in_p < 0.0 || out_p < 0.0 {
        return None;
    }
    let src = val_str(obj.get("source"));
    Some(ModelRateInput {
        input_per_m: in_p,
        cache_read_per_m: val_f64(obj.get("cache_read_per_m"), in_p * 0.1, 0.0),
        cache_write_per_m: val_f64(obj.get("cache_write_per_m"), in_p, 0.0),
        output_per_m: out_p,
        context_limit: val_u64(obj.get("context_limit"), default_limit, 1000),
        source: if src.is_empty() {
            default_source.to_string()
        } else {
            src
        },
        tier_threshold: val_u64(obj.get("tier_threshold"), 0, 0),
        tier_input: val_f64(obj.get("tier_input"), 0.0, 0.0),
        tier_cache_read: val_f64(obj.get("tier_cache_read"), 0.0, 0.0),
        tier_cache_write: val_f64(obj.get("tier_cache_write"), 0.0, 0.0),
        tier_output: val_f64(obj.get("tier_output"), 0.0, 0.0),
    })
}

pub fn parse_settings_value(raw: &Value, source_path: &str, generation: u64) -> Settings {
    let Some(obj) = raw.as_object() else {
        return Settings {
            generation,
            source_path: source_path.to_string(),
            ..Settings::default()
        };
    };

    let ctx_obj = obj.get("context").and_then(Value::as_object);
    let default_limit = val_u64(
        ctx_obj.and_then(|o| o.get("default_limit")),
        DEFAULT_CONTEXT_LIMIT,
        1000,
    );
    let context = ContextConfig {
        default_limit,
        warn_threshold: val_u64(
            ctx_obj.and_then(|o| o.get("warn_threshold")),
            DEFAULT_WARN_THRESHOLD,
            1000,
        ),
        compact_threshold: val_u64(
            ctx_obj.and_then(|o| o.get("compact_threshold")),
            DEFAULT_COMPACT_THRESHOLD,
            1000,
        ),
        critical_threshold: val_u64(
            ctx_obj.and_then(|o| o.get("critical_threshold")),
            DEFAULT_CRITICAL_THRESHOLD,
            1000,
        ),
        est_post_compact_base: val_u64(
            ctx_obj.and_then(|o| o.get("est_post_compact_base")),
            DEFAULT_POST_COMPACT_BASE,
            0,
        ),
        subagent_silent_timeout_sec: val_f64(
            ctx_obj.and_then(|o| o.get("subagent_silent_timeout_sec")),
            DEFAULT_SUBAGENT_SILENT_TIMEOUT_SEC,
            10.0,
        ),
        enable_disk_cache: ctx_obj
            .and_then(|o| o.get("enable_disk_cache"))
            .and_then(Value::as_bool)
            .unwrap_or(true),
        disk_cache_path: expand_tilde(&val_str(ctx_obj.and_then(|o| o.get("disk_cache_path")))),
    };

    let pr_obj = obj.get("pricing").and_then(Value::as_object);
    let fx_configured = pr_obj
        .and_then(|o| o.get("fx_rate"))
        .is_some_and(|v| !v.is_null());
    let fx_rate = if fx_configured {
        val_f64(
            pr_obj.and_then(|o| o.get("fx_rate")),
            DEFAULT_FX_RATE,
            0.0001,
        )
    } else {
        DEFAULT_FX_RATE
    };

    let mut overrides = Vec::new();
    if let Some(arr) = pr_obj
        .and_then(|o| o.get("overrides"))
        .and_then(Value::as_array)
    {
        for item_obj in arr.iter().filter_map(Value::as_object) {
            let Some(r) = parse_rate_fields(item_obj, default_limit, "user-override") else {
                continue;
            };
            let mp = str_vec_lower(item_obj.get("match_prefix"));
            let me = str_vec_lower(item_obj.get("match_exact"));
            let mc = str_vec_lower(item_obj.get("match_contains"));
            if mp.is_empty() && me.is_empty() && mc.is_empty() {
                continue;
            }
            overrides.push(RateOverrideRule {
                match_prefix: mp,
                match_exact: me,
                match_contains: mc,
                input_per_m: r.input_per_m,
                cache_read_per_m: r.cache_read_per_m,
                cache_write_per_m: r.cache_write_per_m,
                output_per_m: r.output_per_m,
                context_limit: r.context_limit,
                source: r.source,
                tier_threshold: r.tier_threshold,
                tier_input: r.tier_input,
                tier_cache_read: r.tier_cache_read,
                tier_cache_write: r.tier_cache_write,
                tier_output: r.tier_output,
            });
        }
    }

    let mut models = HashMap::new();
    if let Some(m_obj) = pr_obj
        .and_then(|o| o.get("models"))
        .and_then(Value::as_object)
    {
        for (k, v) in m_obj {
            let key = k.trim().to_ascii_lowercase();
            let Some(vo) = v.as_object() else { continue };
            if key.is_empty() {
                continue;
            }
            if let Some(r) = parse_rate_fields(vo, default_limit, "user-config") {
                models.insert(key, r);
            }
        }
    }

    let mut short_labels = Vec::new();
    if let Some(arr) = pr_obj
        .and_then(|o| o.get("short_labels"))
        .and_then(Value::as_array)
    {
        for io in arr.iter().filter_map(Value::as_object) {
            let contains = val_str(io.get("contains")).to_ascii_lowercase();
            let label = val_str(io.get("label"));
            if !contains.is_empty() && !label.is_empty() {
                short_labels.push((contains, label));
            }
        }
    }

    let lang = val_str(obj.get("lang").or_else(|| obj.get("locale")));
    let raw_c_code = val_str(pr_obj.and_then(|o| o.get("currency_code")));
    let c_code = if raw_c_code.eq_ignore_ascii_case("auto") {
        String::new()
    } else {
        raw_c_code
    };
    let c_sym = if c_code.is_empty()
        && pr_obj
            .and_then(|o| o.get("currency_code"))
            .and_then(Value::as_str)
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("auto"))
    {
        String::new()
    } else {
        val_str(pr_obj.and_then(|o| o.get("currency_symbol")))
    };
    let pricing = PricingConfig {
        currency_configured: !c_code.is_empty() || !c_sym.is_empty(),
        currency_code: c_code,
        currency_symbol: c_sym,
        fx_rate,
        fx_rate_configured: fx_configured,
        external_fxrate_path: expand_tilde(&val_str(
            pr_obj.and_then(|o| o.get("external_fxrate_path")),
        )),
        external_models_path: expand_tilde(&val_str(
            pr_obj.and_then(|o| o.get("external_models_path")),
        )),
        overrides,
        models,
        short_labels,
    };

    let bud_obj = obj
        .get("budgets")
        .or_else(|| obj.get("compaction"))
        .and_then(Value::as_object);
    let mut profiles = HashMap::new();
    if let Some(p_obj) = bud_obj
        .and_then(|o| o.get("tiers").or_else(|| o.get("profiles")))
        .and_then(Value::as_object)
    {
        for (pid, pval) in p_obj {
            let key = pid.trim();
            let Some(po) = pval.as_object() else { continue };
            if key.is_empty() {
                continue;
            }
            let lbl = val_str(po.get("label"));
            profiles.insert(
                key.to_string(),
                BudgetTierSpec {
                    profile_id: key.to_string(),
                    label: if lbl.is_empty() { key.to_string() } else { lbl },
                    min_ctx: val_u64(po.get("min_ctx"), DEFAULT_WARN_THRESHOLD, 1000),
                    recommend_ctx: val_u64(
                        po.get("recommend_ctx"),
                        DEFAULT_COMPACT_THRESHOLD,
                        1000,
                    ),
                    urgent_ctx: val_u64(po.get("urgent_ctx"), DEFAULT_CRITICAL_THRESHOLD, 1000),
                    min_turns_since_ckpt: val_u64(po.get("min_turns_since_ckpt"), 18, 1) as usize,
                    min_remaining_turns: val_u64(po.get("min_remaining_turns"), 8, 1) as usize,
                },
            );
        }
    }

    let mut profile_rules = Vec::new();
    if let Some(arr) = bud_obj
        .and_then(|o| o.get("rules").or_else(|| o.get("profile_rules")))
        .and_then(Value::as_array)
    {
        for io in arr.iter().filter_map(Value::as_object) {
            let target = val_str(io.get("tier").or_else(|| io.get("profile")));
            if target.is_empty() {
                continue;
            }
            profile_rules.push(TierMatchRule {
                profile: target,
                match_any: str_vec_lower(io.get("match_any")),
                require_all: str_vec_lower(io.get("require_all")),
                exclude_any: str_vec_lower(io.get("exclude_any")),
            });
        }
    }

    let def_prof =
        val_str(bud_obj.and_then(|o| o.get("default_tier").or_else(|| o.get("default_profile"))));
    let budgets = BudgetsConfig {
        default_profile: if def_prof.is_empty() {
            "standard".to_string()
        } else {
            def_prof
        },
        profiles,
        profile_rules,
    };

    let guards_obj = obj
        .get("guards")
        .or_else(|| obj.get("hooks"))
        .and_then(Value::as_object);
    let boot = guards_obj
        .and_then(|o| o.get("boot").or_else(|| o.get("session_start")))
        .cloned()
        .unwrap_or_else(|| Value::Object(Default::default()));
    let exec_gate = guards_obj
        .and_then(|o| o.get("exec_gate").or_else(|| o.get("pre_run_command")))
        .cloned()
        .unwrap_or_else(|| Value::Object(Default::default()));

    let ui_obj = obj.get("ui").and_then(Value::as_object);
    let poll_interval_sec = val_u64(ui_obj.and_then(|o| o.get("poll_interval_sec")), 0, 0).min(300);
    let bg_poll_interval_sec = ui_obj
        .and_then(|o| o.get("bg_poll_interval_sec"))
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
        })
        .map(|v| if v < 0 { -1 } else { v.min(3600) })
        .unwrap_or(0);
    let allow_auto_handoff = resolve_auto_handoff_flag([
        ui_obj.and_then(|o| o.get("allow_auto_handoff")),
        ctx_obj.and_then(|o| o.get("allow_auto_handoff")),
        ctx_obj.and_then(|o| o.get("auto_handoff")),
        obj.get("allow_auto_handoff"),
    ]);
    let theme = ui_obj
        .and_then(|o| o.get("theme"))
        .or_else(|| obj.get("theme"))
        .and_then(Value::as_str)
        .and_then(|raw| validate_pref_theme(raw).ok())
        .unwrap_or("system")
        .to_string();
    let last_host_theme = ui_obj
        .and_then(|o| o.get("last_host_theme"))
        .or_else(|| obj.get("last_host_theme"))
        .and_then(Value::as_str)
        .and_then(|raw| validate_pref_last_host_theme(raw).ok())
        .unwrap_or("dark")
        .to_string();

    Settings {
        generation,
        source_path: source_path.to_string(),
        settings_error: None,
        lang,
        context,
        pricing,
        budgets,
        guards: GuardsConfig { boot, exec_gate },
        ui: UiConfig {
            poll_interval_sec,
            bg_poll_interval_sec,
            allow_auto_handoff,
            theme,
            last_host_theme,
        },
    }
}
