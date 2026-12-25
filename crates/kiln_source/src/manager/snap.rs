//! The snapshot encoding of [`SourceManager`] (spec/source.md
//! "Snapshots", spec/snap.md "Hand-written roots").
//!
//! The manager is a root: it holds locks, a cache keyed by inode numbers
//! and closures, so its encoding is written by hand. Every field is
//! classified below, and `put` and `get` name every field (an exhaustive
//! destructure and a full struct literal), so a new field is a compile
//! error here until it is classified.
//!
//! `SourceManager`:
//!
//! | field | class | how |
//! |---|---|---|
//! | `files` | state | [`FileEntry`] below |
//! | `ranges` | state | as data (buffer ranges and inclusions, in order) |
//! | `expansions` | state | as data (24-byte entries, bulk) |
//! | `macro_names` | state | as data |
//! | `presumed_names` | state | as data |
//! | `kinds` | state | as data |
//! | `by_path` | rebuilt | canonical path and fresh metadata of each on-disk buffer, in id order |
//! | `alloc` | state | as data (the allocation frontiers) |
//! | `last_file`, `prev_file`, `last_expansion` | transient | lookup hints, restored as 0 |
//! | `guarded` | state | as data |
//! | `empty_macros`, `macro_output`, `restored_file_end` | transient | source-only macro evidence starts empty, the restored file frontier comes from `alloc` |
//! | `macro_prefix_map` | configuration | not stored: the consumer sets it from its own command line (validated by the snapshot's configuration fingerprint) |
//! | `source_path_style` | configuration | not stored, as `macro_prefix_map` |
//! | `work_dir` | configuration | not stored, as `macro_prefix_map` (relative lazy buffer paths resolve against `work_dir` on demand) |
//! | `overlay` | configuration | not stored: a restored manager has none (spec/source.md "Overlay") |
//! | `overlay_dirs` | rebuilt (lost) | the overlay's per-run directory cache, empty in a restored manager |
//! | `overlay_failures` | rebuilt (lost) | the run's failed overlay loads, empty in a restored manager |
//! | `range_boundaries` | transient | lazily-built interior boundary index, restored empty |
//! | `partial_bases` | state | sorted raw base locations recreated from partial image location tables |
//! | `volatile_locs` | state | sorted file locations of `_Pragma` runs and `__COUNTER__` expansions |
//! | `gcc_names` | state | as data |
//! | `unit_entry` | transient | the run's main file, command line buffers and `#include` directives: the consumer's preprocessor tells its own |
//!
//! `FileEntry`:
//!
//! | field | class | how |
//! |---|---|---|
//! | `name`, `loaded` (`start`, `len`, `origin`) | state | loaded buffers carry `start`, effective `name`, `len`, and `origin` (a disk buffer restores as `Origin::Lazy`, a virtual buffer as itself, an overlaid one as a lazy buffer with inline text); identify-only entries (`loaded == None`) carry `start == 0`, `len == 0`, and `identified_path` (`IDENTIFIED` tag, re-`stat`ed in `rebuild_by_path`, zero bytes read) |
//! | `identified_path` | state | optional disk path for an identify-only entry |
//! | `origin` (`Lazy::copy`) | rebuilt (lost) | a closure: a lazy buffer whose copy was already used is carried with its text inline; an unread one loses its copy |
//! | `body` | state / rebuilt | a virtual buffer's text inline; a disk buffer's text is re-read from the file on first use, its load report recomputed then |
//! | `lines` | rebuilt | the line-start cache, recomputed on first use |
//! | `line_directives` | state | as data |

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicU32;
use std::sync::{Mutex, OnceLock, RwLock};

use kiln_snap::{Desc, Reader, Schema, SchemaHash, Snap, SnapError, Writer};

