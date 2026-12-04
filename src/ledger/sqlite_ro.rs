//! Strict read-only SQLite ledger facade with OS-event directory cache, small LRU RO connection
//! pool, incremental WAL delta tracking, and parallel cold-scan prefetch.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

use rusqlite::Connection;

use crate::ledger::dir_scan::{DirPollDelta, DirStateTracker, DiskActivitySig};
use crate::ledger::index_db::{IndexDbCache, ParsedLedgerState};
use crate::ledger::journal_tail::JournalTailCache;
use crate::ledger::step_parse::{parse_db_full, parse_db_incremental};
use crate::ledger::summaries::{AnnotationIndex, SummaryIndex};
use crate::ledger::{is_safe_id, LiveStepProbe, SummaryRecord, TurnSample};

pub use crate::ledger::dir_scan::{scan_conversations_dir, stat_db_stamp, FileStamp};
pub use crate::ledger::step_parse::open_host_readonly;
pub use crate::ledger::summaries::extract_workspaces;

const MAX_RO_CONN_POOL: usize = 8;
const MAX_COLD_THREADS: usize = 8;

struct PooledRoConn {
    dev: u64,
    ino: u64,
    conn: Connection,
}

#[derive(Default)]
struct RoConnPool {
    conns: HashMap<String, PooledRoConn>,
    order: VecDeque<String>,
}

impl RoConnPool {
    fn take(&mut self, cid: &str, dev: u64, ino: u64) -> Option<Connection> {
        let entry = self.conns.remove(cid)?;
        if let Some(pos) = self.order.iter().position(|k| k == cid) {
            self.order.remove(pos);
        }
        (entry.dev == dev && entry.ino == ino).then_some(entry.conn)
    }

