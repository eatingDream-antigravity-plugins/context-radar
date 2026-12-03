//! Pure, acyclic model-family predicates, KV-cache TTL constants, and model x effort budget tiers.

use std::collections::HashMap;

use crate::i18n::{resolve_active_lang, Lang};
pub use crate::settings::{BudgetTierSpec, TierMatchRule};
use crate::settings::{Settings, DEFAULT_CRITICAL_THRESHOLD};

/// Empirical Gemini 4 flagship implicit KV cache TTL (3 minutes, anchored to prefill start `prev.began`).
pub const GEMINI_4_CACHE_TTL_SEC: f64 = 180.0;
/// Empirical Gemini 4 standard/fast implicit KV cache TTL (4 minutes, anchored to prefill start `prev.began`).
pub const GEMINI_4_NEON_CACHE_TTL_SEC: f64 = 240.0;
/// Default implicit/explicit KV cache TTL for non-Gemini-4 models (5 minutes).
pub const DEFAULT_CACHE_TTL_SEC: f64 = 300.0;

#[inline]
pub fn is_gemini_4_model(model: &str, model_display: &str) -> bool {
    let m = model.trim().to_ascii_lowercase();
    let d = model_display.trim().to_ascii_lowercase();
    m.starts_with("gemini-4")
        || m.contains("/gemini-4")
        || d.contains("gemini 4")
        || d.contains("gemini-4")
}

#[inline]
pub fn is_gemini_4_carbon(model: &str, model_display: &str) -> bool {
    let m = model.trim().to_ascii_lowercase();
    let d = model_display.trim().to_ascii_lowercase();
    m.starts_with("gemini-4-carbon")
        || m.contains("/gemini-4-carbon")
        || (is_gemini_4_model(model, model_display)
            && (m.contains("carbon") || d.contains("carbon")))
}

#[inline]
pub fn is_gemini_4_carbon_or_argon(model: &str, model_display: &str) -> bool {
    if is_gemini_4_carbon(model, model_display) {
        return true;
    }
    let m = model.trim().to_ascii_lowercase();
    let d = model_display.trim().to_ascii_lowercase();
    m.starts_with("gemini-4-argon")
        || m.contains("/gemini-4-argon")
        || (is_gemini_4_model(model, model_display) && (m.contains("argon") || d.contains("argon")))
}

#[inline]
pub fn model_cache_ttl_sec(model: &str, model_display: &str) -> f64 {
    if is_gemini_4_carbon_or_argon(model, model_display) {
        GEMINI_4_CACHE_TTL_SEC
    } else if is_gemini_4_model(model, model_display) {
        GEMINI_4_NEON_CACHE_TTL_SEC
    } else {
        DEFAULT_CACHE_TTL_SEC
    }
}

/// Effective critical threshold aligning UI red status, alert copy, and `urgent` gate 1:1.
#[inline]
pub fn effective_critical_threshold(prof: &BudgetTierSpec, settings: &Settings) -> u64 {
    if settings.context.critical_threshold != DEFAULT_CRITICAL_THRESHOLD {
        settings.context.critical_threshold
    } else {
        prof.urgent_ctx
    }
}

fn has_delim_token(raw: &str, tokens: &[&str], allow_paren: bool) -> bool {
    let is_left =
        |c: char| c.is_whitespace() || matches!(c, '_' | '-' | '/') || (allow_paren && c == '(');
    let is_right =
        |c: char| c.is_whitespace() || matches!(c, '_' | '-' | '/') || (allow_paren && c == ')');
    for &tok in tokens {
        let mut start = 0usize;
        while let Some(rel) = raw[start..].find(tok) {
            let pos = start + rel;
            let end = pos + tok.len();
            let ok_l = pos == 0 || raw[..pos].chars().next_back().is_some_and(is_left);
            let ok_r = end == raw.len() || raw[end..].chars().next().is_some_and(is_right);
            if ok_l && ok_r {
                return true;
            }
            start = pos + 1;
        }
    }
    false
}

struct BuiltinTierRow {
    id: &'static str,
    zh: &'static str,
    en: &'static str,
    min_ctx: u64,
    recommend_ctx: u64,
    urgent_ctx: u64,
    min_turns_since_ckpt: usize,
    min_remaining_turns: usize,
}

impl BuiltinTierRow {
    fn to_spec(&self, zh: bool) -> BudgetTierSpec {
        BudgetTierSpec {
            profile_id: self.id.to_string(),
            label: if zh { self.zh } else { self.en }.to_string(),
            min_ctx: self.min_ctx,
            recommend_ctx: self.recommend_ctx,
            urgent_ctx: self.urgent_ctx,
            min_turns_since_ckpt: self.min_turns_since_ckpt,
            min_remaining_turns: self.min_remaining_turns,
        }
    }
}