use super::{
    Alloc, Body, Entry, FILE_SPACE_END, FileEntry, FileKind, FileRange, LazyOutcome, LineDirective,
    LoadedEntry, MACRO_SPACE_END, Origin, SourceManager, lock,
};
use crate::fx::FxHashMap;
use crate::hash::content_hash;
use crate::loc::{FileId, Loc, MACRO_BIT, Span};

/// How a buffer's text is carried ([`FileEntry`]'s encoding tag).
const VIRTUAL: u8 = 0;
/// On disk: path and content hash; the text is read on first use.
const ON_DISK: u8 = 1;
/// A lazy buffer whose recorded copy was used: path, hash and the text.
const RECORDED: u8 = 2;
/// Identify-only entry with an optional disk path. Identifying it reads
/// zero content bytes and uses zero file location space.
const IDENTIFIED: u8 = 3;

/// Buffers (spec/source.md "Snapshots"); see the module docs for the
/// field classification.
impl Snap for FileEntry {
    fn put(&self, w: &mut Writer) {
        let FileEntry { name: _, identified_path, loaded, body, lines: _, line_directives } = self;
        self.start().put(w);
        w.str(self.name());
        self.len().put(w);
        match loaded.get() {
            None => {
                w.u8(IDENTIFIED);
                identified_path.put(w);
            }
            Some(l) => {
                let text = || body.get().map_or("", |b| &b.text);
                match &l.origin {
                    Origin::Virtual => {
                        w.u8(VIRTUAL);
                        w.str(text());
                    }
                    Origin::Disk => {
                        w.u8(ON_DISK);
                        PathBuf::from(self.name()).put(w);
                        content_hash(text().as_bytes()).put(w);
                    }
                    Origin::ExpectedDisk { path, .. } => {
                        w.u8(ON_DISK);
                        path.put(w);
                        content_hash(text().as_bytes()).put(w);
                    }
                    // The text is the overlay's or a recorded fallback copy, not the
                    // disk's: carried inline, as a lazy buffer whose recorded copy was used.
                    Origin::Overlay | Origin::RecordedCopy => {
                        w.u8(RECORDED);
                        PathBuf::from(self.name()).put(w);
                        content_hash(text().as_bytes()).put(w);
                        w.str(text());
                    }
                    Origin::Lazy { path, hash, .. } => {
                        let copied = body.get().filter(|b| b.outcome == LazyOutcome::Copy);
                        w.u8(if copied.is_some() { RECORDED } else { ON_DISK });
                        path.put(w);
                        hash.put(w);
                        if let Some(b) = copied {
                            w.str(&b.text);
                        }
                    }
                }
            }
        }
        line_directives.put(w);
    }

