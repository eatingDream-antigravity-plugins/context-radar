//! SWR snapshot cache, pre-split SSR HTML template cache (via `agy-mcp-kit`), and UI settings/grant attachment.

use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::engine::grants::{GrantFileSignature, PanelPrefs, RelayGrantStore};
use crate::engine::telemetry::{
    compute_snapshot_digest, now_epoch_ms, now_epoch_sec, OverviewSnapshot, TelemetryEngine,
    UiSettingsSnapshot,
};
use crate::kit::html_boot::{serialize_boot_json, CompiledTemplate};
use crate::ledger::dir_scan::{DirPollDelta, DiskActivitySig};
use crate::settings::{abbreviate_home_path, expand_tilde, SettingsSignature, PANEL_HTML_ENV};

pub(crate) const MAX_HTML_BYTES: usize = 10 * 1024 * 1024;
pub(crate) const BOOT_MARKER: &str = "/*__CONTEXT_RADAR_BOOT__*/";
/// Short burst-coalescing TTL paired with live disk-activity validation.
pub const SWR_STALE_TTL: Duration = Duration::from_millis(150);
/// Non-blocking `resources/read` reuses warm SWR within 30s when inputs are unchanged.
pub const RESOURCE_SWR_TTL: Duration = Duration::from_secs(30);
#[cfg(not(test))]
pub(crate) const KEEP_FRESH_INTERVAL: Duration = Duration::from_secs(15);
/// Rendered SSR panel HTML carries a `bootTs` timestamp; never serve a copy older than 250ms.
pub(crate) const PANEL_BOOT_TTL: Duration = Duration::from_millis(250);
/// Conditional polls can reuse a snapshot until a known transition or this safety limit.
pub(crate) const POLL_CACHE_MAX_AGE: Duration = Duration::from_secs(15);

pub fn default_panel_html_path() -> PathBuf {
    if let Ok(ov) = env::var(PANEL_HTML_ENV) {
        let trimmed = ov.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(expand_tilde(trimmed));
        }
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(root) = exe.parent().and_then(Path::parent) {
            let cand = root.join("panel").join("dist").join("panel.html");
            if cand.is_file() {
                return cand;
            }
        }
    }
    PathBuf::from("panel").join("dist").join("panel.html")
}

#[derive(Debug, Clone)]
pub(crate) struct CompiledPanelPair {
    pub(crate) dark: CompiledTemplate,
    pub(crate) light: CompiledTemplate,
}

#[derive(Clone)]
struct HtmlCache {
    path: PathBuf,
    mtime_ns: i128,
    size: u64,
    templates: Arc<CompiledPanelPair>,
}

#[derive(Clone)]
pub(crate) struct RenderedPanelCache {
    pub(crate) path: PathBuf,
    pub(crate) mtime_ns: i128,
    pub(crate) size: u64,
    pub(crate) digest: String,
    pub(crate) stale: bool,
    pub(crate) rendered_at: Instant,
    pub(crate) html: String,
}

#[derive(PartialEq, Eq, Clone)]
pub(crate) struct SnapshotInputs {
    pub(crate) disk: DiskActivitySig,
    pub(crate) grants: Option<GrantFileSignature>,
    pub(crate) settings_sig: SettingsSignature,
}

impl SnapshotInputs {
    pub(crate) fn capture_with_delta(
        engine: &mut TelemetryEngine,
        grants: &RelayGrantStore,
    ) -> (Self, DirPollDelta) {
        let delta = engine.ledger.poll_dir();
        let inputs = Self {
            disk: engine.ledger.disk_activity_sig(),
            grants: grants.disk_signature(),
            settings_sig: engine.rates.watcher.settings_signature(),
        };
        (inputs, delta)
    }

    #[cfg(test)]
    pub(crate) fn capture(engine: &mut TelemetryEngine, grants: &RelayGrantStore) -> Self {
        Self::capture_with_delta(engine, grants).0
    }
}

pub(crate) struct CachedDefaultSnap {
    pub(crate) snap: Arc<OverviewSnapshot>,
    pub(crate) built_at: Instant,
    pub(crate) inputs: SnapshotInputs,
}

