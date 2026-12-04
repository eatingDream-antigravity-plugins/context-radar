//! Strict read-only SQLite step parser (single-pass full + zero-table-scan incremental WAL delta).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rusqlite::{params, CachedStatement, Connection, OpenFlags, OptionalExtension};

use crate::ledger::dir_scan::FileStamp;
use crate::ledger::index_db::{ParsedLedgerState, StepProbeCache};
use crate::ledger::{LiveStepProbe, TurnSample};
use crate::wire::pb_cursor::{
    decode_step_metadata, extract_checkpoint_summary_len, extract_error_summary, extract_gen_model,
    extract_step_start_and_gen_idx, StepMetaDecoded,
};

const TRAJECTORY_TYPE_SIDE_QUESTION: i32 = 22;
const COL_STEP_TYPE: u8 = 0x01;
const COL_STATUS: u8 = 0x02;
const COL_ERROR_DETAILS: u8 = 0x04;
const COL_STEP_PAYLOAD: u8 = 0x08;
const FLAG_SIDE_CHECKED: u8 = 0x40;
const FLAG_CACHE_VALID: u8 = 0x80;

type GenModels = HashMap<i64, (String, String)>;
const MISSING_GEN_METADATA_SCHEMA: &[&str] = &[
    "no such table: gen_metadata",
    "no such column: idx",
    "no such column: data",
];

#[inline]
fn is_active_status(status: i32) -> bool {
    matches!(status, 1 | 2 | 8 | 9 | 11)
}

/// Strictly read-only host DB opener. Never sets immutable so live WAL reads work,
/// and enforces `PRAGMA query_only = ON` so host files can never be mutated.
pub fn open_host_readonly(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_millis(1500))?;
    conn.execute_batch("PRAGMA query_only = ON;")?;
    Ok(conn)
}

#[inline]
fn compute_times(began: f64, first: f64, ended: f64) -> (u64, u64) {
    if began <= 0.0 || ended <= 0.0 || ended < began {
        return (0, 0);
    }
    let total_ms = (((ended - began) * 1000.0).round() as i64).max(1) as u64;
    let ttft_ms = if first > 0.0 && began <= first && first <= ended {
        (((first - began) * 1000.0).round() as i64).max(1) as u64
    } else {
        0
    };
    (ttft_ms, total_ms)
}

pub(crate) fn prepare_optional<'conn>(
    conn: &'conn Connection,
    sql: &str,
    missing_schema: &[&str],
) -> rusqlite::Result<Option<CachedStatement<'conn>>> {
    match conn.prepare_cached(sql) {
        Ok(stmt) => Ok(Some(stmt)),
        Err(err) => {
            let message = match &err {
                rusqlite::Error::SqlInputError { msg, .. } => Some(msg.as_str()),
                rusqlite::Error::SqliteFailure(_, msg) => msg.as_deref(),
                _ => None,
            };
            if message.is_some_and(|msg| missing_schema.contains(&msg)) {
                Ok(None)
            } else {
                Err(err)
            }
        }
    }
}

fn detect_steps_cols(conn: &Connection) -> rusqlite::Result<u8> {
    let mut stmt = conn.prepare_cached("PRAGMA table_info(steps)")?;
    let mut rows = stmt.query([])?;
    let mut mask = 0u8;
    while let Some(row) = rows.next()? {
        if let Ok(name) = row.get_ref(1)?.as_str() {
            match name {
                "step_type" => mask |= COL_STEP_TYPE,
                "status" => mask |= COL_STATUS,
                "error_details" => mask |= COL_ERROR_DETAILS,
                "step_payload" => mask |= COL_STEP_PAYLOAD,
                _ => {}
            }
        }
    }
    Ok(mask)
}

