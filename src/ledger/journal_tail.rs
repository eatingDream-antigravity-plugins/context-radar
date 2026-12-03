//! Incremental inode/offset/fingerprint-tracked reader for `transcript.jsonl`
//! (+ targeted `transcript_full.jsonl` hydration) with 256 KiB reverse `CHECKPOINT` seek.
//!
//! Guards against same-inode truncate+regrow and coarse-mtime in-place overwrites by verifying
//! a compact content fingerprint (`PrefixFingerprint`) before reusing any cached offset.

use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::ledger::is_safe_id;
pub use crate::ledger::journal_parse::{clean_snippet, find_after_last_checkpoint_offset};
use crate::ledger::journal_parse::{
    fast_extract_step_type, fast_extract_top_step_index, project_entry, trim_ascii,
};
use crate::settings::{read_line_bounded_with_term, BoundedLine, MAX_LINE_BYTES};
#[cfg(unix)]
use crate::settings::{UNIX_O_NOFOLLOW, UNIX_O_NONBLOCK};

const MAX_CACHED_JOURNALS: usize = 64;
const FULL_FINGERPRINT_MAX_BYTES: u64 = 2048;
const FINGERPRINT_WIN_BYTES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    pub step_index: i64,
    pub step_type: String,
    pub status: String,
    pub raw_chars: usize,
    pub snippet_short: String,
    pub snippet_long: String,
    pub tool_names: Vec<String>,
    pub tool_summaries: Vec<String>,
    pub touched_files: Vec<String>,
    pub has_truncated_fields: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PrefixFingerprint {
    len: u64,
    h0: u64,
    h1: u64,
    h2: u64,
    h3: u64,
}