pub(crate) struct SwrHub {
    pub(crate) cached: RwLock<Option<CachedDefaultSnap>>,
    html: RwLock<Option<HtmlCache>>,
    pub(crate) rendered_panel: RwLock<Option<RenderedPanelCache>>,
    pub(crate) worker: Mutex<Option<JoinHandle<()>>>,
    pub(crate) stop_mu: Mutex<bool>,
    pub(crate) stop_cv: Condvar,
}

impl SwrHub {
    pub(crate) fn new() -> Self {
        Self {
            cached: RwLock::new(None),
            html: RwLock::new(None),
            rendered_panel: RwLock::new(None),
            worker: Mutex::new(None),
            stop_mu: Mutex::new(false),
            stop_cv: Condvar::new(),
        }
    }

    #[cfg(not(test))]
    pub(crate) fn wait_stop(&self, timeout: Duration) -> bool {
        let Ok(guard) = self.stop_mu.lock() else {
            return true;
        };
        if *guard {
            return true;
        }
        let (guard, _) = self
            .stop_cv
            .wait_timeout_while(guard, timeout, |stopped| !*stopped)
            .unwrap_or_else(|e| e.into_inner());
        *guard
    }

    pub(crate) fn valid_snapshot(
        &self,
        inputs: &SnapshotInputs,
        lang: &str,
        max_age: Duration,
        now: f64,
    ) -> Option<Arc<OverviewSnapshot>> {
        let guard = self.cached.read().ok()?;
        let cached = guard.as_ref()?;
        (cached.built_at.elapsed() < max_age
            && now < cached.snap.refresh_at
            && cached.snap.lang == lang
            && &cached.inputs == inputs)
            .then(|| Arc::clone(&cached.snap))
    }

    pub(crate) fn put_cached(
        &self,
        snap: Arc<OverviewSnapshot>,
        inputs: SnapshotInputs,
        built_at: Instant,
    ) {
        if now_epoch_sec() >= snap.refresh_at {
            return;
        }
        if let Ok(mut guard) = self.cached.write() {
            if guard
                .as_ref()
                .is_none_or(|cached| cached.built_at <= built_at)
            {
                *guard = Some(CachedDefaultSnap {
                    snap,
                    inputs,
                    built_at,
                });
            }
        }
    }

    pub(crate) fn get_rendered_panel(
        &self,
        path: &Path,
        mtime_ns: i128,
        size: u64,
        digest: &str,
        stale: bool,
    ) -> Option<String> {
        let g = self.rendered_panel.read().ok()?;
        let c = g.as_ref()?;
        (c.path == path
            && c.mtime_ns == mtime_ns
            && c.size == size
            && c.digest == digest
            && c.stale == stale
            && c.rendered_at.elapsed() < PANEL_BOOT_TTL)
            .then(|| c.html.clone())
    }

    pub(crate) fn put_rendered_panel(&self, entry: RenderedPanelCache) {
        if let Ok(mut g) = self.rendered_panel.write() {
            *g = Some(entry);
        }
    }

    pub(crate) fn load_html(
        &self,
        path: &Path,
    ) -> Result<(Arc<CompiledPanelPair>, i128, u64), String> {
        let meta = fs::metadata(path)
            .map_err(|e| format!("Failed to stat panel HTML {}: {e}", path.display()))?;
        if !meta.file_type().is_file() {
            return Err(format!(
                "panel.html is not a regular file: {}",
                path.display()
            ));
        }
        let mtime_ns = (meta.mtime() as i128) * 1_000_000_000 + (meta.mtime_nsec() as i128);
        let size = meta.size();
        if size > MAX_HTML_BYTES as u64 {
            return Err("panel.html exceeds 10 MiB MCP App resource limit".to_string());
        }
        if let Ok(g) = self.html.read() {
            if let Some(ref c) = *g {
                if c.path == path && c.mtime_ns == mtime_ns && c.size == size {
                    return Ok((Arc::clone(&c.templates), mtime_ns, size));
                }
            }
        }
        let file = File::open(path)
            .map_err(|e| format!("Failed to read panel HTML {}: {e}", path.display()))?;
        let mut html = String::new();
        file.take((MAX_HTML_BYTES + 1) as u64)
            .read_to_string(&mut html)
            .map_err(|e| format!("Failed to read panel HTML {}: {e}", path.display()))?;
        if html.len() > MAX_HTML_BYTES {
            return Err("panel.html exceeds 10 MiB MCP App resource limit".to_string());
        }
        let light_html = apply_ssr_light_theme(&html);
        let templates = Arc::new(CompiledPanelPair {
            dark: CompiledTemplate::from_html(&html, BOOT_MARKER),
            light: CompiledTemplate::from_html(&light_html, BOOT_MARKER),
        });
        if let Ok(mut g) = self.html.write() {
            *g = Some(HtmlCache {
                path: path.to_path_buf(),
                mtime_ns,
                size,
                templates: Arc::clone(&templates),
            });
        }
        if let Ok(mut rp) = self.rendered_panel.write() {
            *rp = None;
        }
        Ok((templates, mtime_ns, size))
    }

