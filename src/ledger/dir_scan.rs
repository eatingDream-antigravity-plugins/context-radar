//! Unified OS-event (`kqueue` on macOS, `inotify` on Linux) + directory-mtime cached scanner
//! for `conversations/`, `annotations/`, and `conversation_summaries.db`.
//!
//! Eliminates duplicate `read_dir` + per-file `stat` scans between SWR validation and telemetry
//! snapshots, reducing steady-state 1-session WAL polling to O(Δ) metadata syscalls.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::ledger::fs_watch::OsWatcher;
use crate::ledger::index_db::DbVersionSig;
use crate::ledger::is_safe_id;

#[derive(Debug, Clone, PartialEq)]
pub struct FileStamp {
    pub dev: u64,
    pub ino: u64,
    pub sig: DbVersionSig,
    pub eff_mtime: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct DiskActivitySig {
    pub sum_mtime_ns: i128,
    pub sum_size: u64,
    pub wal_mtime_ns: i128,
    pub wal_size: u64,
    pub conv_mtime_ns: i128,
    pub annotations_mtime_ns: i128,
    pub ann_files_hash: u64,
    pub active_wal_hash: u64,
}

#[derive(Debug, Default, Clone)]
pub struct DirPollDelta {
    pub full_rescan: bool,
    pub dirty_cids: Vec<String>,
    pub removed_cids: Vec<String>,
    pub ann_dirty: bool,
    pub summaries_dirty: bool,
}

#[inline]
pub fn meta_mtime_ns(meta: &fs::Metadata) -> i128 {
    (meta.mtime() as i128) * 1_000_000_000 + (meta.mtime_nsec() as i128)
}

#[inline]
pub fn meta_mtime_sec(meta: &fs::Metadata) -> f64 {
    (meta.mtime() as f64) + (meta.mtime_nsec() as f64) * 1e-9
}

#[inline]
fn meta_ctime_ns(meta: &fs::Metadata) -> i128 {
    (meta.ctime() as i128) * 1_000_000_000 + (meta.ctime_nsec() as i128)
}

/// Deterministic order-independent hash of `annotations/*.pbtxt` metadata (`mtime`, `ctime`, `size`, `ino`).
fn compute_ann_files_hash(ann_dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(ann_dir) else {
        return 0;
    };
    let mut hash = 0u64;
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
        let h1 = mix_stamp_hash(meta_mtime_ns(&meta), meta.size(), meta.ino());
        let h2 = mix_stamp_hash(
            meta_ctime_ns(&meta),
            cid.len() as u64,
            meta.ino() ^ 0x517c_c1b7,
        );
        hash = hash.wrapping_add(h1 ^ h2.rotate_left(13));
    }
    hash
}

#[inline]
fn stat_pair(path: &Path) -> (i128, u64) {
    match fs::metadata(path) {
        Ok(m) => (meta_mtime_ns(&m), m.size()),
        Err(_) => (0, 0),
    }
}

#[inline]
fn mix_stamp_hash(mtime_ns: i128, size: u64, ino: u64) -> u64 {
    let mix = (mtime_ns as u64) ^ size.rotate_left(17) ^ ino.rotate_left(7);
    (mix ^ (mix >> 32)).wrapping_mul(0x1000_0000_01b3)
}

#[inline]
fn cid_hash_contrib(stamp: &FileStamp) -> u64 {
    let db_h = mix_stamp_hash(stamp.sig.db_mtime_ns, stamp.sig.db_size, stamp.ino);
    let wal_h = if stamp.sig.wal_mtime_ns != 0 || stamp.sig.wal_size != 0 {
        mix_stamp_hash(
            stamp.sig.wal_mtime_ns,
            stamp.sig.wal_size,
            stamp.ino ^ 0x9e37_79b9,
        )
    } else {
        0
    };
    db_h.wrapping_add(wal_h)
}