fn build_steps_query(cols_mask: u8, incremental: bool) -> String {
    let has_st = (cols_mask & COL_STEP_TYPE) != 0;
    let has_status = (cols_mask & COL_STATUS) != 0;
    let has_err = (cols_mask & COL_ERROR_DETAILS) != 0;
    let has_pay = (cols_mask & COL_STEP_PAYLOAD) != 0;

    if !has_st {
        return if incremental {
            "SELECT idx, 15, 0, metadata, NULL, NULL FROM steps WHERE idx >= ?1 AND metadata IS NOT NULL ORDER BY idx"
                .to_string()
        } else {
            "SELECT idx, 15, 0, metadata, NULL, NULL FROM steps WHERE metadata IS NOT NULL ORDER BY idx"
                .to_string()
        };
    }

    let status_expr = if has_status { "status" } else { "0" };
    let meta_expr = if has_status {
        "CASE WHEN status IN (1, 2, 8, 9, 11) OR step_type NOT IN (14, 17, 101, 132) THEN metadata END"
    } else {
        "CASE WHEN step_type IN (14, 17, 101, 132) THEN NULL ELSE metadata END"
    };
    let err_expr = if has_status && has_err {
        "CASE WHEN step_type IN (15, 17, 23) AND status = 7 THEN error_details END"
    } else {
        "NULL"
    };
    let pay_expr = if has_status && has_pay {
        "CASE WHEN step_type = 23 AND status = 3 THEN step_payload END"
    } else {
        "NULL"
    };
    let where_clause = if incremental { " WHERE idx >= ?1" } else { "" };
    format!(
        "SELECT idx, step_type, {status_expr}, {meta_expr}, {err_expr}, {pay_expr} FROM steps{where_clause} ORDER BY idx"
    )
}

fn read_gen_models(
    conn: &Connection,
    after: Option<i64>,
    models: &mut GenModels,
    max_gen_idx: &mut i64,
) -> rusqlite::Result<()> {
    let sql = if after.is_some() {
        "SELECT idx, data FROM gen_metadata WHERE idx > ?1 AND data IS NOT NULL ORDER BY idx"
    } else {
        "SELECT idx, data FROM gen_metadata WHERE data IS NOT NULL ORDER BY idx"
    };
    if let Some(mut stmt) = prepare_optional(conn, sql, MISSING_GEN_METADATA_SCHEMA)? {
        let mut rows = stmt.query(rusqlite::params_from_iter(after))?;
        while let Some(row) = rows.next()? {
            let idx: i64 = row.get(0)?;
            *max_gen_idx = (*max_gen_idx).max(idx);
            if let Ok(bytes) = row.get_ref(1)?.as_bytes() {
                let pair = extract_gen_model(bytes);
                if !pair.0.is_empty() || !pair.1.is_empty() {
                    models.insert(idx, pair);
                }
            }
        }
    }
    Ok(())
}

fn lookup_gen_model(conn: &Connection, idx: i64) -> rusqlite::Result<Option<(String, String)>> {
    let Some(mut stmt) = prepare_optional(
        conn,
        "SELECT data FROM gen_metadata WHERE idx = ?1 AND data IS NOT NULL",
        MISSING_GEN_METADATA_SCHEMA,
    )?
    else {
        return Ok(None);
    };
    let mut rows = stmt.query(params![idx])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    Ok(row.get_ref(0)?.as_bytes().ok().map(extract_gen_model))
}

fn read_is_side_question_from_meta(conn: &Connection) -> rusqlite::Result<bool> {
    let Some(mut stmt) = prepare_optional(
        conn,
        "SELECT trajectory_type FROM trajectory_meta LIMIT 1",
        &[
            "no such table: trajectory_meta",
            "no such column: trajectory_type",
        ],
    )?
    else {
        return Ok(false);
    };
    let ttype = stmt
        .query_row([], |r| r.get::<_, Option<i32>>(0))
        .optional()?
        .flatten();
    Ok(ttype == Some(TRAJECTORY_TYPE_SIDE_QUESTION))
}

