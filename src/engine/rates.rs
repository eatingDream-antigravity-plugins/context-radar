//! Config-driven model pricing, currency FX conversion, and lazy external catalog loader.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use serde_json::Value;

use crate::i18n::{infer_currency_symbol, resolve_active_lang, Lang};
use crate::settings::{
    RateOverrideRule, Settings, SettingsWatcher, DEFAULT_CONTEXT_LIMIT, DEFAULT_FX_RATE,
};

#[derive(Debug, Clone, PartialEq)]
pub struct RateCard {
    pub input_per_m: f64,
    pub cache_read_per_m: f64,
    pub cache_write_per_m: f64,
    pub output_per_m: f64,
    pub context_limit: u64,
    pub source: String,
    pub pricing_known: bool,
    pub tier_threshold: u64,
    pub tier_input: f64,
    pub tier_cache_read: f64,
    pub tier_cache_write: f64,
    pub tier_output: f64,
}

#[derive(Clone, Copy)]
struct BuiltinRow {
    key: &'static str,
    base: [f64; 4], // [input, cache_read, cache_write, output]
    context_limit: u64,
    tier_threshold: u64,
    tier: [f64; 4],
}

impl BuiltinRow {
    const fn flat(key: &'static str, base: [f64; 4], context_limit: u64) -> Self {
        Self {
            key,
            base,
            context_limit,
            tier_threshold: 0,
            tier: [0.0; 4],
        }
    }

    const fn tiered_pack(
        key: &'static str,
        p: ([f64; 4], u64, [f64; 4]),
        context_limit: u64,
    ) -> Self {
        Self::tiered(key, p.0, context_limit, p.1, p.2)
    }

    const fn tiered(
        key: &'static str,
        base: [f64; 4],
        context_limit: u64,
        tier_threshold: u64,
        tier: [f64; 4],
    ) -> Self {
        Self {
            key,
            base,
            context_limit,
            tier_threshold,
            tier,
        }
    }

    fn to_card(self, source: &str, limit_override: Option<u64>) -> RateCard {
        RateCard {
            input_per_m: self.base[0],
            cache_read_per_m: self.base[1],
            cache_write_per_m: self.base[2],
            output_per_m: self.base[3],
            context_limit: limit_override.unwrap_or(self.context_limit),
            source: source.to_string(),
            pricing_known: true,
            tier_threshold: self.tier_threshold,
            tier_input: self.tier[0],
            tier_cache_read: self.tier[1],
            tier_cache_write: self.tier[2],
            tier_output: self.tier[3],
        }
    }
}

const L512: u64 = DEFAULT_CONTEXT_LIMIT;
const L200: u64 = 200_000;
const L128: u64 = 128_000;

const R_GEM4_NEON: ([f64; 4], u64, [f64; 4]) =
    ([2.50, 0.25, 2.50, 15.0], 200_000, [5.0, 0.50, 5.0, 22.5]);
const R_GEM4_CARBON: ([f64; 4], u64, [f64; 4]) =
    ([1.50, 0.15, 1.50, 10.0], 200_000, [3.0, 0.30, 3.0, 15.0]);
const R_GEM4_FLASH: ([f64; 4], u64, [f64; 4]) =
    ([0.50, 0.05, 0.50, 3.0], 200_000, [1.0, 0.10, 1.0, 6.0]);
const R_GEM3_PRO: ([f64; 4], u64, [f64; 4]) =
    ([2.0, 0.20, 2.0, 12.0], 200_000, [4.0, 0.40, 4.0, 18.0]);
const R_GEM3_FLASH: [f64; 4] = [0.50, 0.05, 0.50, 3.0];
const R_GEM3_LITE: [f64; 4] = [0.15, 0.015, 0.15, 0.60];
const R_OPUS_NEW: [f64; 4] = [5.0, 0.50, 6.25, 25.0];
const R_SONNET: [f64; 4] = [3.0, 0.30, 3.75, 15.0];
const R_HAIKU_NEW: [f64; 4] = [1.0, 0.10, 1.25, 5.0];
const R_HAIKU_OLD: [f64; 4] = [0.80, 0.08, 1.00, 4.0];