#[inline]
fn fnv1a_bytes(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn read_hash_window(file: &mut File, offset: u64, len: usize) -> io::Result<u64> {
    if len == 0 {
        return Ok(0);
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut buf = vec![0u8; len];
    file.read_exact(&mut buf)?;
    Ok(fnv1a_bytes(&buf))
}

/// Computes a bounded O(1) fingerprint over `[0..prefix_len)`.
/// For prefixes `<= 2048 B`, hashes the entire byte range exactly; for larger prefixes, hashes
/// four 256-byte windows at `0`, `1/3`, `2/3`, and `prefix_len - 256`.
fn compute_prefix_fingerprint(file: &mut File, prefix_len: u64) -> io::Result<PrefixFingerprint> {
    if prefix_len == 0 {
        return Ok(PrefixFingerprint {
            len: 0,
            h0: 0,
            h1: 0,
            h2: 0,
            h3: 0,
        });
    }
    if prefix_len <= FULL_FINGERPRINT_MAX_BYTES {
        let h0 = read_hash_window(file, 0, prefix_len as usize)?;
        return Ok(PrefixFingerprint {
            len: prefix_len,
            h0,
            h1: prefix_len,
            h2: 0,
            h3: 0,
        });
    }
    let w = FINGERPRINT_WIN_BYTES as u64;
    let h0 = read_hash_window(file, 0, FINGERPRINT_WIN_BYTES)?;
    let o1 = (prefix_len / 3).min(prefix_len.saturating_sub(w));
    let o2 = ((prefix_len / 3) * 2).min(prefix_len.saturating_sub(w));
    let o3 = prefix_len.saturating_sub(w);
    let h1 = read_hash_window(file, o1, FINGERPRINT_WIN_BYTES)?;
    let h2 = read_hash_window(file, o2, FINGERPRINT_WIN_BYTES)?;
    let h3 = read_hash_window(file, o3, FINGERPRINT_WIN_BYTES)?;
    Ok(PrefixFingerprint {
        len: prefix_len,
        h0,
        h1,
        h2,
        h3,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileIdentity {
    dev: u64,
    ino: u64,
    size: u64,
    mtime_ns: i128,
    ctime_ns: i128,
}

impl FileIdentity {
    fn from_meta(meta: &fs::Metadata) -> Self {
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.size(),
            mtime_ns: (meta.mtime() as i128) * 1_000_000_000 + (meta.mtime_nsec() as i128),
            ctime_ns: (meta.ctime() as i128) * 1_000_000_000 + (meta.ctime_nsec() as i128),
        }
    }
}

#[derive(Debug, Clone)]
enum UncommittedWindowTail {
    None,
    Entry(JournalEntry),
    Checkpoint,
}

#[derive(Debug, Clone)]
struct WindowState {
    id: FileIdentity,
    eof_fp: PrefixFingerprint,
    committed_fp: PrefixFingerprint,
    committed_offset: u64,
    committed_entries: Vec<JournalEntry>,
    uncommitted_tail: UncommittedWindowTail,
}

impl WindowState {
    fn snapshot(&self) -> Vec<JournalEntry> {
        match &self.uncommitted_tail {
            UncommittedWindowTail::None => self.committed_entries.clone(),
            UncommittedWindowTail::Entry(entry) => {
                let mut out = Vec::with_capacity(self.committed_entries.len() + 1);
                out.extend_from_slice(&self.committed_entries);
                out.push(entry.clone());
                out
            }
            UncommittedWindowTail::Checkpoint => Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct StepTypesState {
    id: FileIdentity,
    eof_fp: PrefixFingerprint,
    committed_fp: PrefixFingerprint,
    committed_offset: u64,
    committed_step_types: HashMap<i64, String>,
    uncommitted_step: Option<(i64, String)>,
}

impl StepTypesState {
    fn snapshot(&self) -> HashMap<i64, String> {
        let mut out = self.committed_step_types.clone();
        if let Some((idx, ref stype)) = self.uncommitted_step {
            out.insert(idx, stype.clone());
        }
        out
    }
}

fn find_last_line_start(file: &mut File, file_size: u64) -> u64 {
    const CHUNK: u64 = 64 * 1024;
    let mut pos = file_size;
    let mut buf = vec![0u8; CHUNK as usize];
    while pos > 0 {
        let take = CHUNK.min(pos);
        pos -= take;
        if file.seek(SeekFrom::Start(pos)).is_err()
            || file.read_exact(&mut buf[..take as usize]).is_err()
        {
            return 0;
        }
        if let Some(rel) = buf[..take as usize].iter().rposition(|&b| b == b'\n') {
            return pos + (rel as u64) + 1;
        }
    }
    0
}

fn ends_with_newline(file: &mut File, file_size: u64) -> bool {
    if file_size == 0 {
        return true;
    }
    let mut last = [0u8; 1];
    file.seek(SeekFrom::Start(file_size - 1)).is_ok()
        && file.read_exact(&mut last).is_ok()
        && last[0] == b'\n'
}

fn open_regular_file_ro(path: &Path) -> io::Result<(File, fs::Metadata)> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    opts.custom_flags(UNIX_O_NOFOLLOW | UNIX_O_NONBLOCK);
    let file = opts.open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "transcript path is not a regular file",
        ));
    }
    Ok((file, meta))
}

pub fn transcript_path(data_root: &Path, cid: &str) -> PathBuf {
    data_root
        .join("brain")
        .join(cid)
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl")
}

pub fn transcript_full_path(data_root: &Path, cid: &str) -> PathBuf {
    data_root
        .join("brain")
        .join(cid)
        .join(".system_generated")
        .join("logs")
        .join("transcript_full.jsonl")
}

#[derive(Debug)]
pub struct JournalTailCache {
    max_entries: usize,
    windows: HashMap<PathBuf, WindowState>,
    windows_order: VecDeque<PathBuf>,
    step_types: HashMap<PathBuf, StepTypesState>,
    step_types_order: VecDeque<PathBuf>,
}

impl Default for JournalTailCache {
    fn default() -> Self {
        Self::new(MAX_CACHED_JOURNALS)
    }
}

impl JournalTailCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(4),
            windows: HashMap::new(),
            windows_order: VecDeque::new(),
            step_types: HashMap::new(),
            step_types_order: VecDeque::new(),
        }
    }

    fn touch_and_evict<V>(
        map: &mut HashMap<PathBuf, V>,
        order: &mut VecDeque<PathBuf>,
        key: &PathBuf,
        max_entries: usize,
    ) {
        if let Some(pos) = order.iter().position(|k| k == key) {
            order.remove(pos);
        }
        order.push_back(key.clone());
        while map.len() > max_entries {
            if let Some(oldest) = order.pop_front() {
                map.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn prefix_matches(file: &mut File, expected: &PrefixFingerprint) -> bool {
        compute_prefix_fingerprint(file, expected.len)
            .map(|actual| actual == *expected)
            .unwrap_or(false)
    }

    /// Return compact entries strictly after the latest `CHECKPOINT` using verified incremental tail reads.
    pub fn get_active_window(&mut self, data_root: &Path, cid: &str) -> Vec<JournalEntry> {
        if !is_safe_id(cid) {
            return Vec::new();
        }
        let tpath = transcript_path(data_root, cid);
        let Ok((mut file, meta)) = open_regular_file_ro(&tpath) else {
            self.windows.remove(&tpath);
            return Vec::new();
        };
        let id = FileIdentity::from_meta(&meta);
        let Ok(eof_fp) = compute_prefix_fingerprint(&mut file, id.size) else {
            self.windows.remove(&tpath);
            return Vec::new();
        };

        if let Some(cached) = self.windows.get(&tpath) {
            if cached.id == id
                && cached.eof_fp == eof_fp
                && Self::prefix_matches(&mut file, &cached.committed_fp)
            {
                return cached.snapshot();
            }
        }

        let (mut committed_entries, mut committed_offset) = match self.windows.remove(&tpath) {
            Some(prev)
                if prev.id.dev == id.dev
                    && prev.id.ino == id.ino
                    && id.size >= prev.committed_offset
                    && Self::prefix_matches(&mut file, &prev.committed_fp) =>
            {
                (prev.committed_entries, prev.committed_offset)
            }
            _ => {
                let mut off = find_after_last_checkpoint_offset(&mut file, id.size);
                if off == id.size && id.size > 0 && !ends_with_newline(&mut file, id.size) {
                    // Never commit past an unterminated EOF CHECKPOINT line: rewind to the
                    // prior newline-terminated CHECKPOINT so the unterminated tail is handled
                    // as `UncommittedWindowTail::Checkpoint` and re-parsed if later bytes arrive.
                    let line_start = find_last_line_start(&mut file, id.size);
                    off = find_after_last_checkpoint_offset(&mut file, line_start);
                }
                (Vec::new(), off)
            }
        };

        if file.seek(SeekFrom::Start(committed_offset)).is_err() {
            return Vec::new();
        }
        let mut reader = BufReader::new(&mut file);
        let mut raw_line = Vec::with_capacity(4096);
        let mut uncommitted_tail = UncommittedWindowTail::None;

        loop {
            let (line_kind, is_complete) =
                match read_line_bounded_with_term(&mut reader, &mut raw_line, MAX_LINE_BYTES) {
                    Ok((BoundedLine::Eof, _)) | Err(_) => break,
                    Ok((kind, term)) => (kind, term),
                };
            let n = match line_kind {
                BoundedLine::Eof => break,
                BoundedLine::Oversized(total) => {
                    raw_line.clear();
                    raw_line.shrink_to(4096);
                    if !is_complete {
                        break;
                    }
                    committed_offset += total as u64;
                    continue;
                }
                BoundedLine::Line(n) => n,
            };
            let stripped = trim_ascii(&raw_line);
            if stripped.is_empty() {
                if is_complete {
                    committed_offset += n as u64;
                    continue;
                }
                break;
            }
            let Ok(parsed) = serde_json::from_slice::<Value>(stripped) else {
                if !is_complete {
                    break;
                }
                committed_offset += n as u64;
                continue;
            };
            if is_complete {
                committed_offset += n as u64;
                if let Value::Object(map) = parsed {
                    if map.get("type").and_then(Value::as_str) == Some("CHECKPOINT") {
                        committed_entries.clear();
                        continue;
                    }
                    if let Some(proj) = project_entry(&map) {
                        committed_entries.push(proj);
                    }
                }
            } else {
                if let Value::Object(map) = parsed {
                    if map.get("type").and_then(Value::as_str) == Some("CHECKPOINT") {
                        uncommitted_tail = UncommittedWindowTail::Checkpoint;
                    } else if let Some(proj) = project_entry(&map) {
                        uncommitted_tail = UncommittedWindowTail::Entry(proj);
                    }
                }
                break;
            }
        }
        drop(reader);

        let committed_fp = if committed_offset == id.size {
            eof_fp
        } else {
            compute_prefix_fingerprint(&mut file, committed_offset).unwrap_or(eof_fp)
        };
        let state = WindowState {
            id,
            eof_fp,
            committed_fp,
            committed_offset,
            committed_entries,
            uncommitted_tail,
        };
        let result = state.snapshot();
        self.windows.insert(tpath.clone(), state);
        Self::touch_and_evict(
            &mut self.windows,
            &mut self.windows_order,
            &tpath,
            self.max_entries,
        );
        result
    }

    /// Hydrate ONLY entries within `s_idx..=e_idx` that set `truncated_fields` in `transcript.jsonl`
    /// by reading the corresponding full lines from `transcript_full.jsonl`.
    pub fn hydrate_truncated_entries(
        &self,
        data_root: &Path,
        cid: &str,
        entries: &mut [JournalEntry],
        s_idx: i64,
        e_idx: i64,
    ) {
        if !is_safe_id(cid) {
            return;
        }
        let mut needed: HashSet<i64> = entries
            .iter()
            .filter(|e| e.step_index >= s_idx && e.step_index <= e_idx && e.has_truncated_fields)
            .map(|e| e.step_index)
            .collect();
        if needed.is_empty() {
            return;
        }

        let fpath = transcript_full_path(data_root, cid);
        let Ok((mut file, meta)) = open_regular_file_ro(&fpath) else {
            return;
        };
        let start_offset = find_after_last_checkpoint_offset(&mut file, meta.size());
        if file.seek(SeekFrom::Start(start_offset)).is_err() {
            return;
        }

        let mut hydrated: HashMap<i64, JournalEntry> = HashMap::with_capacity(needed.len());
        let mut raw_line = Vec::with_capacity(8192);
        {
            let mut reader = BufReader::new(&mut file);
            Self::scan_hydration_stream(&mut reader, &mut raw_line, &mut needed, &mut hydrated);
        }
        if !needed.is_empty() && start_offset > 0 && file.seek(SeekFrom::Start(0)).is_ok() {
            let mut prefix_reader = BufReader::new((&mut file).take(start_offset));
            Self::scan_hydration_stream(
                &mut prefix_reader,
                &mut raw_line,
                &mut needed,
                &mut hydrated,
            );
        }
        for entry in entries.iter_mut() {
            if let Some(full) = hydrated.remove(&entry.step_index) {
                *entry = full;
            }
        }
    }

    fn scan_hydration_stream<R: BufRead>(
        reader: &mut R,
        raw_line: &mut Vec<u8>,
        needed: &mut HashSet<i64>,
        hydrated: &mut HashMap<i64, JournalEntry>,
    ) {
        while !needed.is_empty() {
            let (line_kind, is_complete) =
                match read_line_bounded_with_term(reader, raw_line, MAX_LINE_BYTES) {
                    Ok((BoundedLine::Eof, _)) | Err(_) => break,
                    Ok((kind, term)) => (kind, term),
                };
            let n = match line_kind {
                BoundedLine::Eof => break,
                BoundedLine::Oversized(_) => {
                    raw_line.clear();
                    raw_line.shrink_to(8192);
                    if !is_complete {
                        break;
                    }
                    continue;
                }
                BoundedLine::Line(n) => n,
            };
            if n == 0 {
                break;
            }
            let stripped = trim_ascii(raw_line);
            if stripped.is_empty() {
                if !is_complete {
                    break;
                }
                continue;
            }
            if is_complete {
                let head_len = stripped.len().min(512);
                if let Some(sidx) = fast_extract_top_step_index(&stripped[..head_len]) {
                    if !needed.contains(&sidx) {
                        continue;
                    }
                }
            }
            if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(stripped) {
                if let Some(sidx) = map.get("step_index").and_then(Value::as_i64) {
                    if needed.remove(&sidx) {
                        if let Some(full_entry) = project_entry(&map) {
                            hydrated.insert(sidx, full_entry);
                        }
                    }
                }
            }
            if !is_complete {
                break;
            }
        }
    }

    /// Return `(dev, ino, mtime_ns, size)` for a conversation's `transcript.jsonl`, or `None`.
    pub fn stat_transcript_stamp(data_root: &Path, cid: &str) -> Option<(u64, u64, i128, u64)> {
        if !is_safe_id(cid) {
            return None;
        }
        let meta = fs::symlink_metadata(transcript_path(data_root, cid)).ok()?;
        if !meta.file_type().is_file() {
            return None;
        }
        let mtime_ns = (meta.mtime() as i128) * 1_000_000_000 + (meta.mtime_nsec() as i128);
        Some((meta.dev(), meta.ino(), mtime_ns, meta.size()))
    }

    /// Return `step_index -> step_type` map using fast header extraction and fingerprint-verified tailing.
    pub fn get_step_types(&mut self, data_root: &Path, cid: &str) -> HashMap<i64, String> {
        if !is_safe_id(cid) {
            return HashMap::new();
        }
        let tpath = transcript_path(data_root, cid);
        let Ok((mut file, meta)) = open_regular_file_ro(&tpath) else {
            self.step_types.remove(&tpath);
            return HashMap::new();
        };
        let id = FileIdentity::from_meta(&meta);
        let Ok(eof_fp) = compute_prefix_fingerprint(&mut file, id.size) else {
            self.step_types.remove(&tpath);
            return HashMap::new();
        };

        if let Some(cached) = self.step_types.get(&tpath) {
            if cached.id == id
                && cached.eof_fp == eof_fp
                && Self::prefix_matches(&mut file, &cached.committed_fp)
            {
                return cached.snapshot();
            }
        }

        let (mut committed_step_types, mut committed_offset) = match self.step_types.remove(&tpath)
        {
            Some(prev)
                if prev.id.dev == id.dev
                    && prev.id.ino == id.ino
                    && id.size >= prev.committed_offset
                    && Self::prefix_matches(&mut file, &prev.committed_fp) =>
            {
                (prev.committed_step_types, prev.committed_offset)
            }
            _ => (HashMap::new(), 0),
        };

        if file.seek(SeekFrom::Start(committed_offset)).is_err() {
            return HashMap::new();
        }
        let mut reader = BufReader::new(&mut file);
        let mut raw_line = Vec::with_capacity(4096);
        let mut uncommitted_step: Option<(i64, String)> = None;

        loop {
            let (line_kind, is_complete) =
                match read_line_bounded_with_term(&mut reader, &mut raw_line, MAX_LINE_BYTES) {
                    Ok((BoundedLine::Eof, _)) | Err(_) => break,
                    Ok((kind, term)) => (kind, term),
                };
            let n = match line_kind {
                BoundedLine::Eof => break,
                BoundedLine::Oversized(total) => {
                    if !is_complete {
                        raw_line.clear();
                        raw_line.shrink_to(4096);
                        break;
                    }
                    let stripped = trim_ascii(&raw_line);
                    let head_len = stripped.len().min(512);
                    if let Some((sidx, stype)) = fast_extract_step_type(&stripped[..head_len]) {
                        committed_step_types.insert(sidx, stype);
                    }
                    committed_offset += total as u64;
                    raw_line.clear();
                    raw_line.shrink_to(4096);
                    continue;
                }
                BoundedLine::Line(n) => n,
            };
            let stripped = trim_ascii(&raw_line);
            if stripped.is_empty() {
                if is_complete {
                    committed_offset += n as u64;
                    continue;
                }
                break;
            }
            if !is_complete {
                if let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(stripped) {
                    if let (Some(sidx), Some(stype)) = (
                        obj.get("step_index").and_then(Value::as_i64),
                        obj.get("type").and_then(Value::as_str),
                    ) {
                        if !stype.is_empty() {
                            uncommitted_step = Some((sidx, stype.to_string()));
                        }
                    }
                }
                break;
            }
            let head_len = stripped.len().min(512);
            if let Some((sidx, stype)) = fast_extract_step_type(&stripped[..head_len]) {
                committed_step_types.insert(sidx, stype);
                committed_offset += n as u64;
                continue;
            }
            if let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(stripped) {
                if let (Some(sidx), Some(stype)) = (
                    obj.get("step_index").and_then(Value::as_i64),
                    obj.get("type").and_then(Value::as_str),
                ) {
                    if !stype.is_empty() {
                        committed_step_types.insert(sidx, stype.to_string());
                    }
                }
            }
            committed_offset += n as u64;
        }
        drop(reader);

        let committed_fp = if committed_offset == id.size {
            eof_fp
        } else {
            compute_prefix_fingerprint(&mut file, committed_offset).unwrap_or(eof_fp)
        };
        let state = StepTypesState {
            id,
            eof_fp,
            committed_fp,
            committed_offset,
            committed_step_types,
            uncommitted_step,
        };
        let result = state.snapshot();
        self.step_types.insert(tpath.clone(), state);
        Self::touch_and_evict(
            &mut self.step_types,
            &mut self.step_types_order,
            &tpath,
            self.max_entries,
        );
        result
    }
}
