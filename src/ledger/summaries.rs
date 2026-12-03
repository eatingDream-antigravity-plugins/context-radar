//! Read-only summary & annotation index (`conversation_summaries.db` + `annotations/*.pbtxt`).

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::Arc;

use chrono::{DateTime, Datelike, Utc};
use rusqlite::types::ValueRef;
use serde_json::Value;

use crate::ledger::dir_scan::{meta_mtime_ns, stat_db_stamp};
use crate::ledger::index_db::DbVersionSig;
use crate::ledger::step_parse::{open_host_readonly, prepare_optional};
use crate::ledger::{is_safe_id, parse_iso_ts_secs, SummaryRecord};
use crate::settings::normalize_workspace_uri;

fn extract_ann_title(raw: &[u8]) -> String {
    let needle = b"title:";
    let mut pos = 0usize;
    while pos + needle.len() < raw.len() {
        let Some(rel) = raw[pos..].windows(needle.len()).position(|w| w == needle) else {
            break;
        };
        let mut i = pos + rel + needle.len();
        pos = i;
        while i < raw.len() && raw[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= raw.len() || raw[i] != b'"' {
            continue;
        }
        i += 1;
        let start = i;
        while i < raw.len() {
            if raw[i] == b'\\' && i + 1 < raw.len() && raw[i + 1] != b'\n' {
                i += 2;
            } else if raw[i] == b'\n' {
                break;
            } else if raw[i] == b'"' {
                return String::from_utf8_lossy(&raw[start..i]).trim().to_string();
            } else {
                i += 1;
            }
        }
    }
    String::new()
}

pub fn extract_workspaces(raw_uris: &str) -> (String, Vec<String>) {
    let trimmed = raw_uris.trim();
    if trimmed.is_empty() {
        return (String::new(), Vec::new());
    }
    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(trimmed) {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for item in items {
            let s = item
                .as_str()
                .map(normalize_workspace_uri)
                .unwrap_or_default();
            if !s.is_empty() && seen.insert(s.clone()) {
                out.push(s);
            }
        }
        let primary = out.first().cloned().unwrap_or_default();
        return (primary, out);
    }
    let single = normalize_workspace_uri(trimmed);
    if single.is_empty() {
        (String::new(), Vec::new())
    } else {
        (single.clone(), vec![single])
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack.len() >= needle.len()
        && haystack.windows(needle.len()).any(|w| w == needle)
}

#[derive(Debug, Clone)]
struct AnnFileEntry {
    mtime_ns: i128,
    size: u64,
    archived: bool,
    pinned: bool,
    title: String,
}

#[derive(Debug, Default)]
pub(crate) struct AnnotationIndex {
    dir_mtime_ns: i128,
    file_cache: HashMap<String, AnnFileEntry>,
    pub(crate) archived: HashSet<String>,
    pub(crate) pinned: HashSet<String>,
    pub(crate) titles: HashMap<String, String>,
    pub(crate) version: u64,
}

impl AnnotationIndex {
    pub(crate) fn refresh(&mut self, ann_dir: &Path) -> u64 {
        let Ok(dir_meta) = fs::metadata(ann_dir) else {
            if self.dir_mtime_ns != -1 || !self.file_cache.is_empty() {
                self.dir_mtime_ns = -1;
                self.file_cache.clear();
                self.archived.clear();
                self.pinned.clear();
                self.titles.clear();
                self.version += 1;
            }
            return self.version;
        };
        let dir_mtime = meta_mtime_ns(&dir_meta);
        let mut changed = false;
        let mut seen = HashSet::new();

        if let Ok(entries) = fs::read_dir(ann_dir) {
            let mut buf = [0u8; 4096];
            for entry in entries.flatten() {
                let fname = entry.file_name();
                let Some(name) = fname.to_str() else { continue };
                let Some(cid) = name.strip_suffix(".pbtxt") else {
                    continue;
                };
                if !is_safe_id(cid) {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                    continue;
                };
                if !meta.file_type().is_file() {
                    continue;
                }
                seen.insert(cid.to_string());
                let mtime_ns = meta_mtime_ns(&meta);
                let size = meta.size();
                if let Some(prev) = self.file_cache.get(cid) {
                    if prev.mtime_ns == mtime_ns && prev.size == size {
                        continue;
                    }
                }
                changed = true;
                if let Ok(mut fh) = File::open(entry.path()) {
                    let n = fh.read(&mut buf).unwrap_or(0);
                    let raw = &buf[..n];
                    let archived = contains_bytes(raw, b"archived:true")
                        || contains_bytes(raw, b"archived: true");
                    let pinned =
                        contains_bytes(raw, b"pinned:true") || contains_bytes(raw, b"pinned: true");
                    let title = extract_ann_title(raw);
                    self.file_cache.insert(
                        cid.to_string(),
                        AnnFileEntry {
                            mtime_ns,
                            size,
                            archived,
                            pinned,
                            title,
                        },
                    );
                }
            }
        }

        if seen.len() != self.file_cache.len() {
            self.file_cache.retain(|k, _| seen.contains(k));
            changed = true;
        }

        if changed || dir_mtime != self.dir_mtime_ns {
            self.archived.clear();
            self.pinned.clear();
            self.titles.clear();
            for (cid, entry) in &self.file_cache {
                if entry.archived {
                    self.archived.insert(cid.clone());
                }
                if entry.pinned {
                    self.pinned.insert(cid.clone());
                }
                if !entry.title.is_empty() {
                    self.titles.insert(cid.clone(), entry.title.clone());
                }
            }
            self.dir_mtime_ns = dir_mtime;
            self.version += 1;
        }
        self.version
    }
}

#[derive(Debug, Clone)]
struct RawSummaryTuple {
    title: String,
    preview: String,
    workspace: String,
    workspaces: Vec<String>,
    status: String,
    agent_name: String,
    parent_conversation_id: String,
    nesting_depth: i64,
    not_fully_idle: bool,
    killed: bool,
    last_modified_time: String,
    last_modified_bits: u64,
    last_user_input_step_index: i64,
    is_side_question: bool,
}

#[derive(Debug, Default)]
struct FtsMeta {
    title: String,
    workspace: String,
    archived: bool,
    last_modified_time: String,
}

fn format_numeric_epoch_iso(raw: i64) -> String {
    if raw <= 0 {
        return String::new();
    }
    let (secs, nanos) = if raw >= 100_000_000_000_000_000 {
        (raw / 1_000_000_000, (raw % 1_000_000_000) as u32)
    } else if raw >= 100_000_000_000_000 {
        (raw / 1_000_000, ((raw % 1_000_000) * 1_000) as u32)
    } else if raw >= 100_000_000_000 {
        (raw / 1_000, ((raw % 1_000) * 1_000_000) as u32)
    } else if raw >= 946_684_800 {
        (raw, 0)
    } else {
        return String::new();
    };
    DateTime::<Utc>::from_timestamp(secs, nanos)
        .filter(|dt| dt.year() >= 2000)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_default()
}

fn decode_fts_modified_time(val: ValueRef<'_>) -> String {
    match val {
        ValueRef::Integer(n) => format_numeric_epoch_iso(n),
        ValueRef::Real(f) if f.is_finite() && f > 0.0 => format_numeric_epoch_iso(f.round() as i64),
        ValueRef::Text(b) => {
            let s = String::from_utf8_lossy(b).trim().to_string();
            if let Ok(n) = s.parse::<i64>() {
                format_numeric_epoch_iso(n)
            } else {
                s
            }
        }
        _ => String::new(),
    }
}

fn decode_fts_bool(val: ValueRef<'_>) -> bool {
    match val {
        ValueRef::Integer(n) => n != 0,
        ValueRef::Real(f) => f != 0.0,
        ValueRef::Text(b) => matches!(String::from_utf8_lossy(b).trim(), "1" | "true" | "TRUE"),
        _ => false,
    }
}

#[derive(Debug, Default)]
pub(crate) struct SummaryIndex {
    last_stamp: Option<(u64, u64, DbVersionSig)>,
    raw_rows: HashMap<String, RawSummaryTuple>,
    fts_archived: HashSet<String>,
    last_merged_key: Option<((u64, u64, DbVersionSig), u64)>,
    pub(crate) merged: Arc<HashMap<String, SummaryRecord>>,
    pub(crate) version: u64,
}

impl SummaryIndex {
    /// Read one complete summary snapshot. Skips `AnnotationIndex::refresh` when `ann_dirty` is
    /// false and `summaries_dirty` is false with a warm cache hit.
    pub(crate) fn try_read(
        &mut self,
        summaries_db: &Path,
        ann_dir: &Path,
        annotations: &mut AnnotationIndex,
        ann_dirty: bool,
        summaries_dirty: bool,
    ) -> rusqlite::Result<Arc<HashMap<String, SummaryRecord>>> {
        if !ann_dirty && !summaries_dirty && self.last_merged_key.is_some() {
            return Ok(Arc::clone(&self.merged));
        }

        let Some(stamp) = stat_db_stamp(summaries_db) else {
            self.last_stamp = None;
            self.last_merged_key = None;
            if !self.merged.is_empty() {
                self.raw_rows.clear();
                self.fts_archived.clear();
                self.merged = Arc::new(HashMap::new());
                self.version += 1;
            }
            return Ok(Arc::clone(&self.merged));
        };
        let db_key = (stamp.dev, stamp.ino, stamp.sig.clone());
        let ann_ver = if ann_dirty || self.last_merged_key.is_none() {
            annotations.refresh(ann_dir)
        } else {
            annotations.version
        };

        if self.last_stamp.as_ref() == Some(&db_key)
            && self
                .last_merged_key
                .as_ref()
                .is_some_and(|(k, av)| k == &db_key && *av == ann_ver)
        {
            return Ok(Arc::clone(&self.merged));
        }

        if self.last_stamp.as_ref() != Some(&db_key) {
            let (raw_rows, fts_archived) = load_raw_summaries(summaries_db)?;
            self.raw_rows = raw_rows;
            self.fts_archived = fts_archived;
            self.last_stamp = Some(db_key.clone());
        }

        let mut merged = HashMap::with_capacity(self.raw_rows.len());
        for (cid, r) in &self.raw_rows {
            let title = annotations
                .titles
                .get(cid)
                .filter(|t| !t.is_empty())
                .cloned()
                .unwrap_or_else(|| r.title.clone());
            let archived = annotations.archived.contains(cid) || self.fts_archived.contains(cid);
            let pinned = annotations.pinned.contains(cid);
            merged.insert(
                cid.clone(),
                SummaryRecord {
                    conversation_id: cid.clone(),
                    title,
                    preview: r.preview.clone(),
                    workspace: r.workspace.clone(),
                    workspaces: r.workspaces.clone(),
                    status: r.status.clone(),
                    agent_name: r.agent_name.clone(),
                    parent_conversation_id: r.parent_conversation_id.clone(),
                    nesting_depth: r.nesting_depth,
                    not_fully_idle: r.not_fully_idle,
                    killed: r.killed,
                    last_modified_time: r.last_modified_time.clone(),
                    last_modified_bits: r.last_modified_bits,
                    last_user_input_step_index: r.last_user_input_step_index,
                    archived,
                    pinned,
                    is_side_question: r.is_side_question,
                },
            );
        }

        self.merged = Arc::new(merged);
        self.last_merged_key = Some((db_key, ann_ver));
        self.version += 1;
        Ok(Arc::clone(&self.merged))
    }
}

fn load_raw_summaries(
    summaries_db: &Path,
) -> rusqlite::Result<(HashMap<String, RawSummaryTuple>, HashSet<String>)> {
    let mut conn = open_host_readonly(summaries_db)?;
    let tx = conn.transaction()?;

    let mut parents: HashMap<String, String> = HashMap::new();
    if let Some(mut stmt) = prepare_optional(
        &tx,
        "SELECT conversation_id, parent_id FROM conversation_parents",
        &[
            "no such table: conversation_parents",
            "no such column: conversation_id",
            "no such column: parent_id",
        ],
    )? {
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            if let (Some(c), Some(p)) = (
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
            ) {
                if !c.is_empty() && !p.is_empty() {
                    parents.insert(c, p);
                }
            }
        }
    }

    let mut fts_archived: HashSet<String> = HashSet::new();
    if let Some(mut stmt) = prepare_optional(
        &tx,
        "SELECT DISTINCT conversation_id FROM conversations_fts WHERE archived = 1",
        &[
            "no such table: conversations_fts",
            "no such column: conversation_id",
            "no such column: archived",
        ],
    )? {
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            if let Some(cid) = row.get::<_, Option<String>>(0)? {
                if !cid.is_empty() {
                    fts_archived.insert(cid);
                }
            }
        }
    }

    let mut fts_meta: HashMap<String, FtsMeta> = HashMap::new();
    if let Some(mut stmt) = prepare_optional(
        &tx,
        "SELECT conversation_id, title, workspace, archived, last_modified_time
         FROM conversations_fts WHERE chunk_index = -1",
        &[
            "no such table: conversations_fts",
            "no such column: conversation_id",
            "no such column: chunk_index",
            "no such column: title",
            "no such column: workspace",
            "no such column: archived",
            "no such column: last_modified_time",
        ],
    )? {
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let cid = row.get::<_, Option<String>>(0)?.unwrap_or_default();
            if cid.is_empty() {
                continue;
            }
            let archived = decode_fts_bool(row.get_ref(3)?);
            if archived {
                fts_archived.insert(cid.clone());
            }
            fts_meta.insert(
                cid,
                FtsMeta {
                    title: row
                        .get::<_, Option<String>>(1)?
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                    workspace: row
                        .get::<_, Option<String>>(2)?
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                    archived,
                    last_modified_time: decode_fts_modified_time(row.get_ref(4)?),
                },
            );
        }
    }

    let mut raw_rows: HashMap<String, RawSummaryTuple> = HashMap::new();
    {
        let mut stmt = tx.prepare(
            "SELECT conversation_id, title, preview, workspace_uris, status,
             agent_name, parent_conversation_id, nesting_depth,
             not_fully_idle, killed, last_modified_time, last_user_input_step_index
             FROM conversation_summaries",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let cid = r.get::<_, Option<String>>(0)?.unwrap_or_default();
            if cid.is_empty() {
                continue;
            }
            let p_direct = r.get::<_, Option<String>>(6)?.unwrap_or_default();
            let parent_id = if !p_direct.is_empty() {
                p_direct
            } else {
                parents.get(&cid).cloned().unwrap_or_default()
            };
            let (ws_primary, ws_all) =
                extract_workspaces(&r.get::<_, Option<String>>(3)?.unwrap_or_default());
            let last_modified_time = r.get::<_, Option<String>>(10)?.unwrap_or_default();
            let last_modified_bits = parse_iso_ts_secs(&last_modified_time).to_bits();
            raw_rows.insert(
                cid,
                RawSummaryTuple {
                    title: r
                        .get::<_, Option<String>>(1)?
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                    preview: r
                        .get::<_, Option<String>>(2)?
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                    workspace: ws_primary,
                    workspaces: ws_all,
                    status: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    agent_name: r
                        .get::<_, Option<String>>(5)?
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                    parent_conversation_id: parent_id,
                    nesting_depth: r.get::<_, Option<i64>>(7)?.unwrap_or(0),
                    not_fully_idle: r.get::<_, Option<i64>>(8)?.unwrap_or(0) != 0,
                    killed: r.get::<_, Option<i64>>(9)?.unwrap_or(0) != 0,
                    last_modified_time,
                    last_modified_bits,
                    last_user_input_step_index: r.get::<_, Option<i64>>(11)?.unwrap_or(-1),
                    is_side_question: false,
                },
            );
        }
    }

    // Synthesize Antigravity `/btw` side questions present in `conversation_parents` but absent
    // from `conversation_summaries`.
    let side_entries: Vec<(String, String)> = parents
        .into_iter()
        .filter(|(cid, _)| !raw_rows.contains_key(cid))
        .collect();
    for (cid, parent_id) in side_entries {
        let meta = fts_meta.get(&cid);
        let title = meta.map(|m| m.title.clone()).unwrap_or_default();
        let last_modified_time = meta
            .map(|m| m.last_modified_time.clone())
            .unwrap_or_default();
        let last_modified_bits = parse_iso_ts_secs(&last_modified_time).to_bits();
        if meta.is_some_and(|m| m.archived) {
            fts_archived.insert(cid.clone());
        }
        let (mut ws_primary, mut ws_all) = meta
            .map(|m| extract_workspaces(&m.workspace))
            .unwrap_or_else(|| (String::new(), Vec::new()));
        if ws_primary.is_empty() && ws_all.is_empty() {
            if let Some(parent_row) = raw_rows.get(&parent_id) {
                ws_primary = parent_row.workspace.clone();
                ws_all = parent_row.workspaces.clone();
            }
        }
        let nesting_depth = raw_rows
            .get(&parent_id)
            .map(|p| p.nesting_depth.saturating_add(1).max(1))
            .unwrap_or(1);
        raw_rows.insert(
            cid,
            RawSummaryTuple {
                title,
                preview: String::new(),
                workspace: ws_primary,
                workspaces: ws_all,
                status: String::new(),
                agent_name: String::new(),
                parent_conversation_id: parent_id,
                nesting_depth,
                not_fully_idle: false,
                killed: false,
                last_modified_time,
                last_modified_bits,
                last_user_input_step_index: -1,
                is_side_question: true,
            },
        );
    }
    tx.commit()?;
    Ok((raw_rows, fts_archived))
}