/// Clear superseded in-flight probes on `/btw` side questions cloned mid-turn from parent.
fn sanitize_side_question_probe(probe: &mut LiveStepProbe, turns: &[TurnSample]) {
    if !probe.is_side_question || probe.live_phase.is_empty() {
        return;
    }
    let latest_turn_step_idx = turns.iter().map(|t| t.step_idx).max().unwrap_or(-1);
    if probe.live_active_step_idx < latest_turn_step_idx {
        probe.live_phase.clear();
        probe.live_started_ts = 0.0;
        probe.live_active_step_idx = -1;
        probe.live_step_waiting = false;
        probe.live_model.clear();
    }
}

fn resolve_model_labels(
    models: &GenModels,
    gen_idx: i64,
    last_known_model: &mut (String, String),
) -> (String, String) {
    let (m_id, m_disp) = match models.get(&gen_idx) {
        Some((a, b)) if !a.is_empty() || !b.is_empty() => {
            *last_known_model = (a.clone(), b.clone());
            (a.clone(), b.clone())
        }
        _ => last_known_model.clone(),
    };
    let model_out = if m_id.is_empty() {
        "unknown".to_string()
    } else {
        m_id.clone()
    };
    let disp_out = if !m_disp.is_empty() {
        m_disp
    } else if !m_id.is_empty() {
        m_id
    } else {
        "未知模型".to_string()
    };
    (model_out, disp_out)
}

#[allow(clippy::too_many_arguments)]
fn apply_decoded_step(
    sidx: i64,
    stype: i32,
    is_recheck: bool,
    has_step_type: bool,
    parsed: StepMetaDecoded,
    model_out: String,
    disp_out: String,
    turns: &mut Vec<TurnSample>,
    first_ts: Option<&mut Vec<f64>>,
    by_resp: &mut HashMap<String, usize>,
    saw_ckpt_boundary: &mut bool,
    saw_turn_start: &mut bool,
) {
    if !parsed.response_id.is_empty() {
        if let Some(&pos) = by_resp.get(&parsed.response_id) {
            let prev_t = &turns[pos];
            let began = if prev_t.timestamp > 0.0 {
                prev_t.timestamp
            } else {
                parsed.began
            };
            let first = match first_ts {
                Some(ft_vec) => {
                    let f = if ft_vec[pos] > 0.0 {
                        ft_vec[pos]
                    } else {
                        parsed.first
                    };
                    ft_vec[pos] = f;
                    f
                }
                None => {
                    if prev_t.ttft_ms > 0 && began > 0.0 {
                        began + (prev_t.ttft_ms as f64) / 1000.0
                    } else {
                        parsed.first
                    }
                }
            };
            let (ttft_ms, total_ms) = compute_times(began, first, parsed.ended);
            turns[pos] = TurnSample {
                turn_index: prev_t.turn_index,
                step_idx: sidx,
                timestamp: began,
                model: model_out,
                model_display: disp_out,
                input_tokens: prev_t.input_tokens.max(parsed.input),
                cache_read: prev_t.cache_read.max(parsed.cache_read),
                cache_write: prev_t.cache_write.max(parsed.cache_write),
                output_tokens: prev_t.output_tokens.max(parsed.output),
                thinking_tokens: prev_t.thinking_tokens.max(parsed.thinking_tokens),
                response_tokens: prev_t.response_tokens.max(parsed.response_tokens),
                ttft_ms: prev_t.ttft_ms.max(ttft_ms),
                total_ms: prev_t.total_ms.max(total_ms),
                response_id: parsed.response_id,
                step_type: stype,
                is_checkpoint: prev_t.is_checkpoint || stype == 23,
                after_turn_start: prev_t.after_turn_start,
                after_checkpoint: prev_t.after_checkpoint,
            };
            if stype == 23 && !is_recheck {
                *saw_ckpt_boundary = true;
            }
            return;
        }
    } else if is_recheck && turns.iter().any(|t| t.step_idx == sidx) {
        return;
    }

    let (ttft_ms, total_ms) = compute_times(parsed.began, parsed.first, parsed.ended);
    let pos = turns.len();
    let resp_id = parsed.response_id;
    turns.push(TurnSample {
        turn_index: pos + 1,
        step_idx: sidx,
        timestamp: parsed.began,
        model: model_out,
        model_display: disp_out,
        input_tokens: parsed.input,
        cache_read: parsed.cache_read,
        cache_write: parsed.cache_write,
        output_tokens: parsed.output,
        thinking_tokens: parsed.thinking_tokens,
        response_tokens: parsed.response_tokens,
        ttft_ms,
        total_ms,
        response_id: resp_id.clone(),
        step_type: stype,
        is_checkpoint: stype == 23,
        after_turn_start: has_step_type.then_some(*saw_turn_start),
        after_checkpoint: *saw_ckpt_boundary,
    });
    if let Some(ft_vec) = first_ts {
        ft_vec.push(parsed.first);
    }
    *saw_ckpt_boundary = stype == 23;
    *saw_turn_start = false;
    if !resp_id.is_empty() {
        by_resp.insert(resp_id, pos);
    }
}