pub fn stat_db_stamp(db_path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(db_path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let db_mtime_ns = meta_mtime_ns(&meta);
    let db_size = meta.size();
    let mut eff_mtime = meta_mtime_sec(&meta);

    let mut wal_path = db_path.as_os_str().to_os_string();
    wal_path.push("-wal");
    let (wal_mtime_ns, wal_size) = match fs::metadata(Path::new(&wal_path)) {
        Ok(wmeta) => {
            let wm = meta_mtime_ns(&wmeta);
            let wt = meta_mtime_sec(&wmeta);
            if wt > eff_mtime {
                eff_mtime = wt;
            }
            (wm, wmeta.size())
        }
        Err(_) => (0, 0),
    };

    Some(FileStamp {
        dev: meta.dev(),
        ino: meta.ino(),
        sig: DbVersionSig {
            db_mtime_ns,
            db_size,
            wal_mtime_ns,
            wal_size,
        },
        eff_mtime,
    })
}

/// Single-pass `read_dir` scan collecting `.db` and `.db-wal` stamps without ENOENT stats.
pub fn scan_conversations_dir(
    conv_dir: &Path,
) -> (HashMap<String, f64>, HashMap<String, FileStamp>) {
    let mut db_stats: HashMap<String, (u64, u64, i128, u64, f64)> = HashMap::new();
    let mut wal_stats: HashMap<String, (i128, u64, f64)> = HashMap::new();

    if let Ok(entries) = fs::read_dir(conv_dir) {
        for entry in entries.flatten() {
            let fname_os = entry.file_name();
            let Some(name) = fname_os.to_str() else {
                continue;
            };
            if let Some(cid) = name.strip_suffix(".db") {
                if !is_safe_id(cid) {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        db_stats.insert(
                            cid.to_string(),
                            (
                                meta.dev(),
                                meta.ino(),
                                meta_mtime_ns(&meta),
                                meta.size(),
                                meta_mtime_sec(&meta),
                            ),
                        );
                    }
                }
            } else if let Some(cid) = name.strip_suffix(".db-wal") {
                if !is_safe_id(cid) {
                    continue;
                }
                if let Ok(wmeta) = entry.metadata() {
                    wal_stats.insert(
                        cid.to_string(),
                        (meta_mtime_ns(&wmeta), wmeta.size(), meta_mtime_sec(&wmeta)),
                    );
                }
            }
        }
    }

    let mut file_mtimes = HashMap::with_capacity(db_stats.len());
    let mut file_stamps = HashMap::with_capacity(db_stats.len());
    for (cid, (dev, ino, dm, ds, dt)) in db_stats {
        let (wm, ws, eff) = match wal_stats.get(&cid) {
            Some(&(wm, ws, wt)) => (wm, ws, if wt > dt { wt } else { dt }),
            None => (0, 0, dt),
        };
        file_mtimes.insert(cid.clone(), eff);
        file_stamps.insert(
            cid,
            FileStamp {
                dev,
                ino,
                sig: DbVersionSig {
                    db_mtime_ns: dm,
                    db_size: ds,
                    wal_mtime_ns: wm,
                    wal_size: ws,
                },
                eff_mtime: eff,
            },
        );
    }

    (file_mtimes, file_stamps)
}

pub struct DirStateTracker {
    data_root: PathBuf,
    conv_dir: PathBuf,
    ann_dir: PathBuf,
    summaries_db: PathBuf,
    summaries_wal: PathBuf,
    initialized: bool,
    file_watches_pending: bool,
    file_mtimes: HashMap<String, f64>,
    file_stamps: HashMap<String, FileStamp>,
    cid_hashes: HashMap<String, u64>,
    disk_sig: DiskActivitySig,
    ann_dirty: bool,
    summaries_dirty: bool,
    watcher: OsWatcher,
}

impl DirStateTracker {
    pub fn new(data_root: PathBuf) -> Self {
        let conv_dir = data_root.join("conversations");
        let ann_dir = data_root.join("annotations");
        let summaries_db = data_root.join("conversation_summaries.db");
        let summaries_wal = data_root.join("conversation_summaries.db-wal");
        Self {
            data_root,
            conv_dir,
            ann_dir,
            summaries_db,
            summaries_wal,
            initialized: false,
            file_watches_pending: false,
            file_mtimes: HashMap::new(),
            file_stamps: HashMap::new(),
            cid_hashes: HashMap::new(),
            disk_sig: DiskActivitySig::default(),
            ann_dirty: true,
            summaries_dirty: true,
            watcher: OsWatcher::new(),
        }
    }