    fn get(r: &mut Reader<'_>) -> Result<Self, SnapError> {
        let start = u32::get(r)?;
        let name = Box::<str>::get(r)?;
        let len = u32::get(r)?;
        let text = |r: &mut Reader<'_>, outcome| {
            let t = r.str()?;
            if t.len() != len as usize {
                return Err(r.invalid::<Self>("buffer text of the wrong length"));
            }
            Ok(Body {
                text: t.into(),
                original: OnceLock::new(),
                report: super::LoadReport::default(),
                outcome,
            })
        };
        let tag = r.u8()?;
        let (identified_path, loaded_entry, body) = if tag == IDENTIFIED {
            if start != 0 || len != 0 {
                return Err(r.invalid::<Self>("identify-only entry with nonzero range"));
            }
            let identified_path = Option::<PathBuf>::get(r)?;
            (identified_path, None, None)
        } else {
            if start == 0 || u64::from(start) + u64::from(len) >= FILE_SPACE_END {
                return Err(r.invalid::<Self>("buffer outside the file location space"));
            }
            let (origin, body) = match tag {
                VIRTUAL => (Origin::Virtual, Some(text(r, LazyOutcome::Disk)?)),
                ON_DISK | RECORDED => {
                    let path = PathBuf::get(r)?;
                    let hash = u64::get(r)?;
                    let body =
                        if tag == RECORDED { Some(text(r, LazyOutcome::Copy)?) } else { None };
                    (
                        Origin::Lazy {
                            path,
                            hash,
                            copy: None,
                            path_verified: OnceLock::new(),
                            live_name: OnceLock::new(),
                        },
                        body,
                    )
                }
                t => return Err(r.bad_tag::<Self>(u64::from(t), 3)),
            };
            (None, Some(LoadedEntry { start, len, origin, name: None }), body)
        };
        let line_directives = RwLock::<Vec<LineDirective>>::get(r)?;
        {
            let dirs = line_directives.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            if (loaded_entry.is_none() && !dirs.is_empty())
                || dirs.windows(2).any(|p| p[0].offset >= p[1].offset)
                || dirs.iter().any(|d| d.offset > len || d.phys_line == 0)
            {
                return Err(r.invalid::<Self>("line directives out of order or range"));
            }
        }
        let loaded = OnceLock::new();
        if let Some(l) = loaded_entry {
            let _ = loaded.set(l);
        }
        let cell = OnceLock::new();
        if let Some(b) = body {
            let _ = cell.set(b);
        }
        Ok(FileEntry {
            name,
            identified_path,
            loaded,
            body: cell,
            lines: OnceLock::new(),
            line_directives,
        })
    }

    const SCHEMA_HASH: u64 = SchemaHash::new("root", "FileEntry")
        .note("FileEntry: tag 0 text | tag 1 path hash | tag 2 path hash text | tag 3 opt-path")
        .field::<u32>("start")
        .field::<Box<str>>("name")
        .field::<u32>("len")
        .field::<PathBuf>("path")
        .field::<Option<PathBuf>>("identified_path")
        .field::<u64>("hash")
        .field::<String>("text")
        .skip("lines", "OnceLock<Box<[u32]>>")
        .field::<RwLock<Vec<LineDirective>>>("line_directives")
        .finish();
    fn schema(s: &mut Schema) {
        let d = Desc::new("root")
            .hash(Self::SCHEMA_HASH)
            .note("FileEntry: tag 0 text | tag 1 path hash | tag 2 path hash text | tag 3 opt-path")
            .field::<u32>("start")
            .field::<Box<str>>("name")
            .field::<u32>("len")
            .field::<PathBuf>("path")
            .field::<Option<PathBuf>>("identified_path")
            .field::<u64>("hash")
            .field::<String>("text")
            .skip::<OnceLock<Box<[u32]>>>("lines")
            .field::<RwLock<Vec<LineDirective>>>("line_directives");
        if s.register::<Self>(d) {
            u32::schema(s);
            Box::<str>::schema(s);
            PathBuf::schema(s);
            Option::<PathBuf>::schema(s);
            u64::schema(s);
            String::schema(s);
            RwLock::<Vec<LineDirective>>::schema(s);
        }
    }
}

/// The source manager as a snapshot root (spec/source.md "Snapshots");
/// see the module docs for the field classification. Decoding builds a
/// fresh manager in which every [`FileId`] and [`Loc`] is unchanged, then
/// re-identifies the on-disk buffers (`by_path`) by `stat`ing their paths.
impl Snap for SourceManager {
    fn put(&self, w: &mut Writer) {
        let SourceManager {
            files,
            ranges,
            expansions,
            macro_names,
            presumed_names,
            kinds,
            by_path: _,
            alloc,
            last_file: _,
            prev_file: _,
            last_expansion: _,
            guarded,
            macro_prefix_map: _,
            source_path_style: _,
            work_dir: _,
            gcc_names,
            overlay: _,
            overlay_dirs: _,
            overlay_failures: _,
            range_boundaries: _,
            empty_macros: _,
            macro_output: _,
            source_path_uses: _,
            restored_file_end: _,
            partial_bases,
            volatile_locs,
            unit_entry: _,
        } = self;
        presumed_names.put(w);
        files.put(w);
        ranges.put(w);
        expansions.put(w);
        macro_names.put(w);
        kinds.put(w);
        guarded.put(w);
        gcc_names.put(w);
        alloc.put(w);
        partial_bases.put(w);
        volatile_locs.put(w);
    }