const BUILTIN_TIER_ROWS: &[BuiltinTierRow] = &[
    BuiltinTierRow {
        id: "carbon_heavy",
        zh: "旗舰 · 重度",
        en: "Flagship · Heavy",
        min_ctx: 250_000,
        recommend_ctx: 300_000,
        urgent_ctx: 390_000,
        min_turns_since_ckpt: 15,
        min_remaining_turns: 7,
    },
    BuiltinTierRow {
        id: "high_reasoning",
        zh: "深度推理",
        en: "Deep reasoning",
        min_ctx: 270_000,
        recommend_ctx: 330_000,
        urgent_ctx: 415_000,
        min_turns_since_ckpt: 15,
        min_remaining_turns: 7,
    },
    BuiltinTierRow {
        id: "flagship",
        zh: "旗舰",
        en: "Flagship",
        min_ctx: 310_000,
        recommend_ctx: 370_000,
        urgent_ctx: 440_000,
        min_turns_since_ckpt: 18,
        min_remaining_turns: 8,
    },
    BuiltinTierRow {
        id: "standard",
        zh: "均衡",
        en: "Balanced",
        min_ctx: 300_000,
        recommend_ctx: 360_000,
        urgent_ctx: 430_000,
        min_turns_since_ckpt: 18,
        min_remaining_turns: 8,
    },
    BuiltinTierRow {
        id: "claude_tier",
        zh: "Claude（写缓存按 1.25 倍计费）",
        en: "Claude (cache writes ×1.25)",
        min_ctx: 300_000,
        recommend_ctx: 360_000,
        urgent_ctx: 440_000,
        min_turns_since_ckpt: 22,
        min_remaining_turns: 10,
    },
    BuiltinTierRow {
        id: "fast_reasoning",
        zh: "快速 · 推理",
        en: "Fast · Reasoning",
        min_ctx: 320_000,
        recommend_ctx: 380_000,
        urgent_ctx: 445_000,
        min_turns_since_ckpt: 20,
        min_remaining_turns: 10,
    },
    BuiltinTierRow {
        id: "fast",
        zh: "快速 · 省钱",
        en: "Fast · Low cost",
        min_ctx: 340_000,
        recommend_ctx: 400_000,
        urgent_ctx: 460_000,
        min_turns_since_ckpt: 25,
        min_remaining_turns: 12,
    },
];

fn lookup_tier(id: &str, zh: bool, settings: &Settings) -> Option<BudgetTierSpec> {
    if let Some(ov) = settings.budgets.profiles.get(id) {
        return Some(ov.clone());
    }
    BUILTIN_TIER_ROWS
        .iter()
        .find(|r| r.id == id)
        .map(|r| r.to_spec(zh))
}

pub fn builtin_tiers_for_lang(lang: Lang) -> HashMap<String, BudgetTierSpec> {
    let zh = lang.is_zh();
    BUILTIN_TIER_ROWS
        .iter()
        .map(|r| (r.id.to_string(), r.to_spec(zh)))
        .collect()
}

pub fn builtin_tiers() -> HashMap<String, BudgetTierSpec> {
    builtin_tiers_for_lang(resolve_active_lang(""))
}

fn rule_matches(rule: &TierMatchRule, raw: &str) -> bool {
    if rule
        .exclude_any
        .iter()
        .any(|tok| raw.contains(tok.as_str()))
    {
        return false;
    }
    if !rule.require_all.is_empty()
        && !rule
            .require_all
            .iter()
            .all(|tok| raw.contains(tok.as_str()))
    {
        return false;
    }
    if !rule.match_any.is_empty() && !rule.match_any.iter().any(|tok| raw.contains(tok.as_str())) {
        return false;
    }
    !rule.match_any.is_empty() || !rule.require_all.is_empty()
}

pub fn resolve_budget_tier(
    model: &str,
    model_display: &str,
    settings: &Settings,
) -> BudgetTierSpec {
    let zh = resolve_active_lang(&settings.lang).is_zh();
    let raw = format!("{} {}", model.trim(), model_display.trim())
        .trim()
        .to_ascii_lowercase();

    for rule in &settings.budgets.profile_rules {
        if rule_matches(rule, &raw) {
            if let Some(spec) = lookup_tier(&rule.profile, zh, settings) {
                return spec;
            }
        }
    }

    let is_xhigh = has_delim_token(&raw, &["xhigh", "o3"], true);
    let key = if raw.contains("claude") || raw.contains("opus") || raw.contains("sonnet") {
        "claude_tier"
    } else if has_delim_token(
        &raw,
        &["flash", "mini", "haiku", "lite", "hydrogen", "nano"],
        false,
    ) {
        if is_xhigh {
            "fast_reasoning"
        } else {
            "fast"
        }
    } else if has_delim_token(&raw, &["carbon", "argon"], true) {
        "carbon_heavy"
    } else if is_xhigh {
        "high_reasoning"
    } else if has_delim_token(&raw, &["neon"], true)
        || (has_delim_token(&raw, &["pro"], false)
            && !(raw.contains("medium") || raw.contains("low")))
    {
        "flagship"
    } else {
        settings.budgets.default_profile.as_str()
    };

    lookup_tier(key, zh, settings)
        .or_else(|| lookup_tier("standard", zh, settings))
        .expect("builtin standard tier exists")
}