const BUILTIN_RATES: &[BuiltinRow] = &[
    // Current Antigravity Gemini 4 & Orchestrator families
    BuiltinRow::tiered_pack("gemini-4-neon", R_GEM4_NEON, L512),
    BuiltinRow::tiered_pack("gemini-4-carbon", R_GEM4_CARBON, L512),
    BuiltinRow::tiered_pack("gemini-4-argon", R_GEM4_CARBON, L512),
    BuiltinRow::tiered_pack("gemini-4-hydrogen", R_GEM4_FLASH, L512),
    BuiltinRow::tiered_pack("gemini-4-pro", R_GEM4_NEON, L512),
    BuiltinRow::flat("gemini-4-flash-lite", R_GEM3_LITE, L512),
    BuiltinRow::tiered_pack("gemini-4-flash", R_GEM4_FLASH, L512),
    BuiltinRow::tiered_pack("gemini-pro-orchestrator-neon", R_GEM4_NEON, L512),
    BuiltinRow::tiered_pack("gemini-pro-orchestrator", R_GEM4_CARBON, L512),
    // Gemini 3.x & 2.5 families
    BuiltinRow::tiered_pack("gemini-3.8-pro", R_GEM3_PRO, L512),
    BuiltinRow::flat("gemini-3.8-flash", R_GEM3_FLASH, L512),
    BuiltinRow::tiered_pack("gemini-3.5-pro", R_GEM3_PRO, L512),
    BuiltinRow::flat("gemini-3.5-flash", R_GEM3_FLASH, L512),
    BuiltinRow::tiered_pack("gemini-3.1-pro", R_GEM3_PRO, L512),
    BuiltinRow::flat("gemini-3.1-flash", R_GEM3_FLASH, L512),
    BuiltinRow::tiered_pack("gemini-3-pro", R_GEM3_PRO, L512),
    BuiltinRow::flat("gemini-3-flash-lite", R_GEM3_LITE, L512),
    BuiltinRow::flat("gemini-3-flash", R_GEM3_FLASH, L512),
    BuiltinRow::tiered(
        "gemini-2.5-pro",
        [1.25, 0.125, 1.25, 10.0],
        L512,
        200_000,
        [2.5, 0.25, 2.5, 15.0],
    ),
    BuiltinRow::flat("gemini-2.5-flash-lite", [0.10, 0.01, 0.10, 0.40], L512),
    BuiltinRow::flat("gemini-2.5-flash", [0.30, 0.03, 0.30, 2.50], L512),
    // Anthropic Claude 4 / 4.5 / 4.6 / 5.x / 3.7 / 3.5 families
    BuiltinRow::flat("claude-opus-5-5", R_OPUS_NEW, L512),
    BuiltinRow::flat("claude-opus-5", R_OPUS_NEW, L512),
    BuiltinRow::flat("claude-opus-4-6", R_OPUS_NEW, L512),
    BuiltinRow::flat("claude-opus-4-5", R_OPUS_NEW, L512),
    BuiltinRow::flat("claude-opus-4", [15.0, 1.50, 18.75, 75.0], L200),
    BuiltinRow::flat("claude-sonnet-5-5", R_SONNET, L512),
    BuiltinRow::flat("claude-sonnet-5", R_SONNET, L512),
    BuiltinRow::flat("claude-sonnet-4-6", R_SONNET, L512),
    BuiltinRow::flat("claude-sonnet-4-5", R_SONNET, L512),
    BuiltinRow::flat("claude-sonnet-4", R_SONNET, L200),
    BuiltinRow::flat("claude-3-7-sonnet", R_SONNET, L200),
    BuiltinRow::flat("claude-3-5-sonnet", R_SONNET, L200),
    BuiltinRow::flat("claude-haiku-4-6", R_HAIKU_NEW, L512),
    BuiltinRow::flat("claude-haiku-4-5", R_HAIKU_NEW, L512),
    BuiltinRow::flat("claude-haiku-4", R_HAIKU_OLD, L200),
    BuiltinRow::flat("claude-3-5-haiku", R_HAIKU_OLD, L200),
    // OpenAI GPT-5 / GPT-OSS / GPT-4.1 / o3 / o4 families
    BuiltinRow::flat("gpt-5-pro", [15.0, 1.50, 15.0, 120.0], L512),
    BuiltinRow::flat("gpt-5-mini", [0.25, 0.025, 0.25, 2.0], L512),
    BuiltinRow::flat("gpt-5-nano", [0.05, 0.005, 0.05, 0.40], L512),
    BuiltinRow::flat("gpt-5", [1.25, 0.125, 1.25, 10.0], L512),
    BuiltinRow::flat("gpt-oss", [0.15, 0.03, 0.15, 0.60], L512),
    BuiltinRow::flat("gpt-4.1-mini", [0.40, 0.10, 0.40, 1.60], L512),
    BuiltinRow::flat("gpt-4.1", [2.0, 0.50, 2.0, 8.0], L512),
    BuiltinRow::flat("gpt-4o", [2.50, 1.25, 2.50, 10.0], L128),
    BuiltinRow::flat("o3-pro", [20.0, 5.0, 20.0, 80.0], L200),
    BuiltinRow::flat("o3-mini", [1.10, 0.55, 1.10, 4.40], L200),
    BuiltinRow::flat("o3", [2.0, 0.50, 2.0, 8.0], L200),
    BuiltinRow::flat("o4-mini", [1.10, 0.275, 1.10, 4.40], L200),
    BuiltinRow::flat("o4", [2.0, 0.50, 2.0, 8.0], L200),
];

