//! Platform-native OS file-system event watchers (`kqueue` on macOS, `inotify` on Linux,
//! safe full-rescan fallback elsewhere) for `DirStateTracker`.

use std::collections::HashSet;
use std::path::Path;

#[derive(Default)]
pub(crate) struct RawOsEvents {
    pub(crate) root_changed: bool,
    pub(crate) conv_dir_changed: bool,
    pub(crate) ann_dir_changed: bool,
    pub(crate) ann_file_changed: bool,
    pub(crate) summaries_changed: bool,
    pub(crate) dirty_cids: HashSet<String>,
    pub(crate) reattach_cids: HashSet<String>,
    pub(crate) fallback_full: bool,
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::fs::{self, File, OpenOptions};
    use std::os::fd::{AsRawFd, RawFd};
    use std::os::unix::fs::OpenOptionsExt;

    const EVFILT_VNODE: i16 = -4;
    const EV_ADD: u16 = 0x0001;
    const EV_ENABLE: u16 = 0x0004;
    const EV_CLEAR: u16 = 0x0020;
    const NOTE_DELETE: u32 = 0x0001;
    const NOTE_WRITE: u32 = 0x0002;
    const NOTE_EXTEND: u32 = 0x0004;
    const NOTE_ATTRIB: u32 = 0x0008;
    const NOTE_LINK: u32 = 0x0010;
    const NOTE_RENAME: u32 = 0x0020;
    const NOTE_REVOKE: u32 = 0x0040;
    const ALL_VNODE_NOTES: u32 = NOTE_DELETE
        | NOTE_WRITE
        | NOTE_EXTEND
        | NOTE_ATTRIB
        | NOTE_LINK
        | NOTE_RENAME
        | NOTE_REVOKE;
    const DEATH_NOTES: u32 = NOTE_DELETE | NOTE_RENAME | NOTE_REVOKE;
    const O_EVTONLY: i32 = 0x8000;
    const O_NOFOLLOW: i32 = 0x0100;
    const O_NONBLOCK: i32 = 0x0004;
    const F_SETFD: i32 = 2;
    const FD_CLOEXEC: i32 = 1;
    const RLIMIT_NOFILE: i32 = 8;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KEvent {
        ident: usize,
        filter: i16,
        flags: u16,
        fflags: u32,
        data: isize,
        udata: *mut c_void,
    }

    #[repr(C)]
    struct Timespec {
        tv_sec: isize,
        tv_nsec: isize,
    }

    #[repr(C)]
    struct RLimit {
        rlim_cur: u64,
        rlim_max: u64,
    }

    extern "C" {
        fn kqueue() -> i32;
        fn kevent(
            kq: i32,
            changelist: *const KEvent,
            nchanges: i32,
            eventlist: *mut KEvent,
            nevents: i32,
            timeout: *const Timespec,
        ) -> i32;
        fn close(fd: i32) -> i32;
        fn fcntl(fd: i32, cmd: i32, ...) -> i32;
        fn getrlimit(resource: i32, rlp: *mut RLimit) -> i32;
    }

    #[derive(Clone, PartialEq, Eq, Hash)]
    enum WatchRole {
        DataRoot,
        ConvDir,
        AnnDir,
        SummariesDb,
        SummariesWal,
        ConvDb(String),
        ConvWal(String),
        AnnFile(String),
    }

    struct WatchedFd {
        _file: File,
        role: WatchRole,
    }

    pub(crate) struct OsWatcher {
        kq: RawFd,
        max_file_watches: usize,
        by_fd: HashMap<RawFd, WatchedFd>,
        by_role: HashMap<WatchRole, RawFd>,
        pub(crate) unwatched_cids: HashSet<String>,
        pub(crate) ann_has_unwatched: bool,
    }

    impl Drop for OsWatcher {
        fn drop(&mut self) {
            self.by_fd.clear();
            self.by_role.clear();
            if self.kq >= 0 {
                unsafe {
                    close(self.kq);
                }
                self.kq = -1;
            }
        }
    }

