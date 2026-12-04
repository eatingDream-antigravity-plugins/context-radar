//! Atomic `0600` + `flock` relay grant store with mtime/size cache, scoping, and single-use anti-replay.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::engine::grants::{
    build_compact_command_with_note_for_lang, build_handoff_prompt_for_lang, clip_utf8_bytes,
    is_acp_proxy_active, now_sec, random_hex_16, sanitize_compact_status, workspaces_overlap,
    ActionOutcome, ClaimOutcome, PanelPrefs, RelayGrant, GRANT_PRUNE_SEC, GRANT_TTL_SEC,
    MAX_PRESERVE_POINTS_BYTES, MAX_RESUME_TASK_BYTES, MAX_TITLE_BYTES,
};
use crate::i18n::{parse_lang_tag, resolve_active_lang, Lang};
use crate::settings::{
    is_safe_id, normalize_workspace_uri, read_regular_file_bounded, AdvisoryFileLock,
    MAX_CONFIG_BYTES,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct StoreFile {
    #[serde(default)]
    settings: PanelPrefs,
    #[serde(default)]
    grants: HashMap<String, RelayGrant>,
}

pub(crate) type GrantFileSignature = (u64, u64, i128, u64);

fn file_signature(meta: &fs::Metadata) -> GrantFileSignature {
    (
        meta.dev(),
        meta.ino(),
        (meta.mtime() as i128) * 1_000_000_000 + (meta.mtime_nsec() as i128),
        meta.size(),
    )
}

fn lock_path_for(store_path: &Path) -> PathBuf {
    let mut os = store_path.as_os_str().to_os_string();
    os.push(".lock");
    PathBuf::from(os)
}

struct GrantStorage {
    lock: fn(&Path) -> io::Result<AdvisoryFileLock>,
    write: fn(&mut File, &[u8]) -> io::Result<()>,
    rename: fn(&Path, &Path) -> io::Result<()>,
}

impl Default for GrantStorage {
    fn default() -> Self {
        Self {
            lock: |p| AdvisoryFileLock::acquire(&lock_path_for(p), true),
            write: File::write_all,
            rename: |from, to| fs::rename(from, to),
        }
    }
}

pub struct RelayGrantStore {
    pub path: PathBuf,
    cache_sig: Option<GrantFileSignature>,
    storage: GrantStorage,
    cache_data: Option<StoreFile>,
}

impl RelayGrantStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            cache_sig: None,
            storage: GrantStorage::default(),
            cache_data: None,
        }
    }

    fn clear_cache(&mut self) {
        self.cache_sig = None;
        self.cache_data = None;
    }

    fn load_checked(&mut self) -> io::Result<StoreFile> {
        let meta = match fs::symlink_metadata(&self.path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                self.clear_cache();
                return Ok(StoreFile::default());
            }
            Err(err) => {
                self.clear_cache();
                return Err(err);
            }
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            self.clear_cache();
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "grant store is not a regular file",
            ));
        }
        let sig = file_signature(&meta);
        if self.cache_sig == Some(sig) {
            if let Some(ref cached) = self.cache_data {
                return Ok(cached.clone());
            }
        }
        let raw = read_regular_file_bounded(&self.path, MAX_CONFIG_BYTES)
            .inspect_err(|_| self.clear_cache())?;
        let parsed = serde_json::from_str::<StoreFile>(&raw).map_err(|err| {
            self.clear_cache();
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("corrupt grant store JSON: {err}"),
            )
        })?;
        self.cache_sig = Some(sig);
        self.cache_data = Some(parsed.clone());
        Ok(parsed)
    }

    pub(crate) fn disk_signature(&self) -> Option<GrantFileSignature> {
        fs::symlink_metadata(&self.path)
            .ok()
            .map(|meta| file_signature(&meta))
    }

    fn save(&mut self, data: &StoreFile) -> io::Result<()> {
        match fs::symlink_metadata(&self.path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "grant store is a symlink",
                ));
            }
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
        let payload = serde_json::to_vec(data)?;
        let tmp_name = format!(".grants-{}-{}.tmp", std::process::id(), random_hex_16());
        let tmp_path = self.path.with_file_name(tmp_name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp_path)?;
        let result = (|| {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
            (self.storage.write)(&mut file, &payload)?;
            file.sync_all()?;
            let sig = file_signature(&file.metadata()?);
            (self.storage.rename)(&tmp_path, &self.path)?;
            Ok(sig)
        })();
        match result {
            Ok(sig) => {
                self.cache_sig = Some(sig);
                self.cache_data = Some(data.clone());
                Ok(())
            }
            Err(err) => {
                let _ = fs::remove_file(&tmp_path);
                Err(err)
            }
        }
    }

    pub fn try_get_settings(&mut self) -> io::Result<PanelPrefs> {
        Ok(self.load_checked()?.settings)
    }

    pub fn get_settings(&mut self) -> PanelPrefs {
        match self.load_checked() {
            Ok(data) => data.settings,
            Err(_) => PanelPrefs {
                allow_auto_handoff: false,
                lang: String::new(),
            },
        }
    }

    pub fn update_settings(&mut self, allow_auto_handoff: Option<bool>) -> io::Result<PanelPrefs> {
        self.update_settings_with_lang(allow_auto_handoff, None)
    }

    pub fn update_settings_with_lang(
        &mut self,
        allow_auto_handoff: Option<bool>,
        lang: Option<&str>,
    ) -> io::Result<PanelPrefs> {
        let _lock = (self.storage.lock)(&self.path)?;
        let mut data = self.load_checked()?;
        if let Some(v) = allow_auto_handoff {
            data.settings.allow_auto_handoff = v;
        }
        if let Some(raw_lang) = lang {
            let trimmed = raw_lang.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
                data.settings.lang.clear();
            } else if let Some(parsed) = parse_lang_tag(trimmed) {
                data.settings.lang = parsed.as_str().to_string();
            }
        }
        self.save(&data)?;
        Ok(data.settings)
    }

    pub fn find_grant(&mut self, grant_id: &str) -> Option<RelayGrant> {
        self.load_checked().ok()?.grants.get(grant_id).cloned()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_grant(
        &mut self,
        preserve_points: &str,
        resume_task: &str,
        auto_fire: bool,
        conversation_id: &str,
        turns_count: usize,
        checkpoint_count: usize,
        kind: &str,
        scratch_note_path: &str,
        title: &str,
    ) -> io::Result<RelayGrant> {
        self.create_grant_scoped(
            preserve_points,
            resume_task,
            auto_fire,
            conversation_id,
            "",
            &[],
            turns_count,
            checkpoint_count,
            kind,
            scratch_note_path,
            title,
            resolve_active_lang(""),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_grant_scoped(
        &mut self,
        preserve_points: &str,
        resume_task: &str,
        auto_fire: bool,
        conversation_id: &str,
        workspace: &str,
        workspaces: &[String],
        turns_count: usize,
        checkpoint_count: usize,
        kind: &str,
        scratch_note_path: &str,
        title: &str,
        lang: Lang,
    ) -> io::Result<RelayGrant> {
        let now = now_sec();
        let _lock = (self.storage.lock)(&self.path)?;
        let mut data = self.load_checked()?;
        data.grants
            .retain(|_, g| (now - g.created_at) <= GRANT_PRUNE_SEC);

        let grant_id = random_hex_16();
        let preserve_trimmed = clip_utf8_bytes(preserve_points.trim(), MAX_PRESERVE_POINTS_BYTES);
        let resume_trimmed = clip_utf8_bytes(resume_task.trim(), MAX_RESUME_TASK_BYTES);
        let title_trimmed = clip_utf8_bytes(title.trim(), MAX_TITLE_BYTES);
        let compact_command = build_compact_command_with_note_for_lang(
            &preserve_trimmed,
            &resume_trimmed,
            scratch_note_path,
            lang,
        );
        let handoff_prompt = build_handoff_prompt_for_lang(
            conversation_id,
            &preserve_trimmed,
            &resume_trimmed,
            scratch_note_path,
            &title_trimmed,
            lang,
        );
        let entry = RelayGrant {
            grant_id: grant_id.clone(),
            kind: if kind == "compact" {
                "compact"
            } else {
                "handoff"
            }
            .to_string(),
            conversation_id: conversation_id.to_string(),
            workspace: normalize_workspace_uri(workspace),
            workspaces: workspaces
                .iter()
                .map(|w| normalize_workspace_uri(w))
                .filter(|w| !w.is_empty())
                .collect(),
            title: title_trimmed,
            created_at: now,
            ttl_sec: GRANT_TTL_SEC,
            created_turns: turns_count,
            created_checkpoints: checkpoint_count,
            auto_fire,
            claimed: false,
            claimed_at: 0.0,
            dismissed: false,
            preserve_points: preserve_trimmed,
            resume_task: resume_trimmed,
            scratch_note_path: scratch_note_path.trim().to_string(),
            compact_command,
            handoff_prompt,
            handoff_conversation_id: String::new(),
            handoff_at: 0.0,
            compact_status: String::new(),
            compact_dispatched_at: 0.0,
            acp_proxy_active: is_acp_proxy_active(),
            running_subagent_count: None,
            allow_auto_handoff: None,
        };
        data.grants.insert(grant_id, entry.clone());
        self.save(&data)?;
        Ok(entry)
    }

    pub fn get_pending_grant(&mut self, now_override: Option<f64>) -> Option<RelayGrant> {
        self.get_pending_grant_scoped(None, None, now_override)
    }

    pub fn get_pending_grant_scoped(
        &mut self,
        scope_cid: Option<&str>,
        scope_workspace: Option<&str>,
        now_override: Option<f64>,
    ) -> Option<RelayGrant> {
        let ref_now = now_override.unwrap_or_else(now_sec);
        let cid_f = scope_cid.map(str::trim).filter(|s| !s.is_empty());
        let ws_f = scope_workspace
            .map(normalize_workspace_uri)
            .filter(|s| !s.is_empty());
        let data = self.load_checked().ok()?;
        let mut cands: Vec<RelayGrant> = data
            .grants
            .values()
            .filter(|rec| {
                if rec.dismissed || !rec.display_until().is_some_and(|until| ref_now <= until) {
                    return false;
                }
                if cid_f.is_some_and(|req| rec.conversation_id != req) {
                    return false;
                }
                if let Some(ref ws_req) = ws_f {
                    let has_grant_ws = !rec.workspace.is_empty() || !rec.workspaces.is_empty();
                    if has_grant_ws {
                        if !workspaces_overlap(&rec.workspace, &rec.workspaces, ws_req) {
                            return false;
                        }
                    } else if cid_f.is_none() {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();
        cands.sort_by(|a, b| {
            b.created_at
                .partial_cmp(&a.created_at)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        cands.into_iter().next()
    }

    pub fn claim_grant(
        &mut self,
        grant_id: &str,
        current_turns: Option<usize>,
        current_checkpoints: Option<usize>,
        running_subagent_count: Option<usize>,
        require_auto_handoff: bool,
    ) -> ClaimOutcome {
        self.claim_grant_scoped(
            grant_id,
            None,
            None,
            current_turns,
            current_checkpoints,
            running_subagent_count,
            require_auto_handoff,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn claim_grant_scoped(
        &mut self,
        grant_id: &str,
        expected_cid: Option<&str>,
        expected_workspace: Option<&str>,
        current_turns: Option<usize>,
        current_checkpoints: Option<usize>,
        running_subagent_count: Option<usize>,
        require_auto_handoff: bool,
    ) -> ClaimOutcome {
        if grant_id.is_empty() {
            return ClaimOutcome::denied("missing_grant_id");
        }
        let Ok(_lock) = (self.storage.lock)(&self.path) else {
            return ClaimOutcome::denied("lock_error");
        };
        let now = now_sec();
        let Ok(mut data) = self.load_checked() else {
            return ClaimOutcome::denied("storage_error");
        };
        let allow_auto = data.settings.allow_auto_handoff;
        let Some(rec) = data.grants.get_mut(grant_id) else {
            return ClaimOutcome::denied("not_found");
        };

        if let Some(ecid) = expected_cid.map(str::trim).filter(|s| !s.is_empty()) {
            if !rec.conversation_id.is_empty() && rec.conversation_id != ecid {
                let mut d = ClaimOutcome::denied("conversation_mismatch");
                d.conversation_id = Some(rec.conversation_id.clone());
                d.workspace = Some(rec.workspace.clone());
                return d;
            }
        }
        if let Some(ews) = expected_workspace
            .map(normalize_workspace_uri)
            .filter(|s| !s.is_empty())
        {
            let has_ws = !rec.workspace.is_empty() || !rec.workspaces.is_empty();
            if has_ws && !workspaces_overlap(&rec.workspace, &rec.workspaces, &ews) {
                let mut d = ClaimOutcome::denied("workspace_mismatch");
                d.conversation_id = Some(rec.conversation_id.clone());
                d.workspace = Some(rec.workspace.clone());
                return d;
            }
        }
        if rec.claimed {
            let mut d = ClaimOutcome::denied("already_claimed");
            d.handoff_conversation_id = Some(rec.handoff_conversation_id.clone());
            return d;
        }
        if (now - rec.created_at) > rec.ttl_sec {
            return ClaimOutcome::denied("expired");
        }
        if current_checkpoints.is_some_and(|c| c > rec.created_checkpoints) {
            rec.claimed = true;
            return if self.save(&data).is_err() {
                ClaimOutcome::denied("storage_error")
            } else {
                ClaimOutcome::denied("already_compacted")
            };
        }
        if current_turns
            .is_some_and(|ct| rec.created_turns > 0 && ct.saturating_sub(rec.created_turns) > 4)
        {
            rec.claimed = true;
            return if self.save(&data).is_err() {
                ClaimOutcome::denied("storage_error")
            } else {
                ClaimOutcome::denied("session_advanced")
            };
        }
        if require_auto_handoff {
            if !allow_auto {
                return ClaimOutcome::denied("auto_handoff_disabled");
            }
            if !rec.auto_fire {
                return ClaimOutcome::denied("auto_fire_disabled");
            }
        }

        rec.claimed = true;
        rec.claimed_at = now;
        let out = ClaimOutcome {
            claimed: true,
            reason: None,
            grant_id: Some(grant_id.to_string()),
            conversation_id: Some(rec.conversation_id.clone()),
            workspace: Some(rec.workspace.clone()),
            compact_command: Some(rec.compact_command.clone()),
            handoff_prompt: Some(rec.handoff_prompt.clone()),
            handoff_conversation_id: None,
            running_subagent_count,
        };
        if self.save(&data).is_err() {
            return ClaimOutcome::denied("storage_error");
        }
        out
    }

    fn mutate_grant<F>(&mut self, grant_id: &str, f: F) -> ActionOutcome
    where
        F: FnOnce(&mut RelayGrant, &str) -> ActionOutcome,
    {
        let gid = grant_id.trim();
        if gid.is_empty() {
            return ActionOutcome::failed("missing_grant_id");
        }
        if !is_safe_id(gid) {
            return ActionOutcome::failed("invalid_grant_id");
        }
        let Ok(_lock) = (self.storage.lock)(&self.path) else {
            return ActionOutcome::failed("lock_error");
        };
        let Ok(mut data) = self.load_checked() else {
            return ActionOutcome::failed("storage_error");
        };
        let Some(rec) = data.grants.get_mut(gid) else {
            return ActionOutcome::failed("not_found");
        };
        let outcome = f(rec, gid);
        if self.save(&data).is_err() {
            return ActionOutcome::failed("storage_error");
        }
        outcome
    }

    pub fn record_relay(&mut self, grant_id: &str, handoff_cid: &str) -> ActionOutcome {
        let hcid = handoff_cid.trim();
        if !hcid.is_empty() && !is_safe_id(hcid) {
            return ActionOutcome::failed("invalid_conversation_id");
        }
        let hcid_owned = hcid.to_string();
        self.mutate_grant(grant_id, |rec, gid| {
            rec.claimed = true;
            rec.handoff_conversation_id = hcid_owned.clone();
            rec.handoff_at = now_sec();
            ActionOutcome {
                ok: true,
                reason: None,
                grant_id: Some(gid.to_string()),
                handoff_conversation_id: Some(hcid_owned),
            }
        })
    }

    pub fn record_compact(&mut self, grant_id: &str, status: &str) -> ActionOutcome {
        let Some(clean_status) = sanitize_compact_status(status) else {
            return ActionOutcome::failed("invalid_status");
        };
        self.mutate_grant(grant_id, |rec, gid| {
            rec.claimed = true;
            if rec.claimed_at <= 0.0 {
                rec.claimed_at = now_sec();
            }
            rec.compact_status = clean_status.clone();
            rec.compact_dispatched_at = now_sec();
            ActionOutcome {
                ok: true,
                reason: Some(clean_status),
                grant_id: Some(gid.to_string()),
                handoff_conversation_id: None,
            }
        })
    }

    pub fn dismiss_grant(&mut self, grant_id: &str) -> ActionOutcome {
        self.mutate_grant(grant_id, |rec, gid| {
            rec.dismissed = true;
            ActionOutcome {
                ok: true,
                reason: None,
                grant_id: Some(gid.to_string()),
                handoff_conversation_id: None,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_write_or_rename_does_not_create_or_consume_grants() {
        for fail_write in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join("relay_grants.json");
            let mut store = RelayGrantStore::new(path.clone());
            let create = |store: &mut RelayGrantStore| {
                store.create_grant("Keep state", "Resume", true, "", 0, 0, "handoff", "", "")
            };
            let grant = create(&mut store).unwrap();
            let before = fs::read(&path).unwrap();
            if fail_write {
                store.storage.write = |file, payload| {
                    file.write_all(&payload[..8])?;
                    Err(io::Error::other("injected write error"))
                };
            } else {
                store.storage.rename = |_, _| Err(io::Error::other("injected rename error"));
            }

            assert!(create(&mut store).is_err());
            let failed = store.claim_grant(&grant.grant_id, None, None, None, false);
            assert!(!failed.claimed);
            assert_eq!(failed.reason.as_deref(), Some("storage_error"));
            assert!(failed.grant_id.is_none());
            assert!(failed.compact_command.is_none());
            assert!(failed.handoff_prompt.is_none());
            assert_eq!(fs::read(&path).unwrap(), before);
            assert_eq!(root.path().read_dir().unwrap().count(), 2);
            assert!(!store.find_grant(&grant.grant_id).unwrap().claimed);

            let mut retry = RelayGrantStore::new(path.clone());
            let claimed = retry.claim_grant(&grant.grant_id, None, None, None, false);
            assert!(claimed.claimed);
            assert!(claimed.handoff_prompt.is_some());
            let replay =
                RelayGrantStore::new(path).claim_grant(&grant.grant_id, None, None, None, false);
            assert!(!replay.claimed);
            assert_eq!(replay.reason.as_deref(), Some("already_claimed"));
            assert!(replay.handoff_prompt.is_none());
        }
    }

    #[test]
    fn corrupt_grant_store_fails_closed_and_preserves_file() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("relay_grants.json");
        let mut store = RelayGrantStore::new(path.clone());
        store.update_settings(Some(false)).unwrap();
        let grant = store
            .create_grant("Keep state", "Resume", true, "", 0, 0, "handoff", "", "")
            .unwrap();

        let corrupt = b"{\"settings\":{\"allow_auto_handoff\":false},\"grants\":{BROKEN";
        fs::write(&path, corrupt).unwrap();

        let mut reader = RelayGrantStore::new(path.clone());
        assert!(!reader.get_settings().allow_auto_handoff);
        assert!(reader.try_get_settings().is_err());
        assert!(reader.update_settings(Some(true)).is_err());
        assert!(reader
            .create_grant("New", "Task", true, "", 0, 0, "handoff", "", "")
            .is_err());
        let claim = reader.claim_grant(&grant.grant_id, None, None, None, false);
        assert!(!claim.claimed);
        assert_eq!(claim.reason.as_deref(), Some("storage_error"));
        assert_eq!(
            reader
                .record_relay(&grant.grant_id, "new-cid")
                .reason
                .as_deref(),
            Some("storage_error")
        );
        assert_eq!(
            reader.dismiss_grant(&grant.grant_id).reason.as_deref(),
            Some("storage_error")
        );
        assert_eq!(fs::read(&path).unwrap(), corrupt);
    }

    #[test]
    fn auto_claim_enforces_ticket_auto_fire_flag() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("relay_grants.json");
        let mut store = RelayGrantStore::new(path);
        let grant = store
            .create_grant("Keep", "Next", false, "", 0, 0, "handoff", "", "")
            .unwrap();

        let auto = store.claim_grant(&grant.grant_id, None, None, Some(0), true);
        assert!(!auto.claimed);
        assert_eq!(auto.reason.as_deref(), Some("auto_fire_disabled"));

        let manual = store.claim_grant(&grant.grant_id, None, None, Some(0), false);
        assert!(manual.claimed);
    }
}