type BuiltinRates = (HashMap<String, RateCard>, Vec<(String, RateCard)>);

fn builtin_rates_table() -> &'static BuiltinRates {
    static TABLE: OnceLock<BuiltinRates> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut map = HashMap::with_capacity(BUILTIN_RATES.len());
        let mut sorted = Vec::with_capacity(BUILTIN_RATES.len());
        for row in BUILTIN_RATES {
            let card = row.to_card("builtin", None);
            map.insert(row.key.to_string(), card.clone());
            sorted.push((row.key.to_string(), card));
        }
        sorted.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        (map, sorted)
    })
}

fn family_fallback_rate(cands: &[String], default_limit: u64) -> Option<RateCard> {
    for cand in cands {
        let (row, lim) = if cand.starts_with("gemini-4") {
            let r = if cand.contains("hydrogen") || cand.contains("flash") || cand.contains("lite")
            {
                BuiltinRow::tiered("", R_GEM4_FLASH.0, L512, R_GEM4_FLASH.1, R_GEM4_FLASH.2)
            } else if cand.contains("neon") || cand.contains("pro") || cand.contains("ultra") {
                BuiltinRow::tiered("", R_GEM4_NEON.0, L512, R_GEM4_NEON.1, R_GEM4_NEON.2)
            } else {
                BuiltinRow::tiered("", R_GEM4_CARBON.0, L512, R_GEM4_CARBON.1, R_GEM4_CARBON.2)
            };
            (r, Some(default_limit))
        } else if cand.starts_with("gemini-3") {
            let r = if cand.contains("flash") || cand.contains("lite") {
                BuiltinRow::flat("", R_GEM3_FLASH, L512)
            } else {
                BuiltinRow::tiered("", R_GEM3_PRO.0, L512, R_GEM3_PRO.1, R_GEM3_PRO.2)
            };
            (r, Some(default_limit))
        } else if cand.starts_with("claude-") {
            let base = if cand.contains("opus") {
                R_OPUS_NEW
            } else if cand.contains("haiku") {
                R_HAIKU_NEW
            } else {
                R_SONNET
            };
            (BuiltinRow::flat("", base, L512), Some(default_limit))
        } else if cand.starts_with("gpt-5") {
            let base = if cand.contains("nano") {
                [0.05, 0.005, 0.05, 0.40]
            } else if cand.contains("mini") {
                [0.25, 0.025, 0.25, 2.0]
            } else {
                [1.25, 0.125, 1.25, 10.0]
            };
            (BuiltinRow::flat("", base, L512), Some(default_limit))
        } else if cand.starts_with("o3") || cand.starts_with("o4") {
            let base = if cand.contains("mini") {
                [1.10, 0.275, 1.10, 4.40]
            } else {
                [2.0, 0.50, 2.0, 8.0]
            };
            (BuiltinRow::flat("", base, L200), None)
        } else {
            continue;
        };
        return Some(row.to_card("builtin-family", lim));
    }
    None
}