    fn compute_watch_budget() -> usize {
        let mut rl = RLimit {
            rlim_cur: 256,
            rlim_max: 256,
        };
        let cur = if unsafe { getrlimit(RLIMIT_NOFILE, &mut rl) } == 0 {
            rl.rlim_cur
        } else {
            256
        };
        ((cur / 4) as usize).clamp(32, 1024)
    }

    fn open_evtonly(path: &Path) -> Option<File> {
        OpenOptions::new()
            .read(true)
            .custom_flags(O_EVTONLY | O_NOFOLLOW | O_NONBLOCK)
            .open(path)
            .ok()
    }

    impl OsWatcher {
        pub(crate) fn new() -> Self {
            let kq = unsafe { kqueue() };
            if kq >= 0 {
                unsafe {
                    fcntl(kq, F_SETFD, FD_CLOEXEC);
                }
            }
            Self {
                kq,
                max_file_watches: compute_watch_budget(),
                by_fd: HashMap::new(),
                by_role: HashMap::new(),
                unwatched_cids: HashSet::new(),
                ann_has_unwatched: false,
            }
        }

        pub(crate) fn is_active(&self) -> bool {
            self.kq >= 0
        }

        fn remove_role(&mut self, role: &WatchRole) {
            if let Some(fd) = self.by_role.remove(role) {
                self.by_fd.remove(&fd);
            }
        }