    fn get(r: &mut Reader<'_>) -> Result<Self, SnapError> {
        use kiln_snap::timing::timed;
        let presumed_names = timed(r, "SourceManager.presumed_names")?;
        let files: super::AppendVec<FileEntry> = timed(r, "SourceManager.files")?;
        let ranges: super::AppendVec<FileRange> = timed(r, "SourceManager.ranges")?;
        let expansions: super::AppendVec<Entry> = timed(r, "SourceManager.expansions")?;
        let macro_names = timed(r, "SourceManager.macro_names")?;
        let kinds = timed(r, "SourceManager.kinds")?;
        let guarded: Mutex<FxHashMap<FileId, Box<str>>> = timed(r, "SourceManager.guarded")?;
        let gcc_names: Mutex<FxHashMap<FileId, Box<str>>> = timed(r, "SourceManager.gcc_names")?;
        let alloc: Mutex<Alloc> = timed(r, "SourceManager.alloc")?;
        let partial_bases: RwLock<Vec<u32>> = timed(r, "SourceManager.partial_bases")?;
        let volatile_locs: RwLock<Vec<Loc>> = timed(r, "SourceManager.volatile_locs")?;
        let restored_file_end =
            alloc.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next_file;
        let sm = SourceManager {
            files,
            ranges,
            expansions,
            macro_names,
            presumed_names,
            kinds,
            by_path: Mutex::new(super::FileIndex::default()),
            alloc,
            last_file: AtomicU32::new(0),
            prev_file: AtomicU32::new(0),
            last_expansion: AtomicU32::new(0),
            guarded,
            macro_prefix_map: OnceLock::new(),
            source_path_style: OnceLock::new(),
            work_dir: OnceLock::new(),
            gcc_names,
            overlay: OnceLock::new(),
            overlay_dirs: Mutex::new(super::DirCache::default()),
            overlay_failures: super::LoadFailures::default(),
            range_boundaries: RwLock::new(super::RangeBoundaryIndex::default()),
            empty_macros: RwLock::new(Vec::new()),
            macro_output: RwLock::default(),
            source_path_uses: Mutex::default(),
            restored_file_end: u32::try_from(restored_file_end).unwrap_or(u32::MAX),
            partial_bases,
            volatile_locs,
            unit_entry: RwLock::default(),
        };
        if let Err(why) =
            kiln_snap::timing::timed_part("SourceManager check", || sm.check_restored())
        {
            return Err(r.invalid::<Self>(why));
        }
        kiln_snap::timing::timed_part("SourceManager by_path rebuild", || sm.rebuild_by_path());
        Ok(sm)
    }