    fn put(&mut self, cid: String, dev: u64, ino: u64, conn: Connection) {
        if let Some(pos) = self.order.iter().position(|k| k == &cid) {
            self.order.remove(pos);
        }
        self.conns
            .insert(cid.clone(), PooledRoConn { dev, ino, conn });
        self.order.push_back(cid);
        while self.conns.len() > MAX_RO_CONN_POOL {
            if let Some(oldest) = self.order.pop_front() {
                self.conns.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn evict(&mut self, cid: &str) {
        self.conns.remove(cid);
        if let Some(pos) = self.order.iter().position(|k| k == cid) {
            self.order.remove(pos);
        }
    }

    fn clear(&mut self) {
        self.conns.clear();
        self.order.clear();
    }
}

pub struct LedgerReader {
    pub data_root: PathBuf,
    pub conv_dir: PathBuf,
    pub ann_dir: PathBuf,
    pub summaries_db: PathBuf,
    db_cache: HashMap<String, ParsedLedgerState>,
    ro_pool: RoConnPool,
    disk_cache: Option<IndexDbCache>,
    annotations: AnnotationIndex,
    summaries: SummaryIndex,
    dir_tracker: DirStateTracker,
    pub journal_cache: JournalTailCache,
}

impl LedgerReader {
    pub fn new(data_root: PathBuf, disk_cache_path: Option<PathBuf>) -> Self {
        let conv_dir = data_root.join("conversations");
        let ann_dir = data_root.join("annotations");
        let summaries_db = data_root.join("conversation_summaries.db");
        let disk_cache = disk_cache_path
            .filter(|p| !p.as_os_str().is_empty())
            .map(IndexDbCache::new);
        let dir_tracker = DirStateTracker::new(data_root.clone());

        Self {
            data_root,
            conv_dir,
            ann_dir,
            summaries_db,
            db_cache: HashMap::new(),
            ro_pool: RoConnPool::default(),
            disk_cache,
            annotations: AnnotationIndex::default(),
            summaries: SummaryIndex::default(),
            dir_tracker,
            journal_cache: JournalTailCache::default(),
        }
    }

    pub fn close(&mut self) {
        self.ro_pool.clear();
        self.dir_tracker.close();
        if let Some(dc) = &mut self.disk_cache {
            dc.close();
        }
    }

    /// Synchronize directory watches and return O(Δ) changed CIDs + updated `DiskActivitySig`.
    pub fn poll_dir(&mut self) -> DirPollDelta {
        let delta = self.dir_tracker.poll();
        for cid in &delta.removed_cids {
            self.ro_pool.evict(cid);
            self.db_cache.remove(cid);
        }
        delta
    }

    #[inline]
    pub fn disk_activity_sig(&self) -> DiskActivitySig {
        self.dir_tracker.disk_sig()
    }

    #[inline]
    pub fn cached_dir_mtimes(&self) -> &HashMap<String, f64> {
        self.dir_tracker.file_mtimes()
    }

    #[inline]
    pub fn cached_dir_stamps(&self) -> &HashMap<String, FileStamp> {
        self.dir_tracker.file_stamps()
    }

    #[inline]
    pub fn summaries_version(&self) -> u64 {
        self.summaries.version
    }

    #[inline]
    pub(crate) fn cached_summaries(&self) -> Arc<HashMap<String, SummaryRecord>> {
        Arc::clone(&self.summaries.merged)
    }

    pub fn read_summaries(&mut self) -> Arc<HashMap<String, SummaryRecord>> {
        match self.try_read_summaries() {
            Ok(summaries) => summaries,
            Err(_) => Arc::clone(&self.summaries.merged),
        }
    }

    /// Read one complete summary snapshot using watcher dirty flags when available.
    pub fn try_read_summaries(&mut self) -> rusqlite::Result<Arc<HashMap<String, SummaryRecord>>> {
        // Drain any pending OS watcher events so direct callers never see stale summaries/annotations.
        self.poll_dir();
        self.try_read_summaries_polled()
    }

    /// Variant for callers that have just called [`Self::poll_dir`].
    pub(crate) fn try_read_summaries_polled(
        &mut self,
    ) -> rusqlite::Result<Arc<HashMap<String, SummaryRecord>>> {
        let ann_dirty = self.dir_tracker.peek_ann_dirty();
        let sum_dirty = self.dir_tracker.peek_summaries_dirty();
        let res = self.summaries.try_read(
            &self.summaries_db,
            &self.ann_dir,
            &mut self.annotations,
            ann_dirty,
            sum_dirty,
        )?;
        self.dir_tracker.clear_ann_dirty();
        self.dir_tracker.clear_summaries_dirty();
        Ok(res)
    }

    pub fn read_turns(
        &mut self,
        cid: &str,
        prefetched: Option<&FileStamp>,
    ) -> Arc<Vec<TurnSample>> {
        self.read_turns_and_probe(cid, prefetched).0
    }

    pub fn read_turns_and_probe(
        &mut self,
        cid: &str,
        prefetched: Option<&FileStamp>,
    ) -> (Arc<Vec<TurnSample>>, LiveStepProbe) {
        match self.try_read_turns_and_probe(cid, prefetched) {
            Ok(data) => data,
            Err(_) => self.db_cache.get(cid).map_or_else(
                || (Arc::new(Vec::new()), LiveStepProbe::default()),
                |cached| (Arc::clone(&cached.turns), cached.live_probe.clone()),
            ),
        }
    }

    /// Parallel cold-scan prefetcher for uncached conversation DBs using `std::thread::scope`.
    /// Each worker opens strictly read-only SQLite connections and never mutates host files.
    pub fn prefetch_cold_cids(&mut self, cids: &[String], stamps: &HashMap<String, FileStamp>) {
        let mut to_parse: Vec<(String, PathBuf, FileStamp)> = Vec::new();
        for cid in cids {
            if !is_safe_id(cid) {
                continue;
            }
            let Some(stamp) = stamps.get(cid) else {
                continue;
            };
            if let Some(cached) = self.db_cache.get(cid) {
                if cached.dev == stamp.dev && cached.ino == stamp.ino && cached.sig == stamp.sig {
                    continue;
                }
            } else if let Some(state) = self
                .disk_cache
                .as_mut()
                .and_then(|dc| dc.load(cid, stamp.dev, stamp.ino))
            {
                if state.sig == stamp.sig {
                    self.db_cache.insert(cid.clone(), state);
                    continue;
                }
                self.db_cache.insert(cid.clone(), state);
                continue;
            }
            if !self.db_cache.contains_key(cid) {
                to_parse.push((cid.clone(), self.db_path(cid), stamp.clone()));
            }
        }

        if to_parse.len() < 4 {
            return;
        }
        let workers = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, MAX_COLD_THREADS)
            .min(to_parse.len());
        let next_idx = AtomicUsize::new(0);
        let parsed: Vec<(String, ParsedLedgerState)> = thread::scope(|s| {
            let mut handles = Vec::with_capacity(workers);
            for _ in 0..workers {
                let items = &to_parse;
                let cursor = &next_idx;
                handles.push(s.spawn(move || {
                    let mut local = Vec::new();
                    loop {
                        let i = cursor.fetch_add(1, Ordering::Relaxed);
                        if i >= items.len() {
                            break;
                        }
                        let (cid, path, stamp) = &items[i];
                        if let Ok(mut conn) = open_host_readonly(path) {
                            let res = conn.transaction().and_then(|tx| {
                                let st = parse_db_full(&tx, stamp)?;
                                tx.commit()?;
                                Ok(st)
                            });
                            if let Ok(st) = res {
                                local.push((cid.clone(), st));
                            }
                        }
                    }
                    local
                }));
            }
            let mut all = Vec::with_capacity(to_parse.len());
            for h in handles {
                if let Ok(mut local) = h.join() {
                    all.append(&mut local);
                }
            }
            all
        });

        for (cid, state) in parsed {
            if let Some(dc) = &mut self.disk_cache {
                dc.save(&cid, &state);
            }
            self.db_cache.insert(cid, state);
        }
    }

    /// Read one complete host snapshot. A failed read leaves the previous cursor and caches intact.
    pub fn try_read_turns_and_probe(
        &mut self,
        cid: &str,
        prefetched: Option<&FileStamp>,
    ) -> rusqlite::Result<(Arc<Vec<TurnSample>>, LiveStepProbe)> {
        if !is_safe_id(cid) {
            return Ok((Arc::new(Vec::new()), LiveStepProbe::default()));
        }
        let db_path = self.db_path(cid);
        let owned_stamp;
        let stamp = match prefetched {
            Some(s) => s,
            None => match stat_db_stamp(&db_path) {
                Some(s) => {
                    owned_stamp = s;
                    &owned_stamp
                }
                None => return Ok((Arc::new(Vec::new()), LiveStepProbe::default())),
            },
        };

        if let Some(cached) = self.db_cache.get(cid) {
            if cached.dev == stamp.dev && cached.ino == stamp.ino && cached.sig == stamp.sig {
                return Ok((Arc::clone(&cached.turns), cached.live_probe.clone()));
            }
        }

        let mut base_state = self.db_cache.remove(cid);
        if base_state.is_none() {
            if let Some(state) = self
                .disk_cache
                .as_mut()
                .and_then(|dc| dc.load(cid, stamp.dev, stamp.ino))
            {
                if state.sig == stamp.sig {
                    let out = (Arc::clone(&state.turns), state.live_probe.clone());
                    self.db_cache.insert(cid.to_string(), state);
                    return Ok(out);
                }
                base_state = Some(state);
            }
        }

        let can_reuse_pool = base_state.as_ref().is_some_and(|prev| {
            prev.dev == stamp.dev
                && prev.ino == stamp.ino
                && stamp.sig.db_size >= prev.sig.db_size
                && (stamp.sig.wal_size > 0 || prev.sig.wal_size == 0)
        });
        let mut had_pooled = false;
        let mut conn = if can_reuse_pool {
            match self.ro_pool.take(cid, stamp.dev, stamp.ino) {
                Some(c) => {
                    had_pooled = true;
                    c
                }
                None => match open_host_readonly(&db_path) {
                    Ok(c) => c,
                    Err(e) => {
                        if let Some(prev) = base_state {
                            self.db_cache.insert(cid.to_string(), prev);
                        }
                        return Err(e);
                    }
                },
            }
        } else {
            self.ro_pool.evict(cid);
            match open_host_readonly(&db_path) {
                Ok(c) => c,
                Err(e) => {
                    if let Some(prev) = base_state {
                        self.db_cache.insert(cid.to_string(), prev);
                    }
                    return Err(e);
                }
            }
        };

        type ReadErr = Box<(rusqlite::Error, Option<ParsedLedgerState>)>;
        let run_read = |conn: &mut Connection,
                        prev_opt: Option<ParsedLedgerState>|
         -> Result<ParsedLedgerState, ReadErr> {
            let can_inc = prev_opt.as_ref().is_some_and(|prev| {
                prev.dev == stamp.dev
                    && prev.ino == stamp.ino
                    && stamp.sig.db_size >= prev.sig.db_size
            });
            let tx = match conn.transaction() {
                Ok(tx) => tx,
                Err(e) => return Err(Box::new((e, prev_opt))),
            };
            let res = if can_inc {
                let mut prev = prev_opt.expect("checked above");
                match parse_db_incremental(&tx, &mut prev, stamp) {
                    Ok(true) => Ok(prev),
                    Ok(false) => parse_db_full(&tx, stamp).map_err(|e| Box::new((e, Some(prev)))),
                    Err(e) => Err(Box::new((e, Some(prev)))),
                }
            } else {
                parse_db_full(&tx, stamp).map_err(|e| Box::new((e, prev_opt)))
            };
            match res {
                Ok(state) => match tx.commit() {
                    Ok(()) => Ok(state),
                    Err(e) => Err(Box::new((e, Some(state)))),
                },
                Err(e) => Err(e),
            }
        };

        let mut parse_res = run_read(&mut conn, base_state);
        if parse_res.is_err() && had_pooled {
            drop(conn);
            let recovered_prev = parse_res.err().and_then(|b| b.1);
            match open_host_readonly(&db_path) {
                Ok(mut fresh) => {
                    parse_res = run_read(&mut fresh, recovered_prev);
                    conn = fresh;
                }
                Err(e) => {
                    if let Some(prev) = recovered_prev {
                        self.db_cache.insert(cid.to_string(), prev);
                    }
                    return Err(e);
                }
            }
        }

        match parse_res {
            Ok(state) => {
                self.ro_pool
                    .put(cid.to_string(), stamp.dev, stamp.ino, conn);
                let out = (Arc::clone(&state.turns), state.live_probe.clone());
                if let Some(dc) = &mut self.disk_cache {
                    dc.save(cid, &state);
                }
                self.db_cache.insert(cid.to_string(), state);
                Ok(out)
            }
            Err(boxed) => {
                let (err, recovered_prev) = *boxed;
                drop(conn);
                if let Some(prev) = recovered_prev {
                    self.db_cache.insert(cid.to_string(), prev);
                }
                Err(err)
            }
        }
    }

    pub fn scan_dir(&mut self) -> (HashMap<String, f64>, HashMap<String, FileStamp>) {
        self.poll_dir();
        (
            self.dir_tracker.file_mtimes().clone(),
            self.dir_tracker.file_stamps().clone(),
        )
    }

    pub fn db_path(&self, cid: &str) -> PathBuf {
        self.conv_dir.join(format!("{cid}.db"))
    }
}
