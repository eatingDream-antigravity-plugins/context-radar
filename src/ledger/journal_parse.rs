//! Pure JSONL parsing, snippet sanitization, tool-call summarization, and backward
//! `CHECKPOINT` scanning for `journal_tail`.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

use super::journal_tail::JournalEntry;

const BACKWARD_CHUNK: usize = 256 * 1024;
const MAX_CARRY_BYTES: usize = 4 * 1024 * 1024;

fn ansi_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\x1b\[[0-9;]*[A-Za-z]").expect("valid ansi regex"))
}

pub fn clean_snippet(raw: &str, max_chars: usize) -> String {
    if raw.is_empty() || max_chars == 0 {
        return String::new();
    }
    let stripped = ansi_regex().replace_all(raw, "");
    let cut = stripped
        .find("<ADDITIONAL_METADATA>")
        .map_or(stripped.as_ref(), |idx| &stripped[..idx]);
    let no_tags = cut
        .replace("<USER_REQUEST>", "")
        .replace("</USER_REQUEST>", "");

    let mut collapsed = String::with_capacity(no_tags.len().min(max_chars * 4));
    let mut prev_ws = true;
    for ch in no_tags.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                collapsed.push(' ');
                prev_ws = true;
            }
        } else {
            collapsed.push(ch);
            prev_ws = false;
        }
    }
    if collapsed.ends_with(' ') {
        collapsed.pop();
    }

    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    if max_chars == 1 {
        return "…".to_string();
    }
    let mut out: String = collapsed.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

#[inline]
fn rfind_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

#[inline]
fn find_byte(haystack: &[u8], byte: u8, start: usize) -> Option<usize> {
    haystack[start..]
        .iter()
        .position(|&b| b == byte)
        .map(|off| start + off)
}

#[inline]
fn rfind_byte(haystack: &[u8], byte: u8) -> Option<usize> {
    haystack.iter().rposition(|&b| b == byte)
}