const EFFORT_SUFFIXES: &[&str] = &[
    "-tiered",
    "-xhigh",
    "-high",
    "-medium",
    "-low",
    "-trial",
    "-thinking",
    "-preview",
    "-exp",
    "-latest",
];

fn strip_effort_suffixes(mut s: &str) -> &str {
    loop {
        let mut changed = false;
        for suf in EFFORT_SUFFIXES {
            if let Some(rest) = s.strip_suffix(suf) {
                s = rest;
                changed = true;
                break;
            }
        }
        if !changed {
            return s;
        }
    }
}

fn strip_trailing_paren_tag(s: &str) -> &str {
    let trimmed = s.trim_end();
    if let Some(body) = trimmed.strip_suffix(')') {
        if let Some(open) = body.rfind('(') {
            if !body[open + 1..].contains(')') {
                return body[..open].trim_end();
            }
        }
    }
    s
}

fn strip_gemini_deploy_letter(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    if s.starts_with("gemini-")
        && b.len() > 9
        && b[b.len() - 2] == b'-'
        && b[b.len() - 1].is_ascii_lowercase()
    {
        Some(&s[..b.len() - 2])
    } else {
        None
    }
}

fn collapse_ws_to(s: &str, sep: char) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_ws = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !in_ws {
                out.push(sep);
                in_ws = true;
            }
        } else {
            out.push(ch);
            in_ws = false;
        }
    }
    out
}

fn match_override(rule: &RateOverrideRule, m: &str, combined: &str) -> bool {
    rule.match_exact.iter().any(|ex| m == ex)
        || rule
            .match_prefix
            .iter()
            .any(|pre| m.starts_with(pre.as_str()))
        || rule
            .match_contains
            .iter()
            .any(|sub| combined.contains(sub.as_str()))
}

fn candidate_keys(model: &str, model_display: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    let mut add = |raw: &str| {
        let s = raw.trim().to_ascii_lowercase();
        if s.is_empty() {
            return;
        }
        let mut variants = vec![s.clone()];
        let stripped = strip_trailing_paren_tag(&s).trim().to_string();
        if stripped != s && !stripped.is_empty() {
            variants.push(stripped);
        }
        for i in 0..variants.len() {
            let slug = collapse_ws_to(&variants[i], '-');
            if slug.starts_with("claude-") {
                variants.push(slug.replace('.', "-"));
            }
            variants.push(slug);
        }
        for i in 0..variants.len() {
            let no_eff = strip_effort_suffixes(&variants[i]).to_string();
            if no_eff != variants[i] {
                variants.push(no_eff.clone());
            }
            if let Some(g1) = strip_gemini_deploy_letter(&no_eff) {
                variants.push(g1.to_string());
            }
        }
        for v in variants {
            if !v.is_empty() && seen.insert(v.clone()) {
                out.push(v);
            }
        }
    };

    add(model);
    add(model_display);
    out
}

