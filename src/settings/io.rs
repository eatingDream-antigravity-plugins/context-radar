//! Bounded regular-file I/O, advisory `flock` locking, atomic `0600` settings updates, and watcher.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde_json::{Map, Value};

use crate::settings::{
    current_euid, parse_settings_value, resolve_settings_path,
    resolve_settings_path_with_plugin_data, validate_pref_currency, validate_pref_lang,
    validate_pref_last_host_theme, validate_pref_theme, Settings, SettingsPatch, MAX_CONFIG_BYTES,
    UNIX_O_NOFOLLOW, UNIX_O_NONBLOCK,
};

/// Read a regular non-symlink file with `O_NOFOLLOW | O_NONBLOCK` and an upper byte bound.
pub(crate) fn read_regular_file_bounded(path: &Path, max_bytes: usize) -> io::Result<String> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    opts.custom_flags(UNIX_O_NOFOLLOW | UNIX_O_NONBLOCK);
    let file = opts.open(path)?;
    let meta = file.metadata()?;
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path is not a regular file",
        ));
    }
    if meta.len() > max_bytes as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file exceeds maximum allowed size",
        ));
    }
    let mut text = String::new();
    file.take((max_bytes + 1) as u64)
        .read_to_string(&mut text)?;
    if text.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file exceeds maximum allowed size",
        ));
    }
    Ok(text)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BoundedLine {
    Eof,
    Line(usize),
    Oversized(usize),
}

/// Read one `\n`-terminated line up to `max_bytes`, reporting whether `\n` terminated the line.
pub(crate) fn read_line_bounded_with_term<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> io::Result<(BoundedLine, bool)> {
    buf.clear();
    let n = reader
        .by_ref()
        .take((max_bytes + 1) as u64)
        .read_until(b'\n', buf)?;
    if n == 0 {
        return Ok((BoundedLine::Eof, false));
    }
    if n <= max_bytes {
        return Ok((BoundedLine::Line(n), buf.ends_with(b"\n")));
    }
    if buf.ends_with(b"\n") {
        return Ok((BoundedLine::Oversized(n), true));
    }
    let mut total = n;
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            return Ok((BoundedLine::Oversized(total), false));
        }
        if let Some(pos) = chunk.iter().position(|&b| b == b'\n') {
            let consume = pos + 1;
            total = total.saturating_add(consume);
            reader.consume(consume);
            return Ok((BoundedLine::Oversized(total), true));
        }
        let len = chunk.len();
        total = total.saturating_add(len);
        reader.consume(len);
    }
}

pub(crate) fn read_line_bounded<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: usize,
) -> io::Result<BoundedLine> {
    read_line_bounded_with_term(reader, buf, max_bytes).map(|(line, _)| line)
}

#[cfg(unix)]
pub(crate) struct AdvisoryFileLock {
    file: File,
}

#[cfg(unix)]
impl AdvisoryFileLock {
    /// Ensure parent dir is non-symlink (`0700`, owned by euid when `check_owner`), open `lock_path`
    /// with `O_NOFOLLOW` + `0600`, and acquire exclusive `flock`.
    pub(crate) fn acquire(lock_path: &Path, check_owner: bool) -> io::Result<Self> {
        const LOCK_EX: i32 = 2;
        extern "C" {
            fn flock(fd: i32, operation: i32) -> i32;
        }
        if let Some(parent) = lock_path.parent() {
            if !parent.as_os_str().is_empty() {
                if let Ok(meta) = fs::symlink_metadata(parent) {
                    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                        return Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "lock directory must not be a symlink",
                        ));
                    }
                }
                fs::create_dir_all(parent)?;
                let meta = fs::symlink_metadata(parent)?;
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "lock directory must not be a symlink",
                    ));
                }
                if check_owner && meta.uid() != current_euid() {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "lock directory has unexpected owner",
                    ));
                }
                fs::set_permissions(parent, fs::Permissions::from_mode(0o700))?;
            }
        }
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .mode(0o600)
            .custom_flags(UNIX_O_NOFOLLOW)
            .open(lock_path)?;
        loop {
            let rc = unsafe { flock(file.as_raw_fd(), LOCK_EX) };
            if rc == 0 {
                return Ok(Self { file });
            }
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
    }
}