fn build_probe_from_cache(
    conn: &Connection,
    cache: &StepProbeCache,
    latest_completed_turn_step_idx: i64,
    models: &GenModels,
    max_gen_idx: i64,
    is_side_question: bool,
) -> rusqlite::Result<LiveStepProbe> {
    let mut probe = LiveStepProbe {
        is_side_question,
        compact_summary_bytes: cache.compact_summary_bytes,
        ..LiveStepProbe::default()
    };
    if (cache.cols_mask & COL_STEP_TYPE) == 0 || (cache.cols_mask & COL_STATUS) == 0 {
        return Ok(probe);
    }

    let top4 = &cache.active_steps[..cache.active_steps.len().min(4)];
    let chosen = if let Some(ckpt_row) = top4.iter().find(|r| r.1 == 23) {
        probe.live_phase = "compacting".to_string();
        Some(ckpt_row)
    } else if let Some(non_user) = top4.iter().find(|r| r.1 != 14) {
        probe.live_phase = if non_user.1 == 15 { "llm" } else { "tool" }.to_string();
        Some(non_user)
    } else {
        None
    };
    if let Some(&(idx, _stype, status, start_ts, gen_idx_opt)) = chosen {
        probe.live_active_step_idx = idx;
        probe.live_step_waiting = matches!(status, 1 | 8 | 9 | 11);
        probe.live_started_ts = start_ts;
        let resolved_gen_idx = gen_idx_opt.or_else(|| {
            (probe.live_phase == "compacting" && max_gen_idx >= 0).then_some(max_gen_idx)
        });
        if let Some(gidx) = resolved_gen_idx {
            if let Some((m_id, m_disp)) = models.get(&gidx) {
                probe.live_model = if !m_id.is_empty() {
                    m_id.clone()
                } else {
                    m_disp.clone()
                };
            } else if let Some((m_id, m_disp)) = lookup_gen_model(conn, gidx)? {
                probe.live_model = if !m_id.is_empty() { m_id } else { m_disp };
            }
        }
    }

    if let Some((err_idx, status, ref summary)) = cache.latest_err_cand {
        if status == 7 && err_idx >= latest_completed_turn_step_idx {
            probe.live_error = if summary.is_empty() {
                "A step failed.".to_string()
            } else {
                summary.clone()
            };
            probe.live_error_step_idx = err_idx;
        }
    }

    Ok(probe)
}