fn parse_external_model_entry(
    info: &serde_json::Map<String, Value>,
    source: String,
    default_limit: u64,
) -> Option<RateCard> {
    let cost = info.get("cost")?.as_object()?;
    let in_p = cost.get("input").and_then(Value::as_f64).unwrap_or(0.0);
    let out_p = cost.get("output").and_then(Value::as_f64).unwrap_or(0.0);
    if in_p <= 0.0 && out_p <= 0.0 {
        return None;
    }
    let cr_p = cost
        .get("cache_read")
        .and_then(Value::as_f64)
        .unwrap_or(in_p * 0.1);
    let cw_p = cost
        .get("cache_write")
        .and_then(Value::as_f64)
        .unwrap_or(in_p);
    let ctx_limit = info
        .get("limit")
        .and_then(Value::as_object)
        .and_then(|lim| lim.get("context").and_then(Value::as_u64))
        .filter(|&c| c > 0)
        .map_or(default_limit, |c| c.min(default_limit));

    let mut tier_threshold = 0u64;
    let (mut t_in, mut t_cr, mut t_cw, mut t_out) = (0.0, 0.0, 0.0, 0.0);
    if let Some(first) = cost
        .get("tiers")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_object)
    {
        if first
            .get("tier")
            .and_then(Value::as_object)
            .is_some_and(|tm| tm.get("type").and_then(Value::as_str) == Some("context"))
        {
            if let Some(sz) = first["tier"].get("size").and_then(Value::as_u64) {
                tier_threshold = sz;
                t_in = first.get("input").and_then(Value::as_f64).unwrap_or(in_p);
                t_cr = first
                    .get("cache_read")
                    .and_then(Value::as_f64)
                    .unwrap_or(cr_p);
                t_cw = first
                    .get("cache_write")
                    .and_then(Value::as_f64)
                    .unwrap_or(t_in);
                t_out = first.get("output").and_then(Value::as_f64).unwrap_or(out_p);
            }
        }
    }

    Some(RateCard {
        input_per_m: in_p,
        cache_read_per_m: cr_p,
        cache_write_per_m: cw_p,
        output_per_m: out_p,
        context_limit: ctx_limit,
        source,
        pricing_known: true,
        tier_threshold,
        tier_input: t_in,
        tier_cache_read: t_cr,
        tier_cache_write: t_cw,
        tier_output: t_out,
    })
}

pub struct RateTable {
    pub watcher: SettingsWatcher,
    explicit_models_path: Option<String>,
    explicit_fxrate_path: Option<String>,

    ext_models_path: String,
    ext_models_sig: Option<(i128, u64)>,
    ext_models_map: HashMap<String, RateCard>,
    ext_models_sorted: Vec<(String, RateCard)>,

    ext_fx_path: String,
    ext_fx_sig: Option<(i128, u64)>,
    ext_fx_rate: Option<f64>,

    user_models_gen: u64,
    user_models_synced: bool,
    user_models_map: HashMap<String, RateCard>,
    user_models_sorted: Vec<(String, RateCard)>,

    resolve_cache_ver: (u64, Option<(i128, u64)>),
    resolve_cache: HashMap<(String, String), RateCard>,
    last_rate: Option<(String, String, RateCard)>,
    lang_override: Option<Lang>,
}

impl RateTable {
    pub fn new(
        watcher: SettingsWatcher,
        models_path: Option<String>,
        fxrate_path: Option<String>,
    ) -> Self {
        Self {
            watcher,
            explicit_models_path: models_path,
            explicit_fxrate_path: fxrate_path,
            ext_models_path: String::new(),
            ext_models_sig: None,
            ext_models_map: HashMap::new(),
            ext_models_sorted: Vec::new(),
            ext_fx_path: String::new(),
            ext_fx_sig: None,
            ext_fx_rate: None,
            user_models_gen: 0,
            user_models_synced: false,
            user_models_map: HashMap::new(),
            user_models_sorted: Vec::new(),
            resolve_cache_ver: (u64::MAX, None),
            resolve_cache: HashMap::new(),
            last_rate: None,
            lang_override: None,
        }
    }

    pub fn current_settings(&mut self) -> Arc<Settings> {
        self.watcher.current()
    }

    pub fn external_models_loaded(&self) -> bool {
        self.ext_models_sig.is_some()
    }

    pub fn set_lang_override(&mut self, lang: Option<Lang>) {
        self.lang_override = lang;
    }

    pub fn get_lang(&mut self) -> Lang {
        let cfg = self.watcher.current();
        if let Some(explicit) = crate::i18n::parse_lang_tag(&cfg.lang) {
            return explicit;
        }
        self.lang_override
            .unwrap_or_else(|| resolve_active_lang(&cfg.lang))
    }