    pub(crate) fn backdate_cached(&self, age: Duration) {
        if let Ok(mut g) = self.cached.write() {
            if let Some(ref mut c) = *g {
                if let Some(earlier) = Instant::now().checked_sub(age) {
                    c.built_at = earlier;
                }
            }
        }
        if let Ok(mut rp) = self.rendered_panel.write() {
            *rp = None;
        }
    }

    pub(crate) fn shutdown(&self) {
        if let Ok(mut stopped) = self.stop_mu.lock() {
            *stopped = true;
            self.stop_cv.notify_all();
        }
        if let Ok(mut w) = self.worker.lock() {
            if let Some(handle) = w.take() {
                let _ = handle.join();
            }
        }
    }
}

pub(crate) fn build_ui_settings_view(
    engine: &mut TelemetryEngine,
    grants: &mut RelayGrantStore,
) -> (
    PanelPrefs,
    UiSettingsSnapshot,
    Option<String>,
    Option<String>,
) {
    let cfg = engine.rates.current_settings();
    let grant_prefs = grants.get_settings();
    let eff_allow = cfg
        .ui
        .allow_auto_handoff
        .unwrap_or(grant_prefs.allow_auto_handoff);
    let eff_lang = if !cfg.lang.is_empty() {
        cfg.lang.clone()
    } else {
        grant_prefs.lang.clone()
    };
    let currency_code = if cfg.pricing.currency_configured && !cfg.pricing.currency_code.is_empty()
    {
        cfg.pricing.currency_code.clone()
    } else {
        "auto".to_string()
    };
    let (fx_rate, _) = engine.rates.get_fx_rate();
    let prefs = PanelPrefs {
        allow_auto_handoff: eff_allow,
        lang: eff_lang.clone(),
    };
    let ui_snap = UiSettingsSnapshot {
        lang: if eff_lang.is_empty() {
            "auto".to_string()
        } else {
            eff_lang
        },
        currency_code,
        fx_rate: (fx_rate * 10000.0).round() / 10000.0,
        poll_interval_sec: cfg.ui.poll_interval_sec,
        bg_poll_interval_sec: cfg.ui.bg_poll_interval_sec,
        allow_auto_handoff: eff_allow,
        compact_threshold: cfg.context.compact_threshold,
        theme: cfg.ui.theme.clone(),
        last_host_theme: cfg.ui.last_host_theme.clone(),
    };
    let path_str = if !cfg.source_path.is_empty() {
        Some(abbreviate_home_path(Path::new(&cfg.source_path)))
    } else {
        engine
            .rates
            .watcher
            .target_path()
            .map(|p| abbreviate_home_path(&p))
    };
    (prefs, ui_snap, path_str, cfg.settings_error.clone())
}