    const SCHEMA_HASH: u64 = SchemaHash::new("root", "SourceManager")
        .field::<super::AppendVec<Box<str>>>("presumed_names")
        .field::<super::AppendVec<FileEntry>>("files")
        .field::<super::AppendVec<FileRange>>("ranges")
        .field::<super::AppendVec<Entry>>("expansions")
        .field::<super::AppendVec<(Loc, Span)>>("macro_names")
        .field::<RwLock<Vec<(u32, FileKind)>>>("kinds")
        .field::<Mutex<FxHashMap<FileId, Box<str>>>>("guarded")
        .field::<Mutex<FxHashMap<FileId, Box<str>>>>("gcc_names")
        .field::<Mutex<Alloc>>("alloc")
        .field::<RwLock<Vec<u32>>>("partial_bases")
        .field::<RwLock<Vec<Loc>>>("volatile_locs")
        .finish();
    fn schema(s: &mut Schema) {
        let d = Desc::new("root")
            .hash(Self::SCHEMA_HASH)
            .field::<super::AppendVec<Box<str>>>("presumed_names")
            .field::<super::AppendVec<FileEntry>>("files")
            .field::<super::AppendVec<FileRange>>("ranges")
            .field::<super::AppendVec<Entry>>("expansions")
            .field::<super::AppendVec<(Loc, Span)>>("macro_names")
            .field::<RwLock<Vec<(u32, FileKind)>>>("kinds")
            .field::<Mutex<FxHashMap<FileId, Box<str>>>>("guarded")
            .field::<Mutex<FxHashMap<FileId, Box<str>>>>("gcc_names")
            .field::<Mutex<Alloc>>("alloc")
            .field::<RwLock<Vec<u32>>>("partial_bases")
            .field::<RwLock<Vec<Loc>>>("volatile_locs");
        if s.register::<Self>(d) {
            super::AppendVec::<Box<str>>::schema(s);
            super::AppendVec::<FileEntry>::schema(s);
            super::AppendVec::<FileRange>::schema(s);
            super::AppendVec::<Entry>::schema(s);
            super::AppendVec::<(Loc, Span)>::schema(s);
            RwLock::<Vec<(u32, FileKind)>>::schema(s);
            Mutex::<FxHashMap<FileId, Box<str>>>::schema(s);
            Mutex::<Alloc>::schema(s);
            RwLock::<Vec<u32>>::schema(s);
            RwLock::<Vec<Loc>>::schema(s);
        }
    }
}