    pub fn is_currency_explicit(&mut self) -> bool {
        self.watcher.current().pricing.currency_configured
    }

    pub fn get_currency(&mut self) -> (String, String) {
        let cfg = self.watcher.current();
        if cfg.pricing.currency_configured {
            let code = if cfg.pricing.currency_code.is_empty() {
                "USD".to_string()
            } else {
                cfg.pricing.currency_code.clone()
            };
            let sym = if cfg.pricing.currency_symbol.is_empty() {
                infer_currency_symbol(&code).to_string()
            } else {
                cfg.pricing.currency_symbol.clone()
            };
            return (code, sym);
        }
        let (code, sym) = self.get_lang().default_currency();
        (code.to_string(), sym.to_string())
    }

    fn sync_user_models(&mut self, cfg: &Settings) {
        if self.user_models_synced && self.user_models_gen == cfg.generation {
            return;
        }
        let mut map = HashMap::with_capacity(cfg.pricing.models.len());
        let mut sorted = Vec::with_capacity(cfg.pricing.models.len());
        for (k, info) in &cfg.pricing.models {
            let card = RateCard {
                input_per_m: info.input_per_m,
                cache_read_per_m: info.cache_read_per_m,
                cache_write_per_m: info.cache_write_per_m,
                output_per_m: info.output_per_m,
                context_limit: if info.context_limit > 0 {
                    info.context_limit
                } else {
                    cfg.context.default_limit
                },
                source: info.source.clone(),
                pricing_known: info.input_per_m > 0.0 || info.output_per_m > 0.0,
                tier_threshold: info.tier_threshold,
                tier_input: info.tier_input,
                tier_cache_read: info.tier_cache_read,
                tier_cache_write: info.tier_cache_write,
                tier_output: info.tier_output,
            };
            map.insert(k.clone(), card.clone());
            sorted.push((k.clone(), card));
        }
        sorted.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        self.user_models_map = map;
        self.user_models_sorted = sorted;
        self.user_models_gen = cfg.generation;
        self.user_models_synced = true;
        self.resolve_cache.clear();
    }

    pub fn get_fx_rate(&mut self) -> (f64, String) {
        let cfg = self.watcher.current();
        let fx_path = self
            .explicit_fxrate_path
            .clone()
            .unwrap_or_else(|| cfg.pricing.external_fxrate_path.clone());
        if !fx_path.is_empty() {
            if let Ok(meta) = fs::symlink_metadata(&fx_path) {
                if !meta.file_type().is_symlink() && meta.file_type().is_file() {
                    let sig = (
                        (meta.mtime() as i128) * 1_000_000_000 + (meta.mtime_nsec() as i128),
                        meta.size(),
                    );
                    if self.ext_fx_path != fx_path || self.ext_fx_sig != Some(sig) {
                        self.ext_fx_rate = crate::settings::read_regular_file_bounded(
                            Path::new(&fx_path),
                            crate::settings::MAX_CONFIG_BYTES,
                        )
                        .ok()
                        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                        .and_then(|v| v.get("rate").and_then(Value::as_f64))
                        .filter(|&r| r > 0.01 && r < 1000.0);
                        self.ext_fx_path = fx_path;
                        self.ext_fx_sig = Some(sig);
                    }
                    if let Some(rate) = self.ext_fx_rate {
                        return (rate, "external-fx".to_string());
                    }
                }
            }
        }
        if cfg.pricing.fx_rate_configured {
            return (cfg.pricing.fx_rate, "user-config".to_string());
        }
        (DEFAULT_FX_RATE, "default".to_string())
    }