#[inline]
pub(crate) fn trim_ascii(mut s: &[u8]) -> &[u8] {
    while let Some(&b) = s.first() {
        if b.is_ascii_whitespace() {
            s = &s[1..];
        } else {
            break;
        }
    }
    while let Some(&b) = s.last() {
        if b.is_ascii_whitespace() {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    s
}

/// Scan backwards in 256 KiB chunks to locate the byte offset right after the last `CHECKPOINT` line.
pub fn find_after_last_checkpoint_offset(file: &mut File, file_size: u64) -> u64 {
    let mut pos = file_size;
    let mut carry: Vec<u8> = Vec::new();
    let mut carry_is_eof = true;
    let mut block = vec![0u8; BACKWARD_CHUNK];

    while pos > 0 {
        let read_size = (BACKWARD_CHUNK as u64).min(pos) as usize;
        pos -= read_size as u64;
        if file.seek(SeekFrom::Start(pos)).is_err()
            || file.read_exact(&mut block[..read_size]).is_err()
        {
            return 0;
        }

        let mut buf = Vec::with_capacity(read_size + carry.len());
        buf.extend_from_slice(&block[..read_size]);
        buf.extend_from_slice(&carry);

        let mut search_end = buf.len();
        while let Some(hit) = rfind_bytes(&buf[..search_end], b"CHECKPOINT") {
            let line_start_opt = rfind_byte(&buf[..hit], b'\n');
            if line_start_opt.is_none() && pos > 0 {
                break;
            }
            let ls = line_start_opt.map(|i| i + 1).unwrap_or(0);
            let (line_end, next_offset) = match find_byte(&buf, b'\n', hit) {
                Some(nl) => (nl, pos + (nl as u64) + 1),
                None if carry_is_eof => (buf.len(), pos + (buf.len() as u64)),
                None => {
                    search_end = ls;
                    continue;
                }
            };
            let raw_line = trim_ascii(&buf[ls..line_end]);
            if !raw_line.is_empty() {
                if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(raw_line) {
                    if map.get("type").and_then(Value::as_str) == Some("CHECKPOINT") {
                        return next_offset;
                    }
                }
            }
            search_end = ls;
        }

        if let Some(first_nl) = find_byte(&buf, b'\n', 0) {
            if first_nl < MAX_CARRY_BYTES {
                carry = buf[..=first_nl].to_vec();
            } else {
                carry.clear();
            }
            carry_is_eof = false;
        } else if carry_is_eof && buf.len() <= MAX_CARRY_BYTES {
            carry = buf;
        } else {
            carry.clear();
            carry_is_eof = false;
        }
    }
    0
}

fn short_basename(raw_path: &str) -> String {
    let trimmed = raw_path.trim().trim_end_matches('/');
    Path::new(trimmed)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed)
        .to_string()
}

fn strip_cd_prefix(cmd: &str) -> &str {
    let trimmed = cmd.trim();
    if let Some(rest) = trimmed.strip_prefix("cd ") {
        if let Some(idx) = rest.find("&&") {
            let after = rest[idx + 2..].trim();
            if !after.is_empty() {
                return after;
            }
        }
    }
    trimmed
}

fn summarize_tool_call(
    name: &str,
    args: Option<&serde_json::Map<String, Value>>,
    touched_files: &mut Vec<String>,
    seen_files: &mut HashSet<String>,
) -> String {
    let Some(args) = args else {
        return name.to_string();
    };

    let mut path_labels: Vec<String> = Vec::new();
    for key in ["Path", "path", "ScriptPath", "TargetFile", "file"] {
        if let Some(val) = args.get(key).and_then(Value::as_str).map(str::trim) {
            if !val.is_empty() {
                if seen_files.insert(val.to_string()) {
                    touched_files.push(val.to_string());
                }
                path_labels.push(short_basename(val));
            }
        }
    }
    for key in ["paths", "Paths", "files"] {
        if let Some(arr) = args.get(key).and_then(Value::as_array) {
            for item in arr.iter().filter_map(Value::as_str).map(str::trim) {
                if !item.is_empty() {
                    if seen_files.insert(item.to_string()) {
                        touched_files.push(item.to_string());
                    }
                    path_labels.push(short_basename(item));
                }
            }
        }
    }
    if !path_labels.is_empty() {
        let head: Vec<String> = path_labels.iter().take(2).cloned().collect();
        let extra = path_labels.len().saturating_sub(2);
        let joined = if extra > 0 {
            format!("{}+{}", head.join(","), extra)
        } else {
            head.join(",")
        };
        return format!("{name}({})", clean_snippet(&joined, 36));
    }

    for key in ["CommandLine", "command", "cmd"] {
        if let Some(val) = args.get(key).and_then(Value::as_str) {
            let cleaned = clean_snippet(strip_cd_prefix(val), 36);
            if !cleaned.is_empty() {
                return format!("{name}({cleaned})");
            }
        }
    }
    if let Some(arr) = args.get("queries").and_then(Value::as_array) {
        let qs: Vec<String> = arr
            .iter()
            .filter_map(Value::as_str)
            .map(|s| clean_snippet(s, 18))
            .filter(|s| !s.is_empty())
            .take(2)
            .collect();
        if !qs.is_empty() {
            return format!("{name}({})", qs.join(","));
        }
    }
    for (keys, max_c) in [
        (&["query", "Query", "pattern", "Pattern"][..], 28usize),
        (&["url", "Url", "Uri", "uri"][..], 32),
        (
            &["Recipient", "recipient", "SubagentName", "AgentName"][..],
            24,
        ),
    ] {
        for key in keys {
            if let Some(val) = args.get(*key).and_then(Value::as_str) {
                let cleaned = clean_snippet(val, max_c);
                if !cleaned.is_empty() {
                    return format!("{name}({cleaned})");
                }
            }
        }
    }
    if let Some(act) = args.get("action").and_then(Value::as_str).map(str::trim) {
        if !act.is_empty() {
            if let Some(nm) = args.get("name").and_then(Value::as_str).map(str::trim) {
                if !nm.is_empty() {
                    return format!("{name}({act}:{nm})");
                }
            }
            return format!("{name}({act})");
        }
    }
    name.to_string()
}

pub(crate) fn project_entry(obj: &serde_json::Map<String, Value>) -> Option<JournalEntry> {
    let step_index = obj.get("step_index")?.as_i64()?;
    let step_type = obj
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let status = obj
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let content = obj.get("content").and_then(Value::as_str).unwrap_or("");
    let thinking = obj.get("thinking").and_then(Value::as_str).unwrap_or("");
    let raw_chars = content
        .chars()
        .count()
        .saturating_add(thinking.chars().count() / 4);
    let has_truncated_fields = obj
        .get("truncated_fields")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty());

    let mut snippet_short = String::new();
    let mut snippet_long = String::new();
    if step_type == "USER_INPUT" {
        snippet_short = clean_snippet(content, 70);
        snippet_long = clean_snippet(content, 140);
    } else if step_type == "PLANNER_RESPONSE" && !content.trim().is_empty() {
        snippet_long = clean_snippet(content, 200);
    } else if status == "ERROR" && !content.trim().is_empty() {
        snippet_long = clean_snippet(content, 140);
    }

    let mut tool_names = Vec::new();
    let mut tool_summaries = Vec::new();
    let mut touched_files = Vec::new();
    let mut seen_files = HashSet::new();
    if let Some(tcs) = obj.get("tool_calls").and_then(Value::as_array) {
        for tc in tcs {
            let Some(tco) = tc.as_object() else { continue };
            let name = tco
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("unknown");
            tool_names.push(name.to_string());
            let args_obj = tco
                .get("args")
                .or_else(|| tco.get("arguments"))
                .and_then(Value::as_object);
            tool_summaries.push(summarize_tool_call(
                name,
                args_obj,
                &mut touched_files,
                &mut seen_files,
            ));
        }
    }

    Some(JournalEntry {
        step_index,
        step_type,
        status,
        raw_chars,
        snippet_short,
        snippet_long,
        tool_names,
        tool_summaries,
        touched_files,
        has_truncated_fields,
    })
}