#[cfg(unix)]
impl Drop for AdvisoryFileLock {
    fn drop(&mut self) {
        const LOCK_UN: i32 = 8;
        extern "C" {
            fn flock(fd: i32, operation: i32) -> i32;
        }
        unsafe {
            let _ = flock(self.file.as_raw_fd(), LOCK_UN);
        }
    }
}

pub fn load_settings_once(explicit: Option<&str>) -> Settings {
    let Some(path) = resolve_settings_path(explicit) else {
        return Settings::default();
    };
    let Ok(raw_text) = read_regular_file_bounded(&path, MAX_CONFIG_BYTES) else {
        return Settings::default();
    };
    let Ok(raw_val) = serde_json::from_str::<Value>(&raw_text) else {
        return Settings::default();
    };
    parse_settings_value(&raw_val, &path.to_string_lossy(), 1)
}

fn ensure_object<'a>(root: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let entry = root
        .entry(key.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    entry.as_object_mut().expect("object inserted above")
}

/// Atomically merge a partial UI patch into `settings.json` (`0600` + `flock`),
/// refusing symlinks and refusing to overwrite syntactically corrupt JSON.
pub fn update_settings_file_atomic(target: &Path, patch: &SettingsPatch) -> Result<(), String> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    if target.as_os_str().is_empty() {
        return Err("missing settings path".into());
    }
    if let Ok(meta) = fs::symlink_metadata(target) {
        if meta.file_type().is_symlink() {
            return Err("settings file must not be a symlink".into());
        }
    }
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let _lock = AdvisoryFileLock::acquire(&parent.join("settings.lock"), false)
        .map_err(|e| format!("lock failed: {e}"))?;

    let mut root_obj: Map<String, Value> = match read_regular_file_bounded(target, MAX_CONFIG_BYTES)
    {
        Ok(raw) if !raw.trim().is_empty() => match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Object(m)) => m,
            _ => return Err("invalid_json".into()),
        },
        Ok(_) => Map::new(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Map::new(),
        Err(e) => return Err(format!("read failed: {e}")),
    };

    if let Some(ref raw_lang) = patch.lang {
        match validate_pref_lang(raw_lang)? {
            None => {
                root_obj.remove("lang");
            }
            Some(norm) => {
                root_obj.insert("lang".into(), Value::String(norm.to_string()));
            }
        }
    }

    if patch.currency_code.is_some() || patch.fx_rate.is_some() {
        let pobj = ensure_object(&mut root_obj, "pricing");
        if let Some(ref raw_cc) = patch.currency_code {
            match validate_pref_currency(raw_cc)? {
                None => {
                    pobj.remove("currency_code");
                    pobj.remove("currency_symbol");
                }
                Some(up) => {
                    let sym = crate::i18n::infer_currency_symbol(up);
                    pobj.insert("currency_code".into(), Value::String(up.to_string()));
                    pobj.insert("currency_symbol".into(), Value::String(sym.to_string()));
                }
            }
        }
        if let Some(fx) = patch.fx_rate {
            if !fx.is_finite() || !(0.01..=1000.0).contains(&fx) {
                return Err("fx_rate out of range".into());
            }
            pobj.insert(
                "fx_rate".into(),
                serde_json::json!((fx * 10000.0).round() / 10000.0),
            );
        }
    }

    if patch.poll_interval_sec.is_some()
        || patch.bg_poll_interval_sec.is_some()
        || patch.allow_auto_handoff.is_some()
        || patch.theme.is_some()
        || patch.last_host_theme.is_some()
    {
        let uobj = ensure_object(&mut root_obj, "ui");
        if let Some(p) = patch.poll_interval_sec {
            uobj.insert("poll_interval_sec".into(), serde_json::json!(p.min(300)));
        }
        if let Some(bg) = patch.bg_poll_interval_sec {
            let clamped = if bg < 0 { -1 } else { bg.min(3600) };
            uobj.insert("bg_poll_interval_sec".into(), serde_json::json!(clamped));
        }
        if let Some(allow) = patch.allow_auto_handoff {
            uobj.insert("allow_auto_handoff".into(), Value::Bool(allow));
        }
        if let Some(ref raw_theme) = patch.theme {
            let norm = validate_pref_theme(raw_theme)?;
            uobj.insert("theme".into(), Value::String(norm.to_string()));
        }
        if let Some(ref raw_lht) = patch.last_host_theme {
            let norm = validate_pref_last_host_theme(raw_lht)?;
            uobj.insert("last_host_theme".into(), Value::String(norm.to_string()));
        }
    }

    if let Some(ct) = patch.compact_threshold {
        if !(10_000..=2_000_000).contains(&ct) {
            return Err("compact_threshold out of range".into());
        }
        ensure_object(&mut root_obj, "context")
            .insert("compact_threshold".into(), serde_json::json!(ct));
    }

    let mut payload =
        serde_json::to_string_pretty(&Value::Object(root_obj)).map_err(|e| e.to_string())?;
    payload.push('\n');

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".settings.json.tmp.{}.{seq}", std::process::id()));
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .custom_flags(UNIX_O_NOFOLLOW)
        .open(&tmp_path)
        .map_err(|e| format!("create tmp failed: {e}"))?;
    if let Err(e) = f
        .set_permissions(fs::Permissions::from_mode(0o600))
        .and_then(|_| f.write_all(payload.as_bytes()))
        .and_then(|_| f.sync_all())
    {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("write failed: {e}"));
    }
    drop(f);
    if let Err(e) = fs::rename(&tmp_path, target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("rename failed: {e}"));
    }
    Ok(())
}