#[allow(clippy::too_many_arguments)]
fn update_probe_cache_row(
    cache: &mut StepProbeCache,
    sidx: i64,
    stype: i32,
    status: i32,
    meta_bytes: Option<&[u8]>,
    err_bytes: Option<&[u8]>,
    pay_bytes: Option<&[u8]>,
) {
    let has_status = (cache.cols_mask & COL_STATUS) != 0;
    if !has_status {
        return;
    }
    if is_active_status(status) {
        let (start_ts, gen_idx) = meta_bytes
            .map(extract_step_start_and_gen_idx)
            .unwrap_or((0.0, None));
        cache
            .active_steps
            .push((sidx, stype, status, start_ts, gen_idx));
    }
    if matches!(stype, 15 | 17 | 23) && cache.latest_err_cand.as_ref().is_none_or(|b| sidx >= b.0) {
        let summary = if status == 7 {
            err_bytes.map(extract_error_summary).unwrap_or_default()
        } else {
            String::new()
        };
        cache.latest_err_cand = Some((sidx, status, summary));
    }
    if stype == 23 && status == 3 {
        if let Some(pb) = pay_bytes {
            cache.compact_summary_bytes = extract_checkpoint_summary_len(pb);
        }
    }
}

/// Incrementally updates `prev` in place with zero full-table scans.
/// Returns `Ok(true)` if updated, `Ok(false)` if a full rescan is required, or `Err(e)`
/// while leaving `prev` completely untouched.
pub(crate) fn parse_db_incremental(
    conn: &Connection,
    prev: &mut ParsedLedgerState,
    stamp: &FileStamp,
) -> rusqlite::Result<bool> {
    if (prev.probe_cache.cols_mask & FLAG_CACHE_VALID) == 0 {
        return Ok(false);
    }
    let cols_mask = prev.probe_cache.cols_mask;
    let has_st = prev.has_step_type;
    let cur_max_step_legacy = if has_st {
        None
    } else {
        let m = conn
            .prepare_cached("SELECT MAX(idx) FROM steps")?
            .query_row([], |r| r.get::<_, Option<i64>>(0))?
            .unwrap_or(-1);
        if m < prev.max_step_idx {
            return Ok(false);
        }
        Some(m)
    };

    let mut new_models: Vec<(i64, (String, String))> = Vec::new();
    let mut new_max_gen = prev.max_gen_idx;
    {
        let mut tmp_models = GenModels::new();
        read_gen_models(
            conn,
            Some(prev.max_gen_idx),
            &mut tmp_models,
            &mut new_max_gen,
        )?;
        new_models.extend(tmp_models);
    }

    let has_status = (cols_mask & COL_STATUS) != 0;
    let has_err = (cols_mask & COL_ERROR_DETAILS) != 0;
    let start_idx = prev.max_step_idx.saturating_sub(4).max(0);

    // Clone tiny probe cache before reading so any SQLite error leaves `prev` untouched.
    let mut next_probe_cache = StepProbeCache {
        cols_mask,
        active_steps: Vec::with_capacity(prev.probe_cache.active_steps.len().max(4)),
        latest_err_cand: prev.probe_cache.latest_err_cand.clone(),
        compact_summary_bytes: prev.probe_cache.compact_summary_bytes,
    };

    // Re-check any previously active steps below `start_idx` via O(log N) PK lookup.
    if has_st && has_status {
        let old_active_below: Vec<i64> = prev
            .probe_cache
            .active_steps
            .iter()
            .filter(|r| r.0 < start_idx)
            .map(|r| r.0)
            .collect();
        if !old_active_below.is_empty() {
            let pk_sql = if has_err {
                "SELECT step_type, status, metadata, error_details FROM steps WHERE idx = ?1"
            } else {
                "SELECT step_type, status, metadata, NULL FROM steps WHERE idx = ?1"
            };
            let mut pk_stmt = conn.prepare_cached(pk_sql)?;
            for old_idx in old_active_below {
                let mut rows = pk_stmt.query(params![old_idx])?;
                if let Some(row) = rows.next()? {
                    let stype = row.get::<_, Option<i32>>(0)?.unwrap_or(0);
                    let status = row.get::<_, Option<i32>>(1)?.unwrap_or(0);
                    let meta = row.get_ref(2).ok().and_then(|v| v.as_bytes().ok());
                    if !is_active_status(status) || meta.and_then(decode_step_metadata).is_some() {
                        return Ok(false);
                    }
                    let err_b = row.get_ref(3).ok().and_then(|v| v.as_bytes().ok());
                    update_probe_cache_row(
                        &mut next_probe_cache,
                        old_idx,
                        stype,
                        status,
                        meta,
                        err_b,
                        None,
                    );
                } else {
                    return Ok(false);
                }
            }
        }
    }

    let sql = build_steps_query(cols_mask, true);
    let mut stmt = conn.prepare_cached(&sql)?;

    // Collect all delta rows from SQLite BEFORE mutating `prev`, so any SQLite error leaves `prev`
    // intact while allowing zero-clone in-place `Arc::make_mut` on `prev.turns`.
    let mut delta_rows: Vec<(i64, i32, Option<StepMetaDecoded>)> = Vec::with_capacity(8);
    let mut seen_max_step: i64 = -1;
    {
        let mut rows = stmt.query(params![start_idx])?;
        while let Some(row) = rows.next()? {
            let sidx = row.get::<_, i64>(0)?;
            let stype = row.get::<_, Option<i32>>(1)?.unwrap_or(0);
            let status = row.get::<_, Option<i32>>(2)?.unwrap_or(0);
            if sidx > seen_max_step {
                seen_max_step = sidx;
            }
            let meta_bytes = row.get_ref(3).ok().and_then(|v| v.as_bytes().ok());
            let err_bytes = row.get_ref(4).ok().and_then(|v| v.as_bytes().ok());
            let pay_bytes = row.get_ref(5).ok().and_then(|v| v.as_bytes().ok());
            update_probe_cache_row(
                &mut next_probe_cache,
                sidx,
                stype,
                status,
                meta_bytes,
                err_bytes,
                pay_bytes,
            );
            if has_st && matches!(stype, 17 | 132) {
                continue;
            }
            let parsed = if has_st && (stype == 14 || stype == 101) {
                None
            } else {
                meta_bytes.and_then(decode_step_metadata)
            };
            if sidx <= prev.max_step_idx {
                if let Some(existing) = prev.turns.iter().find(|t| t.step_idx == sidx) {
                    let rewritten = match &parsed {
                        None => true,
                        Some(p) => {
                            let empty_resp_changed = existing.response_id.is_empty()
                                && (p.input != existing.input_tokens
                                    || p.cache_read != existing.cache_read
                                    || p.cache_write != existing.cache_write
                                    || p.output != existing.output_tokens
                                    || p.thinking_tokens != existing.thinking_tokens
                                    || p.response_tokens != existing.response_tokens
                                    || compute_times(p.began, p.first, p.ended)
                                        != (existing.ttft_ms, existing.total_ms));
                            existing.step_type != stype
                                || existing.response_id != p.response_id
                                || empty_resp_changed
                                || p.input < existing.input_tokens
                                || p.cache_read < existing.cache_read
                                || p.cache_write < existing.cache_write
                                || p.output < existing.output_tokens
                        }
                    };
                    if rewritten {
                        return Ok(false);
                    }
                } else if let Some(ref p) = parsed {
                    if p.response_id.is_empty() || !prev.by_resp.contains_key(&p.response_id) {
                        return Ok(false);
                    }
                }
            }
            if let Some(ref p) = parsed {
                if !p.response_id.is_empty() {
                    if let Some(&pos) = prev.by_resp.get(&p.response_id) {
                        if prev.turns[pos].ttft_ms == 0 && p.first == 0.0 && p.ended > 0.0 {
                            return Ok(false);
                        }
                    }
                }
                let gidx = p.gen_idx;
                if !prev.models.contains_key(&gidx)
                    && gidx <= new_max_gen
                    && !new_models.iter().any(|(k, _)| *k == gidx)
                {
                    if let Some(pair) = lookup_gen_model(conn, gidx)? {
                        if !pair.0.is_empty() || !pair.1.is_empty() {
                            new_models.push((gidx, pair));
                        }
                    }
                }
            }
            delta_rows.push((sidx, stype, parsed));
        }
    }

    if has_st && seen_max_step < prev.max_step_idx {
        return Ok(false);
    }
    let new_max_step = seen_max_step
        .max(cur_max_step_legacy.unwrap_or(-1))
        .max(prev.max_step_idx);

    next_probe_cache
        .active_steps
        .sort_unstable_by_key(|a| std::cmp::Reverse(a.0));

    let is_side = if (cols_mask & FLAG_SIDE_CHECKED) != 0 {
        prev.live_probe.is_side_question
    } else {
        next_probe_cache.cols_mask |= FLAG_SIDE_CHECKED;
        prev.live_probe.is_side_question || read_is_side_question_from_meta(conn)?
    };
    let mut probe_models = if new_models.is_empty() {
        None
    } else {
        let mut m = prev.models.clone();
        for (k, v) in &new_models {
            m.insert(*k, v.clone());
        }
        Some(m)
    };
    let max_turn_step_after = delta_rows
        .iter()
        .filter(|(_, _, p)| p.is_some())
        .map(|(sidx, _, _)| *sidx)
        .chain(prev.turns.iter().map(|t| t.step_idx))
        .max()
        .unwrap_or(-1);
    let mut live_probe = build_probe_from_cache(
        conn,
        &next_probe_cache,
        max_turn_step_after,
        probe_models.as_ref().unwrap_or(&prev.models),
        new_max_gen,
        is_side,
    )?;

    // All fallible SQLite reads succeeded! Now apply mutations cleanly in place (0 Vec clone!).
    if let Some(m) = probe_models.take() {
        prev.models = m;
    }
    prev.max_gen_idx = new_max_gen;
    let prev_max_step = prev.max_step_idx;
    let turns_mut = Arc::make_mut(&mut prev.turns);
    for (sidx, stype, parsed) in delta_rows {
        let is_recheck = sidx <= prev_max_step;
        if has_st && (stype == 14 || stype == 101) {
            if !is_recheck {
                prev.saw_turn_start = true;
            }
            continue;
        }
        let Some(parsed) = parsed else {
            if !is_recheck && has_st && stype == 23 {
                prev.saw_ckpt_boundary = true;
            }
            continue;
        };
        let (model_out, disp_out) = if is_recheck && !prev.models.contains_key(&parsed.gen_idx) {
            if let Some(existing) = turns_mut.iter().find(|t| t.step_idx == sidx) {
                (existing.model.clone(), existing.model_display.clone())
            } else {
                resolve_model_labels(&prev.models, parsed.gen_idx, &mut prev.last_known_model)
            }
        } else {
            resolve_model_labels(&prev.models, parsed.gen_idx, &mut prev.last_known_model)
        };
        apply_decoded_step(
            sidx,
            stype,
            is_recheck,
            has_st,
            parsed,
            model_out,
            disp_out,
            turns_mut,
            None,
            &mut prev.by_resp,
            &mut prev.saw_ckpt_boundary,
            &mut prev.saw_turn_start,
        );
    }

    sanitize_side_question_probe(&mut live_probe, &prev.turns);
    prev.dev = stamp.dev;
    prev.ino = stamp.ino;
    prev.sig = stamp.sig.clone();
    prev.max_step_idx = new_max_step;
    prev.live_probe = live_probe;
    prev.probe_cache = next_probe_cache;
    Ok(true)
}