    fn ensure_external_models_loaded(&mut self, cfg: &Settings) {
        let mpath = self
            .explicit_models_path
            .clone()
            .unwrap_or_else(|| cfg.pricing.external_models_path.clone());
        if mpath.is_empty() {
            self.ext_models_map.clear();
            self.ext_models_sorted.clear();
            self.ext_models_sig = None;
            return;
        }
        let Ok(meta) = fs::symlink_metadata(&mpath) else {
            return;
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return;
        }
        let sig = (
            (meta.mtime() as i128) * 1_000_000_000 + (meta.mtime_nsec() as i128),
            meta.size(),
        );
        if self.ext_models_path == mpath && self.ext_models_sig == Some(sig) {
            return;
        }
        let Ok(raw_text) = crate::settings::read_regular_file_bounded(
            Path::new(&mpath),
            crate::settings::MAX_CONFIG_BYTES,
        ) else {
            return;
        };
        let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&raw_text) else {
            return;
        };

        const PREFERRED: &[&str] = &["anthropic", "google", "openai"];
        let mut order: Vec<String> = root
            .keys()
            .filter(|k| !PREFERRED.contains(&k.as_str()))
            .cloned()
            .collect();
        order.sort();
        for p in PREFERRED {
            if root.contains_key(*p) {
                order.push((*p).to_string());
            }
        }

        let mut parsed: HashMap<String, RateCard> = HashMap::new();
        for prov in order {
            let Some(models) = root
                .get(&prov)
                .and_then(Value::as_object)
                .and_then(|p| p.get("models"))
                .and_then(Value::as_object)
            else {
                continue;
            };
            for (mid, minfo) in models {
                if let Some(card) = minfo.as_object().and_then(|mo| {
                    parse_external_model_entry(
                        mo,
                        format!("external:{prov}"),
                        cfg.context.default_limit,
                    )
                }) {
                    parsed.insert(mid.to_ascii_lowercase(), card);
                }
            }
        }