    pub fn close(&mut self) {
        self.watcher = OsWatcher::new();
        self.initialized = false;
        self.file_watches_pending = false;
        self.ann_dirty = true;
        self.summaries_dirty = true;
    }

    #[inline]
    pub fn file_mtimes(&self) -> &HashMap<String, f64> {
        &self.file_mtimes
    }

    #[inline]
    pub fn file_stamps(&self) -> &HashMap<String, FileStamp> {
        &self.file_stamps
    }

    #[inline]
    pub fn disk_sig(&self) -> DiskActivitySig {
        self.disk_sig
    }

    #[inline]
    pub fn peek_ann_dirty(&self) -> bool {
        self.ann_dirty
            || !self.watcher.is_active()
            || !self.watcher.has_ann_dir_watch()
            || self.watcher.ann_has_unwatched
    }

    #[inline]
    pub fn clear_ann_dirty(&mut self) {
        self.ann_dirty = false;
    }

    #[inline]
    pub fn peek_summaries_dirty(&self) -> bool {
        self.summaries_dirty || !self.watcher.is_active() || !self.watcher.has_root_watch()
    }

    #[inline]
    pub fn clear_summaries_dirty(&mut self) {
        self.summaries_dirty = false;
    }

    fn refresh_summaries_sig(&mut self) {
        let (sm, ss) = stat_pair(&self.summaries_db);
        let (wm, ws) = stat_pair(&self.summaries_wal);
        if sm != self.disk_sig.sum_mtime_ns
            || ss != self.disk_sig.sum_size
            || wm != self.disk_sig.wal_mtime_ns
            || ws != self.disk_sig.wal_size
        {
            self.disk_sig.sum_mtime_ns = sm;
            self.disk_sig.sum_size = ss;
            self.disk_sig.wal_mtime_ns = wm;
            self.disk_sig.wal_size = ws;
            self.summaries_dirty = true;
        }
    }

    fn update_single_cid(&mut self, cid: &str, reattach: bool, delta: &mut DirPollDelta) {
        let db_path = self.conv_dir.join(format!("{cid}.db"));
        match stat_db_stamp(&db_path) {
            Some(new_stamp) => {
                let has_wal = new_stamp.sig.wal_mtime_ns != 0 || new_stamp.sig.wal_size != 0;
                if reattach {
                    self.watcher.unwatch_conv_cid(cid);
                }
                self.watcher.watch_conv_cid(&self.conv_dir, cid, has_wal);
                let was_known = self.file_stamps.contains_key(cid);
                let changed = self.file_stamps.get(cid) != Some(&new_stamp);
                if changed {
                    let old_h = self.cid_hashes.remove(cid).unwrap_or(0);
                    let new_h = cid_hash_contrib(&new_stamp);
                    self.disk_sig.active_wal_hash = self
                        .disk_sig
                        .active_wal_hash
                        .wrapping_sub(old_h)
                        .wrapping_add(new_h);
                    self.cid_hashes.insert(cid.to_string(), new_h);
                    self.file_mtimes
                        .insert(cid.to_string(), new_stamp.eff_mtime);
                    self.file_stamps.insert(cid.to_string(), new_stamp);
                    delta.dirty_cids.push(cid.to_string());
                    if !was_known {
                        delta.full_rescan = true;
                    }
                }
            }
            None => {
                self.watcher.unwatch_conv_cid(cid);
                if self.file_stamps.remove(cid).is_some() {
                    self.file_mtimes.remove(cid);
                    let old_h = self.cid_hashes.remove(cid).unwrap_or(0);
                    self.disk_sig.active_wal_hash =
                        self.disk_sig.active_wal_hash.wrapping_sub(old_h);
                    delta.removed_cids.push(cid.to_string());
                }
            }
        }
    }