/// Fast top-level JSON header scan on the first `<=512` bytes of a JSONL line to extract
/// `step_index` and/or `type` without matching escaped strings or nested objects.
fn fast_scan_top_header(head: &[u8], want_type: bool) -> (Option<i64>, Option<String>) {
    let mut i = 0usize;
    while i < head.len() && head[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= head.len() || head[i] != b'{' {
        return (None, None);
    }
    i += 1;

    let mut step_idx: Option<i64> = None;
    let mut step_type: Option<String> = None;

    while i < head.len() {
        while i < head.len() && (head[i].is_ascii_whitespace() || head[i] == b',') {
            i += 1;
        }
        if i >= head.len() || head[i] == b'}' || head[i] != b'"' {
            break;
        }
        let Some((key, next_i)) = scan_json_raw_str(head, i) else {
            break;
        };
        i = next_i;
        while i < head.len() && head[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= head.len() || head[i] != b':' {
            break;
        }
        i += 1;
        while i < head.len() && head[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= head.len() {
            break;
        }

        if key == b"step_index" && step_idx.is_none() {
            let start = i;
            if head[i] == b'-' {
                i += 1;
            }
            while i < head.len() && head[i].is_ascii_digit() {
                i += 1;
            }
            if i == start
                || (i == start + 1 && head[start] == b'-')
                || i >= head.len()
                || matches!(head[i], b'.' | b'e' | b'E')
            {
                break;
            }
            step_idx = std::str::from_utf8(&head[start..i])
                .ok()
                .and_then(|s| s.parse::<i64>().ok());
        } else if want_type && key == b"type" && step_type.is_none() {
            if head[i] != b'"' {
                break;
            }
            let Some((raw_val, after_val)) = scan_json_raw_str(head, i) else {
                break;
            };
            i = after_val;
            if !raw_val.is_empty()
                && raw_val
                    .iter()
                    .all(|&b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            {
                step_type = std::str::from_utf8(raw_val).ok().map(str::to_string);
            }
        } else {
            let Some(after_val) = skip_json_value_in_slice(head, i) else {
                break;
            };
            i = after_val;
        }
        if step_idx.is_some() && (!want_type || step_type.is_some()) {
            break;
        }
    }

    (step_idx, step_type)
}

fn scan_json_raw_str(buf: &[u8], quote_pos: usize) -> Option<(&[u8], usize)> {
    if quote_pos >= buf.len() || buf[quote_pos] != b'"' {
        return None;
    }
    let start = quote_pos + 1;
    let mut i = start;
    let mut has_escape = false;
    while i < buf.len() {
        match buf[i] {
            b'\\' => {
                has_escape = true;
                i += 2;
            }
            b'"' => {
                return Some((if has_escape { &[] } else { &buf[start..i] }, i + 1));
            }
            _ => i += 1,
        }
    }
    None
}

fn skip_json_value_in_slice(buf: &[u8], start: usize) -> Option<usize> {
    if start >= buf.len() {
        return None;
    }
    match buf[start] {
        b'"' => scan_json_raw_str(buf, start).map(|(_, next)| next),
        b'{' | b'[' => {
            let mut depth = 0usize;
            let mut i = start;
            while i < buf.len() {
                match buf[i] {
                    b'"' => i = scan_json_raw_str(buf, i)?.1,
                    b'{' | b'[' => {
                        depth += 1;
                        i += 1;
                    }
                    b'}' | b']' => {
                        depth = depth.saturating_sub(1);
                        i += 1;
                        if depth == 0 {
                            return Some(i);
                        }
                    }
                    _ => i += 1,
                }
            }
            None
        }
        _ => {
            let mut i = start;
            while i < buf.len() {
                if matches!(buf[i], b',' | b'}' | b']') || buf[i].is_ascii_whitespace() {
                    return Some(i);
                }
                i += 1;
            }
            None
        }
    }
}

pub(crate) fn fast_extract_step_type(head: &[u8]) -> Option<(i64, String)> {
    let (idx, stype) = fast_scan_top_header(head, true);
    Some((idx?, stype?))
}

pub(crate) fn fast_extract_top_step_index(head: &[u8]) -> Option<i64> {
    fast_scan_top_header(head, false).0
}