pub(crate) fn parse_db_full(
    conn: &Connection,
    stamp: &FileStamp,
) -> rusqlite::Result<ParsedLedgerState> {
    let mut models = GenModels::new();
    let mut max_gen_idx = -1;
    read_gen_models(conn, None, &mut models, &mut max_gen_idx)?;

    let cols_mask = detect_steps_cols(conn)?;
    let has_step_type = (cols_mask & COL_STEP_TYPE) != 0;
    let sql = build_steps_query(cols_mask, false);
    let mut stmt = conn.prepare_cached(&sql)?;

    let mut turns: Vec<TurnSample> = Vec::new();
    let mut first_ts_by_turn: Vec<f64> = Vec::new();
    let mut by_resp: HashMap<String, usize> = HashMap::new();
    let mut last_known_model = (String::new(), String::new());
    let mut saw_ckpt_boundary = false;
    let mut saw_turn_start = false;
    let mut max_step_idx: i64 = -1;
    let mut probe_cache = StepProbeCache {
        cols_mask: cols_mask | FLAG_SIDE_CHECKED | FLAG_CACHE_VALID,
        active_steps: Vec::new(),
        latest_err_cand: None,
        compact_summary_bytes: 0,
    };

    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let sidx = row.get::<_, i64>(0)?;
        if sidx > max_step_idx {
            max_step_idx = sidx;
        }
        let stype = row.get::<_, Option<i32>>(1)?.unwrap_or(0);
        let status = row.get::<_, Option<i32>>(2)?.unwrap_or(0);
        let meta_bytes = row.get_ref(3).ok().and_then(|v| v.as_bytes().ok());
        let err_bytes = row.get_ref(4).ok().and_then(|v| v.as_bytes().ok());
        let pay_bytes = row.get_ref(5).ok().and_then(|v| v.as_bytes().ok());

        update_probe_cache_row(
            &mut probe_cache,
            sidx,
            stype,
            status,
            meta_bytes,
            err_bytes,
            pay_bytes,
        );

        if has_step_type && matches!(stype, 17 | 132) {
            continue;
        }
        if has_step_type && (stype == 14 || stype == 101) {
            saw_turn_start = true;
            continue;
        }
        let parsed = meta_bytes.and_then(decode_step_metadata);
        let Some(parsed) = parsed else {
            if has_step_type && stype == 23 {
                saw_ckpt_boundary = true;
            }
            continue;
        };
        let (model_out, disp_out) =
            resolve_model_labels(&models, parsed.gen_idx, &mut last_known_model);
        apply_decoded_step(
            sidx,
            stype,
            false,
            has_step_type,
            parsed,
            model_out,
            disp_out,
            &mut turns,
            Some(&mut first_ts_by_turn),
            &mut by_resp,
            &mut saw_ckpt_boundary,
            &mut saw_turn_start,
        );
    }

    if !has_step_type {
        let exact_max = conn
            .prepare_cached("SELECT MAX(idx) FROM steps")?
            .query_row([], |r| r.get::<_, Option<i64>>(0))?;
        max_step_idx = max_step_idx.max(exact_max.unwrap_or(-1));
    }

    probe_cache.active_steps.reverse();
    let is_side = read_is_side_question_from_meta(conn)?;
    let latest_turn_step_idx = turns.iter().map(|t| t.step_idx).max().unwrap_or(-1);
    let mut live_probe = build_probe_from_cache(
        conn,
        &probe_cache,
        latest_turn_step_idx,
        &models,
        max_gen_idx,
        is_side,
    )?;
    sanitize_side_question_probe(&mut live_probe, &turns);

    Ok(ParsedLedgerState {
        dev: stamp.dev,
        ino: stamp.ino,
        sig: stamp.sig.clone(),
        has_step_type,
        models,
        max_gen_idx,
        max_step_idx,
        last_known_model,
        saw_ckpt_boundary,
        saw_turn_start,
        by_resp,
        turns: Arc::new(turns),
        live_probe,
        probe_cache,
    })
}