pub type SettingsSignature = (
    String,
    Option<(i128, u64, u64)>,
    Option<String>,
    Option<(u64, u64)>,
);

static NEXT_WATCHER_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub struct SettingsWatcher {
    watcher_id: u64,
    explicit_path: Option<String>,
    plugin_data_dir: Option<PathBuf>,
    last_path: Option<PathBuf>,
    last_sig: Option<(i128, u64, u64)>,
    generation: u64,
    cached: Arc<Settings>,
}

impl SettingsWatcher {
    pub fn new(explicit_path: Option<String>) -> Self {
        Self::new_with_plugin_data(explicit_path, None)
    }

    pub fn new_with_plugin_data(
        explicit_path: Option<String>,
        plugin_data_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            watcher_id: NEXT_WATCHER_ID.fetch_add(1, Ordering::Relaxed),
            explicit_path,
            plugin_data_dir,
            last_path: None,
            last_sig: None,
            generation: 0,
            cached: Arc::new(Settings::default()),
        }
    }

    pub fn target_path(&self) -> Option<PathBuf> {
        resolve_settings_path_with_plugin_data(
            self.explicit_path.as_deref(),
            self.plugin_data_dir.as_deref(),
        )
    }

    pub fn settings_signature(&mut self) -> SettingsSignature {
        let cfg = self.current();
        let err_scope = cfg
            .settings_error
            .as_ref()
            .map(|_| (self.watcher_id, cfg.generation));
        (
            cfg.source_path.clone(),
            self.last_sig,
            cfg.settings_error.clone(),
            err_scope,
        )
    }

    fn retain_with_error(&self, keep_prev: bool, path: &Path, err: &str) -> Settings {
        let mut kept = if keep_prev {
            (*self.cached).clone()
        } else {
            Settings::default()
        };
        kept.generation = self.generation;
        kept.source_path = path.to_string_lossy().into_owned();
        kept.settings_error = Some(err.to_string());
        kept
    }

    pub fn current(&mut self) -> Arc<Settings> {
        let Some(path) = self.target_path() else {
            if self.last_path.is_some() || self.last_sig.is_some() {
                self.generation += 1;
                self.last_path = None;
                self.last_sig = None;
                self.cached = Arc::new(Settings {
                    generation: self.generation,
                    ..Settings::default()
                });
            }
            return Arc::clone(&self.cached);
        };

        let sig = match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.file_type().is_symlink() && meta.file_type().is_file() => (
                (meta.mtime() as i128) * 1_000_000_000 + (meta.mtime_nsec() as i128),
                meta.size(),
                meta.ino(),
            ),
            Ok(_) => {
                let keep = self.last_sig.is_some() && self.last_path.as_ref() == Some(&path);
                self.generation += 1;
                self.last_path = Some(path.clone());
                self.cached = Arc::new(self.retain_with_error(keep, &path, "read_error"));
                return Arc::clone(&self.cached);
            }
            Err(_) => {
                if self.last_path.as_ref() != Some(&path) || self.last_sig.is_some() {
                    self.generation += 1;
                    self.last_path = Some(path.clone());
                    self.last_sig = None;
                    self.cached = Arc::new(Settings {
                        generation: self.generation,
                        source_path: path.to_string_lossy().into_owned(),
                        ..Settings::default()
                    });
                }
                return Arc::clone(&self.cached);
            }
        };

        if self.last_path.as_ref() == Some(&path) && self.last_sig == Some(sig) {
            return Arc::clone(&self.cached);
        }

        self.generation += 1;
        let had_good = self.last_sig.is_some() && self.last_path.as_ref() == Some(&path);
        self.last_path = Some(path.clone());
        self.last_sig = Some(sig);

        let parsed = match read_regular_file_bounded(&path, MAX_CONFIG_BYTES) {
            Ok(txt) => match serde_json::from_str::<Value>(&txt) {
                Ok(val) if val.is_object() => {
                    parse_settings_value(&val, &path.to_string_lossy(), self.generation)
                }
                _ => self.retain_with_error(had_good, &path, "invalid_json"),
            },
            Err(_) => self.retain_with_error(had_good, &path, "read_error"),
        };
        self.cached = Arc::new(parsed);
        Arc::clone(&self.cached)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;
    use std::os::unix::fs::symlink;

    #[test]
    fn read_line_bounded_drains_oversized_without_oom_and_recovers() {
        let big = format!("{}\n{{\"ok\":true}}\n", "x".repeat(256));
        let mut reader = BufReader::new(big.as_bytes());
        let mut buf = Vec::new();
        match read_line_bounded(&mut reader, &mut buf, 64).unwrap() {
            BoundedLine::Oversized(n) => assert_eq!(n, 257),
            other => panic!("expected Oversized, got {other:?}"),
        }
        assert!(buf.len() <= 65);
        match read_line_bounded(&mut reader, &mut buf, 64).unwrap() {
            BoundedLine::Line(n) => {
                assert_eq!(n, 12);
                assert_eq!(&buf, b"{\"ok\":true}\n");
            }
            other => panic!("expected Line, got {other:?}"),
        }
        assert_eq!(
            read_line_bounded(&mut reader, &mut buf, 64).unwrap(),
            BoundedLine::Eof
        );
    }

    #[test]
    fn read_regular_file_bounded_rejects_symlinks_and_oversized() {
        let td = tempfile::tempdir().unwrap();
        let real = td.path().join("real.json");
        fs::write(&real, "{\"a\":1}").unwrap();
        assert_eq!(read_regular_file_bounded(&real, 64).unwrap(), "{\"a\":1}");

        let link = td.path().join("link.json");
        symlink(&real, &link).unwrap();
        assert!(read_regular_file_bounded(&link, 64).is_err());

        let big = td.path().join("big.json");
        fs::write(&big, "x".repeat(128)).unwrap();
        assert!(read_regular_file_bounded(&big, 64).is_err());
    }

    #[test]
    fn settings_signature_reuses_valid_across_watchers_and_isolates_retained_errors() {
        let td = tempfile::tempdir().unwrap();
        let cfg_path = td.path().join("settings.json");
        fs::write(&cfg_path, r#"{"context":{"compact_threshold":123000}}"#).unwrap();

        let mut fg = SettingsWatcher::new(Some(cfg_path.to_string_lossy().into_owned()));
        let mut bg = SettingsWatcher::new(Some(cfg_path.to_string_lossy().into_owned()));
        assert_eq!(fg.settings_signature(), bg.settings_signature());

        fs::write(&cfg_path, "{invalid json").unwrap();
        let fg_err = fg.current();
        let mut bg_fresh = SettingsWatcher::new(Some(cfg_path.to_string_lossy().into_owned()));
        let bg_err = bg_fresh.current();
        assert_eq!(fg_err.context.compact_threshold, 123000);
        assert_eq!(bg_err.context.compact_threshold, 360000);
        assert_ne!(fg.settings_signature(), bg_fresh.settings_signature());
    }

    fn assert_matches_schema(val: &Value, schema: &Value, path: &str) {
        let Some(so) = schema.as_object() else { return };
        if let Some(expected_const) = so.get("const") {
            assert_eq!(
                val, expected_const,
                "{path}: expected const {expected_const}"
            );
        }
        if let Some(Value::Array(enums)) = so.get("enum") {
            assert!(
                enums.iter().any(|e| e == val),
                "{path}: value {val} not in enum {enums:?}"
            );
        }
        match so.get("type").and_then(Value::as_str) {
            Some("object") => {
                let obj = val
                    .as_object()
                    .unwrap_or_else(|| panic!("{path}: expected object"));
                let props = so.get("properties").and_then(Value::as_object);
                let addl = so.get("additionalProperties");
                if let Some(Value::Array(req)) = so.get("required") {
                    for k in req.iter().filter_map(Value::as_str) {
                        assert!(obj.contains_key(k), "{path}: missing required key {k}");
                    }
                }
                for (k, v) in obj {
                    let child_path = format!("{path}.{k}");
                    if let Some(prop_schema) = props.and_then(|p| p.get(k)) {
                        assert_matches_schema(v, prop_schema, &child_path);
                    } else if let Some(addl_schema) = addl {
                        if addl_schema == &Value::Bool(false) {
                            panic!("{child_path}: unexpected property");
                        } else if addl_schema.is_object() {
                            assert_matches_schema(v, addl_schema, &child_path);
                        }
                    }
                }
            }
            Some("array") => {
                let arr = val
                    .as_array()
                    .unwrap_or_else(|| panic!("{path}: expected array"));
                if let Some(item_schema) = so.get("items") {
                    for (idx, item) in arr.iter().enumerate() {
                        assert_matches_schema(item, item_schema, &format!("{path}[{idx}]"));
                    }
                }
            }
            Some("boolean") => assert!(val.is_boolean(), "{path}: expected boolean"),
            Some("string") => assert!(val.is_string(), "{path}: expected string"),
            Some("integer") => {
                let n = val
                    .as_i64()
                    .unwrap_or_else(|| panic!("{path}: expected integer"));
                if let Some(min) = so.get("minimum").and_then(Value::as_i64) {
                    assert!(n >= min, "{path}: {n} < {min}");
                }
                if let Some(max) = so.get("maximum").and_then(Value::as_i64) {
                    assert!(n <= max, "{path}: {n} > {max}");
                }
            }
            Some("number") => {
                let n = val
                    .as_f64()
                    .unwrap_or_else(|| panic!("{path}: expected number"));
                if let Some(min) = so.get("minimum").and_then(Value::as_f64) {
                    assert!(n >= min, "{path}: {n} < {min}");
                }
                if let Some(ex_min) = so.get("exclusiveMinimum").and_then(Value::as_f64) {
                    assert!(n > ex_min, "{path}: {n} <= {ex_min}");
                }
                if let Some(max) = so.get("maximum").and_then(Value::as_f64) {
                    assert!(n <= max, "{path}: {n} > {max}");
                }
            }
            _ => {}
        }
    }

    #[test]
    fn settings_schema_covers_example_saved_and_handoff_configs() {
        let schema: Value =
            serde_json::from_str(include_str!("../../settings.schema.json")).unwrap();
        let example: Value =
            serde_json::from_str(include_str!("../../settings.example.json")).unwrap();

        let top_props = schema["properties"].as_object().unwrap();
        assert!(top_props.contains_key("ui"));
        assert!(top_props.contains_key("allow_auto_handoff"));
        let ctx_props = schema["properties"]["context"]["properties"]
            .as_object()
            .unwrap();
        assert!(ctx_props.contains_key("allow_auto_handoff"));
        assert!(ctx_props.contains_key("auto_handoff"));

        assert_matches_schema(&example, &schema, "example");
        let parsed_example = parse_settings_value(&example, "settings.example.json", 1);
        assert_eq!(parsed_example.ui.allow_auto_handoff, Some(false));
        assert_eq!(parsed_example.ui.theme, "system");

        let td = tempfile::tempdir().unwrap();
        let cfg_path = td.path().join("settings.json");
        update_settings_file_atomic(
            &cfg_path,
            &SettingsPatch {
                lang: Some("zh-CN".into()),
                currency_code: Some("CNY".into()),
                fx_rate: Some(7.25),
                poll_interval_sec: Some(0),
                bg_poll_interval_sec: Some(-1),
                allow_auto_handoff: Some(true),
                compact_threshold: Some(330_000),
                theme: Some("auto".into()),
                last_host_theme: Some("light".into()),
            },
        )
        .unwrap();
        let saved: Value = serde_json::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
        for key in saved.as_object().unwrap().keys() {
            assert!(top_props.contains_key(key), "missing key {key}");
        }
        assert_matches_schema(&saved, &schema, "saved");
        assert_eq!(saved["ui"]["theme"], "system");

        let user_aliases = serde_json::json!({
            "allow_auto_handoff": true,
            "context": { "allow_auto_handoff": false, "auto_handoff": true },
            "ui": {
                "poll_interval_sec": 10,
                "bg_poll_interval_sec": 60,
                "allow_auto_handoff": false,
                "theme": "dark",
                "last_host_theme": "dark"
            }
        });
        assert_matches_schema(&user_aliases, &schema, "user_aliases");
    }

    #[test]
    fn allow_auto_handoff_alias_precedence_and_canonical_save() {
        let ui_wins = serde_json::json!({
            "allow_auto_handoff": false,
            "context": { "allow_auto_handoff": false, "auto_handoff": false },
            "ui": { "allow_auto_handoff": true }
        });
        assert_eq!(
            parse_settings_value(&ui_wins, "test", 1)
                .ui
                .allow_auto_handoff,
            Some(true)
        );

        let ctx_allow_wins = serde_json::json!({
            "allow_auto_handoff": true,
            "context": { "allow_auto_handoff": false, "auto_handoff": true }
        });
        assert_eq!(
            parse_settings_value(&ctx_allow_wins, "test", 1)
                .ui
                .allow_auto_handoff,
            Some(false)
        );

        let ctx_auto_wins = serde_json::json!({
            "allow_auto_handoff": true,
            "context": { "auto_handoff": false }
        });
        assert_eq!(
            parse_settings_value(&ctx_auto_wins, "test", 1)
                .ui
                .allow_auto_handoff,
            Some(false)
        );

        let root_fallback = serde_json::json!({ "allow_auto_handoff": false });
        assert_eq!(
            parse_settings_value(&root_fallback, "test", 1)
                .ui
                .allow_auto_handoff,
            Some(false)
        );

        let invalid_ui = serde_json::json!({
            "ui": { "allow_auto_handoff": "false" },
            "context": { "allow_auto_handoff": true, "auto_handoff": true },
            "allow_auto_handoff": true
        });
        assert_eq!(
            parse_settings_value(&invalid_ui, "test", 1)
                .ui
                .allow_auto_handoff,
            Some(false)
        );

        let td = tempfile::tempdir().unwrap();
        let cfg_path = td.path().join("settings.json");
        fs::write(&cfg_path, r#"{"context":{"auto_handoff":false}}"#).unwrap();
        update_settings_file_atomic(
            &cfg_path,
            &SettingsPatch {
                allow_auto_handoff: Some(true),
                ..SettingsPatch::default()
            },
        )
        .unwrap();
        let reloaded = load_settings_once(Some(cfg_path.to_str().unwrap()));
        assert_eq!(reloaded.ui.allow_auto_handoff, Some(true));
        let disk: Value = serde_json::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
        assert_eq!(disk["ui"]["allow_auto_handoff"], Value::Bool(true));
    }
}