        fn register(&mut self, role: WatchRole, path: &Path, is_file_budgeted: bool) -> bool {
            if self.kq < 0 {
                return false;
            }
            if self.by_role.contains_key(&role) {
                return true;
            }
            if is_file_budgeted && self.by_fd.len() >= self.max_file_watches {
                return false;
            }
            let Some(file) = open_evtonly(path) else {
                return false;
            };
            let fd = file.as_raw_fd();
            let ev = KEvent {
                ident: fd as usize,
                filter: EVFILT_VNODE,
                flags: EV_ADD | EV_ENABLE | EV_CLEAR,
                fflags: ALL_VNODE_NOTES,
                data: 0,
                udata: std::ptr::null_mut(),
            };
            let rc = unsafe { kevent(self.kq, &ev, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
            if rc < 0 {
                return false;
            }
            self.by_role.insert(role.clone(), fd);
            self.by_fd.insert(fd, WatchedFd { _file: file, role });
            true
        }

        pub(crate) fn ensure_core_watches(
            &mut self,
            data_root: &Path,
            conv_dir: &Path,
            ann_dir: &Path,
            summaries_db: &Path,
            summaries_wal: &Path,
        ) {
            self.register(WatchRole::DataRoot, data_root, false);
            self.register(WatchRole::ConvDir, conv_dir, false);
            self.register(WatchRole::AnnDir, ann_dir, false);
            self.register(WatchRole::SummariesDb, summaries_db, false);
            self.register(WatchRole::SummariesWal, summaries_wal, false);
        }

        pub(crate) fn has_conv_dir_watch(&self) -> bool {
            self.by_role.contains_key(&WatchRole::ConvDir)
        }

        pub(crate) fn has_root_watch(&self) -> bool {
            self.by_role.contains_key(&WatchRole::DataRoot)
        }

        pub(crate) fn has_ann_dir_watch(&self) -> bool {
            self.by_role.contains_key(&WatchRole::AnnDir)
        }

        pub(crate) fn watch_conv_cid(&mut self, conv_dir: &Path, cid: &str, has_wal: bool) {
            let db_ok = self.register(
                WatchRole::ConvDb(cid.to_string()),
                &conv_dir.join(format!("{cid}.db")),
                true,
            );
            let wal_ok = if has_wal {
                self.register(
                    WatchRole::ConvWal(cid.to_string()),
                    &conv_dir.join(format!("{cid}.db-wal")),
                    true,
                )
            } else {
                self.remove_role(&WatchRole::ConvWal(cid.to_string()));
                true
            };
            if db_ok && wal_ok {
                self.unwatched_cids.remove(cid);
            } else {
                self.unwatched_cids.insert(cid.to_string());
            }
        }

        pub(crate) fn unwatch_conv_cid(&mut self, cid: &str) {
            self.remove_role(&WatchRole::ConvDb(cid.to_string()));
            self.remove_role(&WatchRole::ConvWal(cid.to_string()));
            self.unwatched_cids.remove(cid);
        }

        pub(crate) fn sync_ann_watches(&mut self, ann_dir: &Path) {
            let old_ann: Vec<WatchRole> = self
                .by_role
                .keys()
                .filter(|r| matches!(r, WatchRole::AnnFile(_)))
                .cloned()
                .collect();
            for r in old_ann {
                self.remove_role(&r);
            }
            self.ann_has_unwatched = false;
            let Ok(entries) = fs::read_dir(ann_dir) else {
                return;
            };
            for entry in entries.flatten() {
                let fname = entry.file_name();
                let Some(name) = fname.to_str() else { continue };
                if !name.ends_with(".pbtxt") {
                    continue;
                }
                if !self.register(WatchRole::AnnFile(name.to_string()), &entry.path(), true) {
                    self.ann_has_unwatched = true;
                }
            }
        }

        pub(crate) fn drain(&mut self) -> RawOsEvents {
            let mut out = RawOsEvents::default();
            if self.kq < 0 {
                out.fallback_full = true;
                return out;
            }
            let zero = Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            let mut buf = [KEvent {
                ident: 0,
                filter: 0,
                flags: 0,
                fflags: 0,
                data: 0,
                udata: std::ptr::null_mut(),
            }; 128];

            let mut dead_roles: Vec<WatchRole> = Vec::new();
            loop {
                let n = unsafe {
                    kevent(
                        self.kq,
                        std::ptr::null(),
                        0,
                        buf.as_mut_ptr(),
                        buf.len() as i32,
                        &zero,
                    )
                };
                if n <= 0 {
                    break;
                }
                for ev in &buf[..n as usize] {
                    let fd = ev.ident as RawFd;
                    let Some(entry) = self.by_fd.get(&fd) else {
                        continue;
                    };
                    let died = (ev.fflags & DEATH_NOTES) != 0;
                    match &entry.role {
                        WatchRole::DataRoot => out.root_changed = true,
                        WatchRole::ConvDir => out.conv_dir_changed = true,
                        WatchRole::AnnDir => out.ann_dir_changed = true,
                        WatchRole::SummariesDb | WatchRole::SummariesWal => {
                            out.summaries_changed = true;
                        }
                        WatchRole::ConvDb(cid) | WatchRole::ConvWal(cid) => {
                            out.dirty_cids.insert(cid.clone());
                            if died {
                                out.reattach_cids.insert(cid.clone());
                            }
                        }
                        WatchRole::AnnFile(_) => out.ann_file_changed = true,
                    }
                    if died {
                        dead_roles.push(entry.role.clone());
                    }
                }
                if (n as usize) < buf.len() {
                    break;
                }
            }
            for role in dead_roles {
                self.remove_role(&role);
            }
            out
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use crate::ledger::is_safe_id;
    use std::ffi::{c_char, c_void, CString};
    use std::os::unix::ffi::OsStrExt;

    const IN_NONBLOCK: i32 = 0x0000_0800;
    const IN_CLOEXEC: i32 = 0x0008_0000;
    const IN_MODIFY: u32 = 0x0000_0002;
    const IN_ATTRIB: u32 = 0x0000_0004;
    const IN_CLOSE_WRITE: u32 = 0x0000_0008;
    const IN_MOVED_FROM: u32 = 0x0000_0040;
    const IN_MOVED_TO: u32 = 0x0000_0080;
    const IN_CREATE: u32 = 0x0000_0100;
    const IN_DELETE: u32 = 0x0000_0200;
    const IN_DELETE_SELF: u32 = 0x0000_0400;
    const IN_MOVE_SELF: u32 = 0x0000_0800;
    const IN_Q_OVERFLOW: u32 = 0x0000_4000;
    const IN_IGNORED: u32 = 0x0000_8000;
    const DIR_MASK: u32 = IN_MODIFY
        | IN_ATTRIB
        | IN_CLOSE_WRITE
        | IN_MOVED_FROM
        | IN_MOVED_TO
        | IN_CREATE
        | IN_DELETE
        | IN_DELETE_SELF
        | IN_MOVE_SELF;

    #[repr(C)]
    struct InotifyEvent {
        wd: i32,
        mask: u32,
        cookie: u32,
        len: u32,
    }

    extern "C" {
        fn inotify_init1(flags: i32) -> i32;
        fn inotify_add_watch(fd: i32, pathname: *const c_char, mask: u32) -> i32;
        fn inotify_rm_watch(fd: i32, wd: i32) -> i32;
        fn read(fd: i32, buf: *mut c_void, count: usize) -> isize;
        fn close(fd: i32) -> i32;
    }

    pub(crate) struct OsWatcher {
        fd: i32,
        root_wd: Option<i32>,
        conv_wd: Option<i32>,
        ann_wd: Option<i32>,
        pub(crate) unwatched_cids: HashSet<String>,
        pub(crate) ann_has_unwatched: bool,
    }

    impl Drop for OsWatcher {
        fn drop(&mut self) {
            if self.fd >= 0 {
                unsafe {
                    close(self.fd);
                }
                self.fd = -1;
            }
        }
    }

    impl OsWatcher {
        pub(crate) fn new() -> Self {
            let fd = unsafe { inotify_init1(IN_NONBLOCK | IN_CLOEXEC) };
            Self {
                fd,
                root_wd: None,
                conv_wd: None,
                ann_wd: None,
                unwatched_cids: HashSet::new(),
                ann_has_unwatched: false,
            }
        }

        pub(crate) fn is_active(&self) -> bool {
            self.fd >= 0
        }

        fn add_dir_watch(&self, path: &Path) -> Option<i32> {
            if self.fd < 0 {
                return None;
            }
            let cpath = CString::new(path.as_os_str().as_bytes()).ok()?;
            let wd = unsafe { inotify_add_watch(self.fd, cpath.as_ptr(), DIR_MASK) };
            (wd >= 0).then_some(wd)
        }

        fn reset_all_watches(&mut self) {
            if self.fd >= 0 {
                for slot in [&mut self.root_wd, &mut self.conv_wd, &mut self.ann_wd] {
                    if let Some(wd) = slot.take() {
                        unsafe {
                            let _ = inotify_rm_watch(self.fd, wd);
                        }
                    }
                }
            } else {
                self.root_wd = None;
                self.conv_wd = None;
                self.ann_wd = None;
            }
        }

        pub(crate) fn ensure_core_watches(
            &mut self,
            data_root: &Path,
            conv_dir: &Path,
            ann_dir: &Path,
            _summaries_db: &Path,
            _summaries_wal: &Path,
        ) {
            if self.root_wd.is_none() {
                self.root_wd = self.add_dir_watch(data_root);
            }
            if self.conv_wd.is_none() {
                self.conv_wd = self.add_dir_watch(conv_dir);
            }
            if self.ann_wd.is_none() {
                self.ann_wd = self.add_dir_watch(ann_dir);
            }
        }

        pub(crate) fn has_conv_dir_watch(&self) -> bool {
            self.conv_wd.is_some()
        }

        pub(crate) fn has_root_watch(&self) -> bool {
            self.root_wd.is_some()
        }

        pub(crate) fn has_ann_dir_watch(&self) -> bool {
            self.ann_wd.is_some()
        }

        pub(crate) fn watch_conv_cid(&mut self, _conv_dir: &Path, _cid: &str, _has_wal: bool) {}
        pub(crate) fn unwatch_conv_cid(&mut self, _cid: &str) {}
        pub(crate) fn sync_ann_watches(&mut self, _ann_dir: &Path) {}

        pub(crate) fn drain(&mut self) -> RawOsEvents {
            let mut out = RawOsEvents::default();
            if self.fd < 0 {
                out.fallback_full = true;
                return out;
            }
            let mut buf = [0u8; 8192];
            let hdr_size = std::mem::size_of::<InotifyEvent>();
            loop {
                let n = unsafe { read(self.fd, buf.as_mut_ptr().cast::<c_void>(), buf.len()) };
                if n <= 0 {
                    break;
                }
                let total = n as usize;
                let mut off = 0usize;
                while off + hdr_size <= total {
                    let ev = unsafe {
                        std::ptr::read_unaligned(buf.as_ptr().add(off).cast::<InotifyEvent>())
                    };
                    let name_start = off + hdr_size;
                    let name_len = ev.len as usize;
                    if name_start + name_len > total {
                        break;
                    }
                    let name_bytes = &buf[name_start..name_start + name_len];
                    let nul = name_bytes
                        .iter()
                        .position(|&b| b == 0)
                        .unwrap_or(name_bytes.len());
                    let name = std::str::from_utf8(&name_bytes[..nul]).unwrap_or("");
                    off = name_start + name_len;

                    if (ev.mask & IN_Q_OVERFLOW) != 0 {
                        self.reset_all_watches();
                        out.fallback_full = true;
                        continue;
                    }
                    let self_gone = (ev.mask & (IN_DELETE_SELF | IN_MOVE_SELF | IN_IGNORED)) != 0;
                    if Some(ev.wd) == self.root_wd {
                        if self_gone {
                            self.reset_all_watches();
                            out.root_changed = true;
                            out.conv_dir_changed = true;
                            out.ann_dir_changed = true;
                        } else if name.starts_with("conversation_summaries.db") {
                            out.summaries_changed = true;
                        } else if name == "conversations"
                            || name == "annotations"
                            || name.is_empty()
                        {
                            out.root_changed = true;
                        }
                    } else if Some(ev.wd) == self.conv_wd {
                        if self_gone {
                            self.conv_wd = None;
                            out.conv_dir_changed = true;
                        } else if let Some(cid) = name
                            .strip_suffix(".db-wal")
                            .or_else(|| name.strip_suffix(".db"))
                        {
                            if is_safe_id(cid) {
                                out.dirty_cids.insert(cid.to_string());
                            }
                        } else if (ev.mask & (IN_CREATE | IN_DELETE | IN_MOVED_FROM | IN_MOVED_TO))
                            != 0
                        {
                            out.conv_dir_changed = true;
                        }
                    } else if Some(ev.wd) == self.ann_wd {
                        if self_gone {
                            self.ann_wd = None;
                            out.ann_dir_changed = true;
                        } else {
                            out.ann_file_changed = true;
                        }
                    }
                }
            }
            out
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod imp {
    use super::*;

    pub(crate) struct OsWatcher {
        pub(crate) unwatched_cids: HashSet<String>,
        pub(crate) ann_has_unwatched: bool,
    }

    impl OsWatcher {
        pub(crate) fn new() -> Self {
            Self {
                unwatched_cids: HashSet::new(),
                ann_has_unwatched: true,
            }
        }
        pub(crate) fn is_active(&self) -> bool {
            false
        }
        pub(crate) fn ensure_core_watches(
            &mut self,
            _: &Path,
            _: &Path,
            _: &Path,
            _: &Path,
            _: &Path,
        ) {
        }
        pub(crate) fn has_conv_dir_watch(&self) -> bool {
            false
        }
        pub(crate) fn has_root_watch(&self) -> bool {
            false
        }
        pub(crate) fn has_ann_dir_watch(&self) -> bool {
            false
        }
        pub(crate) fn watch_conv_cid(&mut self, _: &Path, _: &str, _: bool) {}
        pub(crate) fn unwatch_conv_cid(&mut self, _: &str) {}
        pub(crate) fn sync_ann_watches(&mut self, _: &Path) {}
        pub(crate) fn drain(&mut self) -> RawOsEvents {
            RawOsEvents {
                fallback_full: true,
                ..RawOsEvents::default()
            }
        }
    }
}

pub(crate) use imp::OsWatcher;