        let mut sorted: Vec<(String, RateCard)> =
            parsed.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        sorted.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));

        self.ext_models_path = mpath;
        self.ext_models_sig = Some(sig);
        self.ext_models_map = parsed;
        self.ext_models_sorted = sorted;
        self.resolve_cache.clear();
    }

    pub fn short_model_label(&mut self, model_disp: &str, model_id: &str) -> String {
        let cfg = self.watcher.current();
        let lang = resolve_active_lang(&cfg.lang);
        let raw = if !model_disp.trim().is_empty() {
            model_disp.trim()
        } else {
            model_id.trim()
        };
        if raw.is_empty() || raw == "unknown" || raw == "未知模型" {
            return if lang.is_zh() { "未知" } else { "Unknown" }.to_string();
        }
        let low = raw.to_ascii_lowercase();
        for (needle, label) in &cfg.pricing.short_labels {
            if low.contains(needle.as_str()) {
                return label.clone();
            }
        }
        let compact = raw
            .replace("(XHigh)", "XH")
            .replace("(High)", "")
            .replace("(Medium)", "M")
            .replace("(Low)", "L");
        let mut compact = collapse_ws_to(&compact, ' ').trim().to_string();
        if compact.chars().count() > 18 {
            for prefix in ["Google ", "Anthropic ", "OpenAI ", "Gemini ", "Claude "] {
                if let Some(rest) = compact.strip_prefix(prefix) {
                    if rest.trim().chars().count() >= 4 {
                        compact = rest.trim().to_string();
                        break;
                    }
                }
            }
        }
        if compact.chars().count() > 18 {
            compact.chars().take(18).collect()
        } else {
            compact
        }
    }

    fn resolve_rate_ref(&mut self, model: &str, model_display: &str) -> &RateCard {
        let cfg = self.watcher.current();
        self.sync_user_models(&cfg);

        let ver = (cfg.generation, self.ext_models_sig);
        if ver != self.resolve_cache_ver {
            self.resolve_cache.clear();
            self.last_rate = None;
            self.resolve_cache_ver = ver;
        }

        let last_hit = self
            .last_rate
            .as_ref()
            .is_some_and(|(m, d, _)| m == model && d == model_display);
        if !last_hit {
            let key = (model.to_string(), model_display.to_string());
            let card = if let Some(hit) = self.resolve_cache.get(&key) {
                hit.clone()
            } else {
                let resolved = self.resolve_uncached(&cfg, model, model_display);
                self.resolve_cache.insert(key, resolved.clone());
                resolved
            };
            self.last_rate = Some((model.to_string(), model_display.to_string(), card));
        }
        &self.last_rate.as_ref().expect("populated above").2
    }

    pub fn resolve_rate(&mut self, model: &str, model_display: &str) -> RateCard {
        self.resolve_rate_ref(model, model_display).clone()
    }

    fn resolve_uncached(&mut self, cfg: &Settings, model: &str, model_display: &str) -> RateCard {
        let m = model.trim().to_ascii_lowercase();
        let d = model_display.trim().to_ascii_lowercase();
        let combined = format!("{m} {d}");

        for rule in &cfg.pricing.overrides {
            if match_override(rule, &m, &combined) {
                return RateCard {
                    input_per_m: rule.input_per_m,
                    cache_read_per_m: rule.cache_read_per_m,
                    cache_write_per_m: rule.cache_write_per_m,
                    output_per_m: rule.output_per_m,
                    context_limit: if rule.context_limit > 0 {
                        rule.context_limit
                    } else {
                        cfg.context.default_limit
                    },
                    source: rule.source.clone(),
                    pricing_known: rule.input_per_m > 0.0 || rule.output_per_m > 0.0,
                    tier_threshold: rule.tier_threshold,
                    tier_input: rule.tier_input,
                    tier_cache_read: rule.tier_cache_read,
                    tier_cache_write: rule.tier_cache_write,
                    tier_output: rule.tier_output,
                };
            }
        }

        let cands = candidate_keys(model, model_display);

        let lookup = |map: &HashMap<String, RateCard>,
                      sorted: &[(String, RateCard)],
                      min_prefix_len: usize|
         -> Option<RateCard> {
            for cand in &cands {
                if let Some(card) = map.get(cand) {
                    return Some(card.clone());
                }
            }
            for cand in &cands {
                for (k, card) in sorted {
                    if k.len() >= min_prefix_len && cand.starts_with(k.as_str()) {
                        return Some(card.clone());
                    }
                }
            }
            None
        };

        if let Some(c) = lookup(&self.user_models_map, &self.user_models_sorted, 1) {
            return c;
        }
        let (b_map, b_sorted) = builtin_rates_table();
        if let Some(c) = lookup(b_map, b_sorted, 1) {
            return c;
        }
        self.ensure_external_models_loaded(cfg);
        if !self.ext_models_map.is_empty() {
            if let Some(c) = lookup(&self.ext_models_map, &self.ext_models_sorted, 6) {
                return c;
            }
        }
        if let Some(family_card) = family_fallback_rate(&cands, cfg.context.default_limit) {
            return family_card;
        }

        RateCard {
            input_per_m: 0.0,
            cache_read_per_m: 0.0,
            cache_write_per_m: 0.0,
            output_per_m: 0.0,
            context_limit: cfg.context.default_limit,
            source: "unknown".to_string(),
            pricing_known: false,
            tier_threshold: 0,
            tier_input: 0.0,
            tier_cache_read: 0.0,
            tier_cache_write: 0.0,
            tier_output: 0.0,
        }
    }

    pub fn calculate_cost_usd(
        &mut self,
        model: &str,
        input_tokens: u64,
        cache_read: u64,
        cache_write: u64,
        output_tokens: u64,
        model_display: &str,
    ) -> f64 {
        let p = self.resolve_rate_ref(model, model_display);
        let total_prompt = input_tokens
            .saturating_add(cache_read)
            .saturating_add(cache_write);
        let (in_p, cr_p, cw_p, out_p) = if p.tier_threshold > 0 && total_prompt > p.tier_threshold {
            (
                p.tier_input,
                p.tier_cache_read,
                p.tier_cache_write,
                p.tier_output,
            )
        } else {
            (
                p.input_per_m,
                p.cache_read_per_m,
                p.cache_write_per_m,
                p.output_per_m,
            )
        };
        ((input_tokens as f64) * in_p
            + (cache_read as f64) * cr_p
            + (cache_write as f64) * cw_p
            + (output_tokens as f64) * out_p)
            / 1_000_000.0
    }
}