    fn full_conv_rescan(&mut self, delta: &mut DirPollDelta, attach_file_watches: bool) {
        let (cm, _) = stat_pair(&self.conv_dir);
        self.disk_sig.conv_mtime_ns = cm;
        let (mut new_mtimes, mut new_stamps) = scan_conversations_dir(&self.conv_dir);

        // Register watches for any new CIDs, then re-stat newly watched CIDs so writes racing
        // with initial watch attachment are never missed.
        if attach_file_watches && self.watcher.is_active() {
            let mut newly_watched = Vec::new();
            for (cid, stamp) in &new_stamps {
                let was_known = self.file_stamps.contains_key(cid);
                let has_wal = stamp.sig.wal_mtime_ns != 0 || stamp.sig.wal_size != 0;
                self.watcher.watch_conv_cid(&self.conv_dir, cid, has_wal);
                if !was_known {
                    newly_watched.push(cid.clone());
                }
            }
            if !newly_watched.is_empty() {
                for cid in newly_watched {
                    if let Some(fresh) = stat_db_stamp(&self.conv_dir.join(format!("{cid}.db"))) {
                        new_mtimes.insert(cid.clone(), fresh.eff_mtime);
                        new_stamps.insert(cid, fresh);
                    }
                }
            }
        }

        let mut removed = Vec::new();
        for old_cid in self.file_stamps.keys() {
            if !new_stamps.contains_key(old_cid) {
                removed.push(old_cid.clone());
            }
        }
        for cid in removed {
            self.watcher.unwatch_conv_cid(&cid);
            delta.removed_cids.push(cid);
        }

        let mut new_hashes = HashMap::with_capacity(new_stamps.len());
        let mut active_wal_hash: u64 = 0xcbf2_9ce4_8422_2325;
        for (cid, stamp) in &new_stamps {
            let h = cid_hash_contrib(stamp);
            active_wal_hash = active_wal_hash.wrapping_add(h);
            new_hashes.insert(cid.clone(), h);
            if self.file_stamps.get(cid) != Some(stamp) {
                delta.dirty_cids.push(cid.clone());
            }
        }

        self.file_mtimes = new_mtimes;
        self.file_stamps = new_stamps;
        self.cid_hashes = new_hashes;
        self.disk_sig.active_wal_hash = active_wal_hash;
        delta.full_rescan = true;
    }

    fn attach_pending_file_watches(&mut self, delta: &mut DirPollDelta) {
        self.file_watches_pending = false;
        if !self.watcher.is_active() {
            return;
        }
        self.watcher.sync_ann_watches(&self.ann_dir);
        let cids: Vec<(String, bool)> = self
            .file_stamps
            .iter()
            .map(|(cid, s)| (cid.clone(), s.sig.wal_mtime_ns != 0 || s.sig.wal_size != 0))
            .collect();
        for (cid, has_wal) in &cids {
            self.watcher.watch_conv_cid(&self.conv_dir, cid, *has_wal);
        }
        // Single post-watch catch-up stat pass so no write between poll #1 and watch attach is lost.
        for (cid, _) in cids {
            self.update_single_cid(&cid, false, delta);
        }
        let (am, _) = stat_pair(&self.ann_dir);
        let ah = compute_ann_files_hash(&self.ann_dir);
        if am != self.disk_sig.annotations_mtime_ns || ah != self.disk_sig.ann_files_hash {
            self.disk_sig.annotations_mtime_ns = am;
            self.disk_sig.ann_files_hash = ah;
            self.ann_dirty = true;
            delta.ann_dirty = true;
        }
    }