pub(crate) fn attach_grant_and_rehash_inner(
    engine: &mut TelemetryEngine,
    grants: &mut RelayGrantStore,
    snap: &mut OverviewSnapshot,
    scope_cid: Option<&str>,
    scope_ws_override: Option<&str>,
) {
    let (settings, ui_settings, settings_path, settings_error) =
        build_ui_settings_view(engine, grants);
    snap.settings = Some(settings.clone());
    snap.ui_settings = Some(ui_settings);
    snap.settings_path = settings_path;
    snap.settings_error = settings_error;
    snap.pending_grant = None;

    let daemon_ws = engine.effective_daemon_workspace();
    let eff_ws = scope_ws_override
        .filter(|s| !s.trim().is_empty())
        .or(daemon_ws.as_deref());

    if let Some(mut pending) = grants.get_pending_grant_scoped(scope_cid, eff_ws, None) {
        if let Some(deadline) = pending.display_until() {
            snap.refresh_at = snap.refresh_at.min(deadline);
        }
        let cid = pending.conversation_id.clone();
        let mut telemetry_ok = true;
        let mut valid = true;
        if !cid.is_empty() && !pending.claimed {
            match engine.try_get_turn_and_checkpoint_counts(&cid) {
                Ok((cur_turns, cur_ckpts)) => {
                    valid = cur_ckpts <= pending.created_checkpoints
                        && (pending.created_turns == 0
                            || cur_turns.saturating_sub(pending.created_turns) <= 4);
                }
                Err(_) => {
                    telemetry_ok = false;
                }
            }
        }
        if valid {
            let live_subs = if !cid.is_empty() {
                match engine.try_get_running_subagent_count(&cid, None) {
                    Ok(n) => Some(n),
                    Err(_) => {
                        telemetry_ok = false;
                        None
                    }
                }
            } else {
                Some(0)
            };
            pending.running_subagent_count = live_subs;
            pending.allow_auto_handoff = Some(settings.allow_auto_handoff && telemetry_ok);
            snap.pending_grant = Some(pending);
        }
    }
    snap.digest = compute_snapshot_digest(snap);
}

pub(crate) fn effective_theme(theme: &str, last_host_theme: &str) -> &'static str {
    let raw = if theme == "system" {
        last_host_theme
    } else {
        theme
    };
    if raw == "light" {
        "light"
    } else {
        "dark"
    }
}

fn apply_ssr_light_theme(html: &str) -> String {
    html.replacen(
        "style=\"background:#0B0D12;color-scheme:dark\"",
        "data-theme=\"light\" style=\"background:#F8FAFD;color-scheme:light\"",
        1,
    )
    .replacen(
        "<meta name=\"color-scheme\" content=\"dark\">",
        "<meta name=\"color-scheme\" content=\"light\">",
        1,
    )
    .replacen(
        "<body style=\"background:#0B0D12\">",
        "<body style=\"background:#F8FAFD\">",
        1,
    )
}

pub(crate) fn inject_boot_html(
    templates: &CompiledPanelPair,
    boot_val: &Value,
    eff_theme: &str,
) -> String {
    let tpl = if eff_theme == "light" {
        &templates.light
    } else {
        &templates.dark
    };
    if !tpl.has_placeholder() {
        return tpl.render_with_boot("");
    }
    let script_assign = format!(
        "window.__CONTEXT_RADAR_BOOT__={};",
        serialize_boot_json(boot_val)
    );
    tpl.render_with_boot(&script_assign)
}