impl SourceManager {
    /// The cross-table checks of a decoded manager: the invariants the
    /// creation paths establish and the queries rely on without a check
    /// (ranges and entries tile their halves of the location space in
    /// order, every link of an entry points below it, every id and index is
    /// in range). The snapshot comes from the same build, so this guards
    /// against corruption, not a different layout.
    fn check_restored(&self) -> Result<(), &'static str> {
        let nfiles = self.files.len();
        let names = self.presumed_names.len();
        // Buffer ranges: each loaded buffer has its own range before any
        // inclusion ranges of it; identify-only entries have no range. Ranges
        // tile [1, next_file) contiguously.
        let mut next_file = 1u64;
        let mut own_seen = vec![false; nfiles as usize];
        for i in 0..self.ranges.len() {
            let Some(r) = self.ranges.get(i) else { return Err("missing range") };
            let Some(f) = self.files.get(r.file.0) else { return Err("range of an unknown file") };
            if !f.is_loaded() || r.len != f.len() || u64::from(r.start) != next_file {
                return Err("buffer ranges do not tile the file location space");
            }
            if r.spelling.is_some_and(|n| n >= names) || r.gcc_spelling.is_some_and(|n| n >= names)
            {
                return Err("source spelling of an unknown name");
            }
            let idx = r.file.0 as usize;
            if r.start == f.start() {
                if r.included_from.is_valid() || own_seen[idx] {
                    return Err("buffer ranges do not tile the file location space");
                }
                own_seen[idx] = true;
            } else if !own_seen[idx] {
                return Err("buffer ranges do not tile the file location space");
            }
            next_file += u64::from(r.len) + 1;
        }
        for i in 0..nfiles {
            let Some(f) = self.files.get(i) else { return Err("missing buffer") };
            if own_seen[i as usize] != f.is_loaded() {
                return Err("a buffer without its own range");
            }
        }
        // Expansion entries: contiguous from `MACRO_BIT`; every location an
        // entry holds was allocated before it; one macro name per macro
        // entry, in order.
        let mut next_macro = u64::from(MACRO_BIT);
        let mut name_i = 0;
        let allocated = |l: Loc, below: u64| {
            l.is_valid() && u64::from(l.0) < if l.is_macro() { below } else { next_file }
        };
        for i in 0..self.expansions.len() {
            let Some(e) = self.expansions.get(i) else { return Err("missing expansion entry") };
            let base = u64::from(e.base.0);
            let len = u64::from(e.len());
            let spelled = |l: Loc| {
                let end = u64::from(l.0) + len;
                allocated(l, base) && if l.is_macro() { end < base } else { end < next_file }
            };
            if base != next_macro
                || !spelled(e.spelling)
                || e.file_spelling.is_macro()
                || !spelled(e.file_spelling)
                || !allocated(e.expansion.lo, base)
                || !allocated(e.expansion.hi, base)
            {
                return Err("expansion entries out of order or pointing forward");
            }
            if e.is_macro_kind() {
                let Some(&(b, name)) = self.macro_names.get(name_i) else {
                    return Err("macro entry without a name");
                };
                if b != e.base || !allocated(name.lo, base) || !allocated(name.hi, base) {
                    return Err("macro name of the wrong entry");
                }
                name_i += 1;
            }
            next_macro = base + len + 1;
        }
        if name_i != self.macro_names.len() || next_macro > MACRO_SPACE_END {
            return Err("macro names without entries");
        }
        let alloc = lock(&self.alloc);
        if alloc.next_file != next_file || alloc.next_macro != next_macro {
            return Err("allocation frontier inconsistent with the tables");
        }
        drop(alloc);
        self.check_restored_tables(nfiles, names, next_file, next_macro)
    }

    /// Secondary table checks of [`Self::check_restored`]: file kinds,
    /// partial bases, volatile locations, line directives, and file-keyed maps.
    fn check_restored_tables(
        &self,
        nfiles: u32,
        names: u32,
        next_file: u64,
        next_macro: u64,
    ) -> Result<(), &'static str> {
        let allocated = |l: Loc, below: u64| {
            l.is_valid() && u64::from(l.0) < if l.is_macro() { below } else { next_file }
        };
        let kinds = self.kinds.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        if kinds.windows(2).any(|p| p[0].0 > p[1].0)
            || kinds.iter().any(|&(l, _)| u64::from(l) >= next_file)
        {
            return Err("file kinds out of order or range");
        }
        drop(kinds);
        let partial = self.partial_bases.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        if partial.windows(2).any(|p| p[0] >= p[1])
            || partial.iter().any(|&b| !allocated(Loc(b), next_macro))
        {
            return Err("partial entry bases out of order or range");
        }
        drop(partial);
        let volatile = self.volatile_locs.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        if volatile.windows(2).any(|p| p[0] >= p[1])
            || volatile.iter().any(|&l| !l.is_file() || u64::from(l.0) >= next_file)
        {
            return Err("volatile locations out of order or range");
        }
        drop(volatile);
        for i in 0..nfiles {
            let Some(f) = self.files.get(i) else { return Err("missing buffer") };
            let dirs = f.line_directives.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            if dirs.iter().any(|d| d.name.is_some_and(|n| n >= names)) {
                return Err("line directive names an unknown presumed name");
            }
        }
        for map in [&self.guarded, &self.gcc_names] {
            if lock(map).keys().any(|f| f.0 >= nfiles) {
                return Err("table keyed by an unknown file");
            }
        }
        Ok(())
    }

    /// Re-identifies every on-disk and identify-only buffer by its path
    /// (joined to [`Self::work_dir`]), in id order (a later buffer of the same
    /// file wins, as when it was loaded). A file that is gone is left out:
    /// loading it again fails as it would.
    pub(super) fn rebuild_by_path(&self) {
        let mut by_path = lock(&self.by_path);
        *by_path = super::FileIndex::default();
        let wd = self.work_dir();
        for i in 0..self.files.len() {
            let Some(f) = self.files.get(i) else { continue };
            let Some(path) = f.disk_path() else { continue };
            let disk = wd.join(path);
            let Ok(meta) = fs::metadata(&disk) else { continue };
            if let Ok(identity) = by_path.disk_identity(&disk, &meta, None) {
                by_path.insert(&identity, FileId(i));
            }
        }
    }
}