    /// Synchronize directory state using O(Δ) OS notifications when available, falling back
    /// seamlessly to full scans on initialization, directory structural edits, or watch overflow.
    pub fn poll(&mut self) -> DirPollDelta {
        let mut delta = DirPollDelta::default();
        if !self.initialized {
            self.watcher.ensure_core_watches(
                &self.data_root,
                &self.conv_dir,
                &self.ann_dir,
                &self.summaries_db,
                &self.summaries_wal,
            );
            self.refresh_summaries_sig();
            let (am, _) = stat_pair(&self.ann_dir);
            self.disk_sig.annotations_mtime_ns = am;
            self.disk_sig.ann_files_hash = compute_ann_files_hash(&self.ann_dir);
            // Defer per-file kqueue vnode watch attachment to poll #2 so cold scans / one-shot calls
            // never pay hundreds of open()+kevent() syscalls before rendering the first snapshot.
            let defer_file_watches = cfg!(target_os = "macos") && self.watcher.is_active();
            if !defer_file_watches {
                self.watcher.sync_ann_watches(&self.ann_dir);
            }
            self.full_conv_rescan(&mut delta, !defer_file_watches);
            self.file_watches_pending = defer_file_watches;
            self.ann_dirty = true;
            self.summaries_dirty = true;
            delta.ann_dirty = true;
            delta.summaries_dirty = true;
            self.initialized = true;
            return delta;
        }

        if self.file_watches_pending {
            self.attach_pending_file_watches(&mut delta);
        }

        let events = self.watcher.drain();

        if events.fallback_full || !self.watcher.is_active() || !self.watcher.has_conv_dir_watch() {
            self.watcher.ensure_core_watches(
                &self.data_root,
                &self.conv_dir,
                &self.ann_dir,
                &self.summaries_db,
                &self.summaries_wal,
            );
            self.watcher.sync_ann_watches(&self.ann_dir);
            self.refresh_summaries_sig();
            let (am, _) = stat_pair(&self.ann_dir);
            self.disk_sig.annotations_mtime_ns = am;
            self.disk_sig.ann_files_hash = compute_ann_files_hash(&self.ann_dir);
            self.ann_dirty = true;
            delta.ann_dirty = true;
            delta.summaries_dirty = self.summaries_dirty;
            self.full_conv_rescan(&mut delta, true);
            return delta;
        }

        if events.root_changed {
            self.watcher.ensure_core_watches(
                &self.data_root,
                &self.conv_dir,
                &self.ann_dir,
                &self.summaries_db,
                &self.summaries_wal,
            );
            self.refresh_summaries_sig();
            let (am, _) = stat_pair(&self.ann_dir);
            let ah = compute_ann_files_hash(&self.ann_dir);
            if am != self.disk_sig.annotations_mtime_ns || ah != self.disk_sig.ann_files_hash {
                self.disk_sig.annotations_mtime_ns = am;
                self.disk_sig.ann_files_hash = ah;
                self.ann_dirty = true;
                delta.ann_dirty = true;
                self.watcher.sync_ann_watches(&self.ann_dir);
            }
            if !self.watcher.has_conv_dir_watch() {
                self.full_conv_rescan(&mut delta, true);
            }
        }

        if events.summaries_changed || !self.watcher.has_root_watch() {
            self.watcher.ensure_core_watches(
                &self.data_root,
                &self.conv_dir,
                &self.ann_dir,
                &self.summaries_db,
                &self.summaries_wal,
            );
            self.refresh_summaries_sig();
            self.summaries_dirty = true;
            delta.summaries_dirty = true;
        }

        if events.ann_dir_changed || events.ann_file_changed || self.watcher.ann_has_unwatched {
            let (am, _) = stat_pair(&self.ann_dir);
            self.disk_sig.annotations_mtime_ns = am;
            self.disk_sig.ann_files_hash = compute_ann_files_hash(&self.ann_dir);
            if events.ann_dir_changed {
                self.watcher.ensure_core_watches(
                    &self.data_root,
                    &self.conv_dir,
                    &self.ann_dir,
                    &self.summaries_db,
                    &self.summaries_wal,
                );
                self.watcher.sync_ann_watches(&self.ann_dir);
            }
            self.ann_dirty = true;
            delta.ann_dirty = true;
        }

        if events.conv_dir_changed {
            self.watcher.ensure_core_watches(
                &self.data_root,
                &self.conv_dir,
                &self.ann_dir,
                &self.summaries_db,
                &self.summaries_wal,
            );
            self.full_conv_rescan(&mut delta, true);
        } else {
            let mut to_stat: HashSet<String> = events.dirty_cids;
            for cid in &self.watcher.unwatched_cids {
                to_stat.insert(cid.clone());
            }
            for cid in to_stat {
                let reattach = events.reattach_cids.contains(&cid);
                self.update_single_cid(&cid, reattach, &mut delta);
            }
        }

        delta
    }
}