pub(crate) fn render_and_cache_panel_boot(
    hub: &SwrHub,
    panel_path: PathBuf,
    templates: &CompiledPanelPair,
    mtime_ns: i128,
    size: u64,
    snap: &OverviewSnapshot,
) -> String {
    let rendered_at = Instant::now();
    let mut boot_val = serde_json::to_value(snap).unwrap_or(Value::Null);
    if let Some(obj) = boot_val.as_object_mut() {
        obj.insert("bootTs".to_string(), json!(now_epoch_ms()));
    }
    let eff_theme = snap
        .ui_settings
        .as_ref()
        .map_or("dark", |u| effective_theme(&u.theme, &u.last_host_theme));
    let rendered = inject_boot_html(templates, &boot_val, eff_theme);
    hub.put_rendered_panel(RenderedPanelCache {
        path: panel_path,
        mtime_ns,
        size,
        digest: snap.digest.clone(),
        stale: false,
        rendered_at,
        html: rendered.clone(),
    });
    rendered
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::rates::RateTable;
    use crate::rpc::protocol::{McpDaemon, PROTOCOL_VERSION};
    use crate::rpc::tools::{APP_MIME, HANDOFF_URI, PANEL_URI};
    use crate::settings::SettingsWatcher;
    use std::thread;

    const APPS_EXTENSION: &str = crate::kit::mcp_protocol::UI_EXTENSION;

    fn daemon(root: &Path) -> McpDaemon {
        let engine = TelemetryEngine::new(
            Some(root.to_path_buf()),
            Some(RateTable::new(
                SettingsWatcher::new(Some("none".into())),
                None,
                None,
            )),
            Some(None),
        );
        let grants = RelayGrantStore::new(root.join("plugin/relay_grants.json"));
        McpDaemon::new(Some(engine), Some(grants), None)
    }

    fn extract_boot_json(html: &str) -> Value {
        let marker = "window.__CONTEXT_RADAR_BOOT__=";
        let start = html.find(marker).expect("boot assignment missing") + marker.len();
        serde_json::Deserializer::from_str(&html[start..])
            .into_iter::<Value>()
            .next()
            .expect("boot json missing")
            .expect("boot json must parse")
    }

    #[test]
    fn cached_overview_expires_when_pending_grant_expires() {
        let root = tempfile::tempdir().unwrap();
        let mut server = daemon(root.path());
        let grant = server
            .grants
            .create_grant("Keep state", "Resume", true, "", 0, 0, "handoff", "", "")
            .unwrap();
        let built = server
            .handle_request(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": { "name": "context_radar_overview", "arguments": {} }
            }))
            .unwrap();
        let snapshot = &built["result"]["structuredContent"];
        assert_eq!(snapshot["pending_grant"]["grant_id"], grant.grant_id);

        let inputs = SnapshotInputs::capture(&mut server.engine, &server.grants);
        let lang = snapshot["lang"].as_str().unwrap();
        let deadline = grant.created_at + grant.ttl_sec;
        assert!(server
            .swr
            .valid_snapshot(&inputs, lang, POLL_CACHE_MAX_AGE, deadline - 1.0)
            .is_some());
        assert!(server
            .swr
            .valid_snapshot(&inputs, lang, POLL_CACHE_MAX_AGE, deadline)
            .is_none());
    }

    #[test]
    fn unchanged_poll_reuses_valid_snapshot_and_rebuilds_after_invalidation() {
        let root = tempfile::tempdir().unwrap();
        let mut server = daemon(root.path());
        let overview = |server: &mut McpDaemon, args: Value| {
            server
                .handle_request(&json!({
                    "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": { "name": "context_radar_overview", "arguments": args }
                }))
                .unwrap()["result"]["structuredContent"]
                .clone()
        };

        let initial = overview(&mut server, json!({}));
        let digest = initial["digest"].as_str().unwrap();
        assert_eq!(server.engine.overview_build_count, 1);

        let changed_for_client = overview(&mut server, json!({"if_digest": "older"}));
        assert_eq!(changed_for_client["digest"], digest);
        assert_eq!(changed_for_client["unchanged"], false);
        server.backdate_swr_cache(Duration::from_secs(2));
        for _ in 0..3 {
            let poll = overview(&mut server, json!({"if_digest": digest}));
            assert_eq!(poll["unchanged"], true);
            assert_eq!(poll["digest"], digest);
            assert!(poll.get("sessions").is_none());
        }
        assert_eq!(server.engine.overview_build_count, 1);

        fs::create_dir(&server.engine.ledger.conv_dir).unwrap();
        overview(&mut server, json!({"if_digest": digest}));
        assert_eq!(server.engine.overview_build_count, 2);

        let mut other_store = RelayGrantStore::new(server.grants.path.clone());
        other_store.update_settings(Some(false)).unwrap();
        let after_grant_change = overview(&mut server, json!({"if_digest": digest}));
        assert_eq!(after_grant_change["settings"]["allow_auto_handoff"], false);
        assert_eq!(server.engine.overview_build_count, 3);

        let next_digest = after_grant_change["digest"].as_str().unwrap();
        server.backdate_swr_cache(POLL_CACHE_MAX_AGE);
        assert_eq!(
            overview(&mut server, json!({"if_digest": next_digest}))["unchanged"],
            true
        );
        assert_eq!(server.engine.overview_build_count, 4);

        overview(
            &mut server,
            json!({"if_digest": next_digest, "fresh": true}),
        );
        assert_eq!(server.engine.overview_build_count, 5);
    }

    #[test]
    fn load_html_rejects_oversized_before_reading() {
        let td = tempfile::tempdir().unwrap();
        let huge = td.path().join("huge.html");
        let f = File::create(&huge).unwrap();
        f.set_len((MAX_HTML_BYTES as u64) + 1024).unwrap();
        let hub = SwrHub::new();
        let err = hub.load_html(&huge).unwrap_err();
        assert!(err.contains("10 MiB"), "unexpected error: {err}");
    }

    #[test]
    fn panel_boot_ts_refreshes_after_250ms_and_if_hash_unchanged_is_under_100b() {
        let root = tempfile::tempdir().unwrap();
        let panel_html = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("panel")
            .join("dist")
            .join("panel.html");
        let engine = TelemetryEngine::new(
            Some(root.path().to_path_buf()),
            Some(RateTable::new(
                SettingsWatcher::new(Some("none".into())),
                None,
                None,
            )),
            Some(None),
        );
        let grants = RelayGrantStore::new(root.path().join("plugin/relay_grants.json"));
        let mut server = McpDaemon::new(Some(engine), Some(grants), Some(panel_html));

        let read_panel = |srv: &mut McpDaemon| -> String {
            let res = srv
                .handle_request(&json!({
                    "jsonrpc": "2.0", "id": 100, "method": "resources/read",
                    "params": { "uri": PANEL_URI }
                }))
                .unwrap();
            res["result"]["contents"][0]["text"]
                .as_str()
                .unwrap()
                .to_string()
        };

        let html1 = read_panel(&mut server);
        let boot1 = extract_boot_json(&html1);
        let ts1 = boot1["bootTs"]
            .as_u64()
            .expect("PANEL_URI must inject bootTs");
        assert!(ts1 > 1_000_000_000_000, "bootTs must be epoch ms: {ts1}");

        let html2 = read_panel(&mut server);
        assert_eq!(extract_boot_json(&html2)["bootTs"].as_u64().unwrap(), ts1);

        thread::sleep(Duration::from_millis(2));
        if let Ok(mut g) = server.swr.rendered_panel.write() {
            if let Some(ref mut c) = *g {
                c.rendered_at = Instant::now() - Duration::from_millis(260);
            }
        }
        let html3 = read_panel(&mut server);
        let boot3 = extract_boot_json(&html3);
        let ts3 = boot3["bootTs"].as_u64().unwrap();
        assert!(ts3 > ts1, "stale >250ms rendered_panel must refresh bootTs");

        let h_res = server
            .handle_request(&json!({
                "jsonrpc": "2.0", "id": 101, "method": "resources/read",
                "params": { "uri": HANDOFF_URI }
            }))
            .unwrap();
        let h_boot = extract_boot_json(h_res["result"]["contents"][0]["text"].as_str().unwrap());
        assert_eq!(h_boot["view"], json!("handoff"));
        assert!(h_boot.get("bootTs").is_none());

        let digest = boot3["digest"].as_str().unwrap().to_string();
        let poll = server
            .handle_request(&json!({
                "jsonrpc": "2.0", "id": 102, "method": "tools/call",
                "params": { "name": "context_radar_overview", "arguments": { "if_hash": digest } }
            }))
            .unwrap();
        let sc = &poll["result"]["structuredContent"];
        assert_eq!(sc["mode"], json!("snapshot"));
        assert_eq!(sc["unchanged"], json!(true));
        assert_eq!(sc["digest"], json!(digest));
        assert!(sc["server_ms"].is_u64());
        assert!(serde_json::to_vec(sc).unwrap().len() < 100);

        let builds_before = server.engine.overview_build_count;
        server.backdate_swr_cache(Duration::from_secs(5));
        let warm_html_5s = read_panel(&mut server);
        assert_eq!(server.engine.overview_build_count, builds_before);
        assert!(extract_boot_json(&warm_html_5s)["bootTs"]
            .as_u64()
            .is_some());

        server.backdate_swr_cache(RESOURCE_SWR_TTL + Duration::from_secs(1));
        let _ = read_panel(&mut server);
        assert_eq!(server.engine.overview_build_count, builds_before + 1);
    }

    #[test]
    fn resources_read_rewrites_byte0_ssr_theme_for_system_light_and_dark() {
        let root = tempfile::tempdir().unwrap();
        let data_root = root.path().join("antigravity");
        let plugin_dir = root.path().join("plugin");
        fs::create_dir_all(&data_root).unwrap();
        fs::create_dir_all(&plugin_dir).unwrap();
        let panel_html = root.path().join("panel.html");
        fs::write(
            &panel_html,
            "<!doctype html><html lang=\"en\" style=\"background:#0B0D12;color-scheme:dark\"><head><meta name=\"color-scheme\" content=\"dark\"></head><body style=\"background:#0B0D12\"><script type=\"module\">/*__CONTEXT_RADAR_BOOT__*/</script></body></html>",
        )
        .unwrap();

        let engine = TelemetryEngine::new_with_plugin_data(
            Some(data_root),
            Some(plugin_dir.clone()),
            None,
            Some(None),
        );
        let grants = RelayGrantStore::new(plugin_dir.join("relay_grants.json"));
        let mut server = McpDaemon::new(Some(engine), Some(grants), Some(panel_html));
        let _ = server.handle_request(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "extensions": { APPS_EXTENSION: { "mimeTypes": [APP_MIME] } } }
            }
        }));

        let dark_res = server
            .handle_request(&json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/read", "params": { "uri": PANEL_URI } }))
            .unwrap();
        let dark_html = dark_res["result"]["contents"][0]["text"].as_str().unwrap();
        assert!(dark_html.contains("style=\"background:#0B0D12;color-scheme:dark\""));
        assert!(dark_html.contains("<meta name=\"color-scheme\" content=\"dark\">"));
        assert!(dark_html.contains("<body style=\"background:#0B0D12\">"));

        let pref_res = server
            .handle_request(&json!({
                "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                "params": { "name": "context_radar_ui_action", "arguments": { "action": "set_prefs", "theme": "system", "last_host_theme": "light" } }
            }))
            .unwrap();
        assert_eq!(pref_res["result"]["isError"], false);
        assert_eq!(
            pref_res["result"]["structuredContent"]["ui_settings"]["last_host_theme"],
            "light"
        );

        let light_res = server
            .handle_request(&json!({ "jsonrpc": "2.0", "id": 4, "method": "resources/read", "params": { "uri": PANEL_URI } }))
            .unwrap();
        let light_html = light_res["result"]["contents"][0]["text"].as_str().unwrap();
        assert!(light_html
            .contains("data-theme=\"light\" style=\"background:#F8FAFD;color-scheme:light\""));
        assert!(light_html.contains("<meta name=\"color-scheme\" content=\"light\">"));
        assert!(light_html.contains("<body style=\"background:#F8FAFD\">"));
    }

    #[test]
    fn swr_inputs_match_across_foreground_and_background_engines_after_settings_updates() {
        let root = tempfile::tempdir().unwrap();
        let data_root = root.path().join("antigravity");
        let plugin_dir = root.path().join("plugin");
        fs::create_dir_all(&data_root).unwrap();
        fs::create_dir_all(&plugin_dir).unwrap();

        let mut fg_engine = TelemetryEngine::new_with_plugin_data(
            Some(data_root.clone()),
            Some(plugin_dir.clone()),
            None,
            Some(None),
        );
        let fg_grants = RelayGrantStore::new(plugin_dir.join("relay_grants.json"));

        let settings_path = plugin_dir.join("settings.json");
        fs::write(&settings_path, r#"{"fx_rate": 7.1}"#).unwrap();
        let gen1 = fg_engine.rates.current_settings().generation;
        thread::sleep(Duration::from_millis(5));
        fs::write(&settings_path, r#"{"fx_rate": 7.25}"#).unwrap();
        let gen2 = fg_engine.rates.current_settings().generation;
        assert!(gen2 > gen1);

        let mut bg_engine = TelemetryEngine::new_with_plugin_data(
            Some(data_root),
            Some(plugin_dir.clone()),
            None,
            None,
        );
        let bg_grants = RelayGrantStore::new(plugin_dir.join("relay_grants.json"));
        assert!(
            SnapshotInputs::capture(&mut fg_engine, &fg_grants)
                == SnapshotInputs::capture(&mut bg_engine, &bg_grants)
        );
    }
}
