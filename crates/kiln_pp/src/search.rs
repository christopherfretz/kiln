//! The header search list: clang's `InitHeaderSearch` (`AddPath`,
//! `Realize`, `RemoveDuplicates`) and the file-system seam
//! ([`HeaderFs`]) the resolver looks files up through.
//!
//! The driver turns its command line into an ordered list of
//! [`SearchDirSpec`]s (user `-iquote` / `-I` / `-isystem` / `-idirafter` in
//! command-line order, then the toolchain's internal directories, exactly
//! as clang's driver passes them to `cc1`); [`SearchList::build`] then
//! drops nonexistent and duplicate directories and orders the groups the
//! way clang does. See `spec/pp.md` "Header search".

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

use kiln_source::{
    CanonicalPathAliases, DirCache, FileId, FileOrigin, LoadFailures, Overlay, Resolved,
    SourceManager, WorkDir,
};

use crate::include::{
    SkippedDroppedDirReason, SkippedOpaqueReason, SkippedProbeOrigin, SkippedTargetKey,
};

/// Maximum size of a single unread skipped `#include` target read for
/// transitive lex verification (WP-5271). Larger files fail closed.
const MAX_SKIPPED_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Result of probing one candidate path through a [`SkippedHeaderFs`] (WP-5271,
/// WP-5477).
#[derive(Clone, Debug)]
pub enum SkippedFsProbe {
    /// Regular file found at this candidate path.
    Found {
        /// Canonical identity for memoization and cycle detection.
        key: SkippedTargetKey,
        /// Existing `FileId` in `sm`, if this file is already known to `sm`.
        sm_file: Option<FileId>,
        /// UTF-8 text when `need_text` was requested; `None` when omitted.
        text: Option<Arc<str>>,
        /// Storage layer that answered this probe.
        origin: SkippedProbeOrigin,
        /// Resolved canonical identity string (canonical disk path,
        /// `"overlay:<id>"`, or `"memory:<key>"`).
        identity: String,
    },
    /// Definitively does not exist as a regular file at this candidate path
    /// (missing or directory; header search continues to the next search dir).
    Missing {
        /// Storage layer that answered this probe.
        origin: SkippedProbeOrigin,
    },
    /// Existence could not be proved absent or the regular file could not be
    /// safely read/decoded (I/O permission error, special file, oversized file,
    /// invalid UTF-8, overlay loader failure). Callers fail closed.
    Opaque {
        /// Storage layer that answered this probe.
        origin: SkippedProbeOrigin,
        /// Specific reason this probe failed closed.
        reason: SkippedOpaqueReason,
    },
}

/// Read-only, side-effect-free filesystem snapshot for resolving and reading
/// skipped `#include` targets after preprocessing (WP-5271).
pub trait SkippedHeaderFs: std::fmt::Debug + Send + Sync {
    /// Probes one candidate `path` without mutating `sm`.
    fn probe_file(&self, sm: &SourceManager, path: &str, need_text: bool) -> SkippedFsProbe;
}

fn decode_skipped_utf8(bytes: &[u8]) -> Result<Arc<str>, SkippedOpaqueReason> {
    if bytes.len() as u64 > MAX_SKIPPED_FILE_BYTES {
        return Err(SkippedOpaqueReason::TooLarge);
    }
    let s = std::str::from_utf8(bytes).map_err(|_| SkippedOpaqueReason::InvalidUtf8)?;
    Ok(Arc::from(s))
}

fn sm_file_probe_origin(sm: &SourceManager, sm_file: Option<FileId>) -> SkippedProbeOrigin {
    match sm_file.map(|fid| sm.file_origin(fid)) {
        Some(FileOrigin::Overlay) => SkippedProbeOrigin::Overlay,
        Some(FileOrigin::Virtual) => SkippedProbeOrigin::InMemory,
        _ => SkippedProbeOrigin::Disk,
    }
}

/// The group a search directory was given in (clang
/// `frontend::IncludeDirGroup`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
pub enum DirGroup {
    /// `-iquote`: searched for `"..."` includes only.
    Quoted,
    /// `-I`: user directories.
    Angled,
    /// `-isystem`, `-internal-isystem`: system directories.
    System,
    /// `-internal-externc-isystem`: system directories whose headers are
    /// implicitly `extern "C"` (line-marker flag 4).
    ExternCSystem,
    /// `-c-isystem`: system directory for C only.
    CSystem,
    /// `-cxx-isystem`: system directory for C++ only.
    CxxSystem,
    /// `-idirafter`: system directories searched last.
    After,
}

/// How a directory (and the headers found in it) is classified (clang
/// `SrcMgr::CharacteristicKind`), ordered `User < System < ExternCSystem`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default, kiln_snap::Snap)]
pub enum Characteristic {
    /// A user header.
    #[default]
    User,
    /// A system header (warnings suppressed; line-marker flag 3).
    System,
    /// An `extern "C"` system header (flags 3 4).
    ExternCSystem,
}

impl Characteristic {
    /// System or extern-C system.
    pub fn is_system(self) -> bool {
        self != Characteristic::User
    }

    /// The characteristic of a directory in `group`.
    pub fn of_group(group: DirGroup) -> Characteristic {
        match group {
            DirGroup::Quoted | DirGroup::Angled => Characteristic::User,
            DirGroup::ExternCSystem => Characteristic::ExternCSystem,
            DirGroup::System | DirGroup::CSystem | DirGroup::CxxSystem | DirGroup::After => {
                Characteristic::System
            }
        }
    }
}

/// Where a search directory came from (WP-4218): the command line
/// ([`SearchDirOrigin::User`]), or which part of the toolchain added it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, kiln_snap::Snap)]
pub enum SearchDirOrigin {
    /// A directory given on the command line (`-iquote`, `-I`, `-isystem`,
    /// `-c-isystem`, `-cxx-isystem`, `-idirafter`, `-iwithprefix*`).
    #[default]
    User,
    /// The C++ standard library (`libstdc++` or `libc++`).
    CxxStdlib,
    /// The compiler's resource directory (`<resource>/include`,
    /// `<resource>/include-clang22`).
    ResourceDir,
    /// A toolchain system directory (`<sysroot>/usr/local/include`,
    /// `<gcc>/../../../../<triple>/include`).
    System,
    /// A toolchain `extern "C"` system directory
    /// (`<sysroot>/usr/include/<multiarch>`, `<sysroot>/include`,
    /// `<sysroot>/usr/include`).
    ExternCSystem,
}

impl SearchDirOrigin {
    /// Whether the directory was added by the toolchain rather than the
    /// command line.
    pub fn is_toolchain(self) -> bool {
        self != SearchDirOrigin::User
    }
}

/// One requested search directory.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SearchDirSpec {
    /// The path as given, before the search list is realized.
    pub path: String,
    /// Its group.
    pub group: DirGroup,
    /// Where this directory came from (WP-4218). Directories with any
    /// non-[`SearchDirOrigin::User`] origin are toolchain directories
    /// (`Self::is_toolchain`).
    pub origin: SearchDirOrigin,
}

impl SearchDirSpec {
    /// A spec of a directory the command line gave.
    pub fn new(path: impl Into<String>, group: DirGroup) -> SearchDirSpec {
        SearchDirSpec { path: path.into(), group, origin: SearchDirOrigin::User }
    }

    /// A spec of one of the toolchain's own directories.
    pub fn of_toolchain(
        path: impl Into<String>,
        group: DirGroup,
        origin: SearchDirOrigin,
    ) -> SearchDirSpec {
        debug_assert!(origin.is_toolchain(), "of_toolchain requires a non-User SearchDirOrigin");
        SearchDirSpec { path: path.into(), group, origin }
    }

    /// Whether this spec is one of the toolchain's own directories
    /// (derived from [`Self::origin`]).
    pub fn is_toolchain(&self) -> bool {
        self.origin.is_toolchain()
    }
}

/// Why [`SearchList::build`] dropped a requested directory (WP-3275).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
pub enum DropReason {
    /// It does not exist (clang `ignoring nonexistent directory`).
    Nonexistent,
    /// It is the same directory (by identity: a symbolic link to it, or
    /// the same path again) as one searched earlier in its part of the
    /// list, [`DroppedDir::kept`] (clang `ignoring duplicate directory`).
    Duplicate,
    /// A user directory (`-iquote` aside) that is the same directory as
    /// a later system one, which is kept in its place (clang `ignoring
    /// duplicate directory` with `as it is a non-system directory that
    /// duplicates a system directory`).
    DuplicatesSystem,
}

/// A requested search directory [`SearchList::build`] dropped (WP-3275):
/// the search list is unchanged by it, it says what the command named
/// that header search does not search.
#[derive(Clone, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
pub struct DroppedDir {
    /// The path as given.
    pub path: String,
    /// Its group.
    pub group: DirGroup,
    /// One of the toolchain's own directories ([`SearchDirSpec::is_toolchain`]).
    pub toolchain: bool,
    /// Its position among the requested directories (the specs
    /// [`SearchList::build`] was given, in the command's order: the
    /// user's directories, then the toolchain's).
    pub spec: u32,
    /// The position in [`SearchList::dirs`] it would have been searched
    /// at: the number of directories of the list searched before it.
    pub position: u32,
    /// Why it was dropped.
    pub reason: DropReason,
    /// For a duplicate, the position in [`SearchList::dirs`] of the same
    /// directory, which is searched instead.
    pub kept: Option<u32>,
}

/// One directory of the realized search list.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SearchDir {
    /// The spelling used to build header names after realizing the path.
    pub path: String,
    /// The requested directory when GCC would join a different header path.
    requested_path: Option<String>,
    /// The classification of headers found here.
    pub characteristic: Characteristic,
    /// Where this directory came from (WP-4218).
    pub origin: SearchDirOrigin,
    /// The directory's identity (two specs naming the same directory are
    /// duplicates).
    identity: String,
    /// Clean canonical directory identity for post-parse probe logging
    /// (canonical path, `"overlay:<id>"`, or `"memory:<norm>"`).
    canonical_identity: String,
    /// Storage layer that resolved this directory during `SearchList::build`.
    probe_origin: SkippedProbeOrigin,
}

impl SearchDir {
    /// The requested spelling when it gives a different header path from
    /// [`Self::path`] under GCC source-location naming.
    pub fn requested_path(&self) -> Option<&str> {
        self.requested_path.as_deref()
    }
}

/// Self-contained dropped-search-directory dependency record retained on
/// [`SearchList`] for post-parse skipped-include probe logging (WP-5477),
/// independent of `record_lookups` and not serialized in PCH snapshots.
#[derive(Clone, Debug)]
pub(crate) struct DroppedDirProbe {
    pub(crate) path: String,
    pub(crate) group: DirGroup,
    pub(crate) position: usize,
    pub(crate) origin: SkippedProbeOrigin,
    pub(crate) reason: SkippedDroppedDirReason,
}

/// The realized search list: `"..."` includes search all of it, `<...>`
/// includes start at [`angled_start`](Self::angled_start).
#[derive(Clone, Debug, Default)]
pub struct SearchList {
    dirs: Vec<SearchDir>,
    angled_start: usize,
    messages: Vec<String>,
    dropped: Vec<DroppedDir>,
    dropped_probes: Vec<DroppedDirProbe>,
}

impl SearchList {
    /// Builds the list from `specs` (in clang `cc1` order), for C++ when
    /// `cplusplus` (else C), checking existence through `fs` (clang
    /// `InitHeaderSearch::AddPath` + `Realize`).
    pub fn build(specs: &[SearchDirSpec], cplusplus: bool, fs: &mut dyn HeaderFs) -> SearchList {
        let mut messages = Vec::new();
        let mut dropped: Vec<(usize, DropReason, Option<usize>, SkippedProbeOrigin, bool)> =
            Vec::new();
        let mut existing: Vec<(DirGroup, Entry)> = Vec::new();
        for (i, s) in specs.iter().enumerate() {
            let (identity, canonical_identity, probe_origin) = match fs.probe_search_dir(&s.path) {
                Ok(found) => found,
                Err((origin, not_a_dir)) => {
                    messages.push(format!("ignoring nonexistent directory \"{}\"", s.path));
                    dropped.push((i, DropReason::Nonexistent, None, origin, not_a_dir));
                    continue;
                }
            };
            // Clang's FileManager drops one trailing separator from an
            // existing directory's spelling and preserves the root path.
            let path = s.path.strip_suffix('/').filter(|p| !p.is_empty()).unwrap_or(&s.path);
            let dir = SearchDir {
                path: path.to_owned(),
                requested_path: s.path.ends_with("//").then(|| s.path.clone()),
                characteristic: Characteristic::of_group(s.group),
                origin: s.origin,
                identity,
                canonical_identity,
                probe_origin,
            };
            existing.push((s.group, Entry { dir, spec: i }));
        }
        let pick = |g: &[DirGroup]| -> Vec<Entry> {
            existing.iter().filter(|(eg, _)| g.contains(eg)).map(|(_, d)| d.clone()).collect()
        };
        let mut list = pick(&[DirGroup::Quoted]);
        remove_duplicates(&mut list, 0, &mut messages, &mut dropped);
        let num_quoted = list.len();
        list.extend(pick(&[DirGroup::Angled]));
        remove_duplicates(&mut list, num_quoted, &mut messages, &mut dropped);
        let lang_system = if cplusplus { DirGroup::CxxSystem } else { DirGroup::CSystem };
        // clang adds System / ExternCSystem / the language's system group in
        // their order of appearance, then After.
        list.extend(pick(&[DirGroup::System, DirGroup::ExternCSystem, lang_system]));
        list.extend(pick(&[DirGroup::After]));
        remove_duplicates(&mut list, num_quoted, &mut messages, &mut dropped);
        let (dropped, dropped_probes) = dropped_dirs(specs, &list, num_quoted, cplusplus, &dropped);
        let dirs = list.into_iter().map(|e| e.dir).collect();
        SearchList { dirs, angled_start: num_quoted, messages, dropped, dropped_probes }
    }

    /// The directories, in search order.
    pub fn dirs(&self) -> &[SearchDir] {
        &self.dirs
    }

    /// Index of the first directory searched for `<...>` includes (the
    /// number of `-iquote` directories).
    pub fn angled_start(&self) -> usize {
        self.angled_start
    }

    /// The `ignoring ...` notes clang prints under `-v`, in order.
    pub fn messages(&self) -> &[String] {
        &self.messages
    }

    /// The requested directories the list does not search, in the order
    /// they were dropped (the `ignoring ...` notes' order): nonexistent
    /// ones, then duplicates (WP-3275, spec/pp.md "Header search").
    pub fn dropped(&self) -> &[DroppedDir] {
        &self.dropped
    }

    /// Dropped search directories in search-list order for post-parse probe
    /// logging (WP-5477).
    pub(crate) fn dropped_probes(&self) -> &[DroppedDirProbe] {
        &self.dropped_probes
    }

    /// clang's `-v` search-list report: the `ignoring ...` notes, then
    /// `#include "..." search starts here:` ... `End of search list.`
    pub fn verbose_text(&self) -> String {
        let mut s = String::new();
        for m in &self.messages {
            s.push_str(m);
            s.push('\n');
        }
        s.push_str("#include \"...\" search starts here:\n");
        for (i, d) in self.dirs.iter().enumerate() {
            if i == self.angled_start {
                s.push_str("#include <...> search starts here:\n");
            }
            s.push(' ');
            s.push_str(&d.path);
            s.push('\n');
        }
        s.push_str("End of search list.\n");
        s
    }

    /// [`verbose_text`](Self::verbose_text) with each directory's
    /// characteristic: equal text is an equal list (`-v` prints a
    /// directory given as `-I` and as `-isystem` alike). The PCH
    /// snapshot's identity (WP-1403).
    pub fn identity_text(&self) -> String {
        let mut s = String::new();
        for (i, d) in self.dirs.iter().enumerate() {
            if i == self.angled_start {
                s.push_str("<...>:\n");
            }
            let kind = match d.characteristic {
                Characteristic::User => "user",
                Characteristic::System => "system",
                Characteristic::ExternCSystem => "extern-c-system",
            };
            s.push(' ');
            s.push_str(&d.path);
            s.push_str(" (");
            s.push_str(kind);
            s.push_str(")\n");
        }
        if self.angled_start >= self.dirs.len() {
            s.push_str("<...>:\n");
        }
        s
    }
}

/// A directory of the list being built and the spec it came from.
#[derive(Clone)]
struct Entry {
    dir: SearchDir,
    spec: usize,
}

/// clang `RemoveDuplicates` over `list[first..]`: a later duplicate is
/// dropped, except that a user directory duplicated by a later system
/// directory is dropped in favor of the system one. Each drop is noted in
/// `dropped` as (spec, reason, the kept directory's spec).
fn remove_duplicates(
    list: &mut Vec<Entry>,
    first: usize,
    messages: &mut Vec<String>,
    dropped: &mut Vec<(usize, DropReason, Option<usize>, SkippedProbeOrigin, bool)>,
) {
    let mut seen: HashSet<String> = HashSet::new();
    let mut i = first;
    while i < list.len() {
        if seen.insert(list[i].dir.identity.clone()) {
            i += 1;
            continue;
        }
        let first_dup = (first..i).find(|&j| list[j].dir.identity == list[i].dir.identity);
        let mut to_remove = i;
        if list[i].dir.characteristic != Characteristic::User
            && let Some(j) = first_dup
            && list[j].dir.characteristic == Characteristic::User
        {
            to_remove = j;
        }
        messages.push(format!("ignoring duplicate directory \"{}\"", list[i].dir.path));
        let (reason, kept) = if to_remove == i {
            (DropReason::Duplicate, first_dup.map(|j| list[j].spec))
        } else {
            messages.push(
                "  as it is a non-system directory that duplicates a system directory".to_owned(),
            );
            (DropReason::DuplicatesSystem, Some(list[i].spec))
        };
        let drop_origin = list[to_remove].dir.probe_origin;
        dropped.push((list[to_remove].spec, reason, kept, drop_origin, false));
        list.remove(to_remove);
    }
}

/// The [`DroppedDir`]s of the drops [`remove_duplicates`] and the
/// existence check noted, positioned in the realized `list` (its first
/// `num_quoted` directories the `-iquote` ones): where the group order of
/// [`SearchList::build`] would have put each.
fn dropped_dirs(
    specs: &[SearchDirSpec],
    list: &[Entry],
    num_quoted: usize,
    cplusplus: bool,
    dropped: &[(usize, DropReason, Option<usize>, SkippedProbeOrigin, bool)],
) -> (Vec<DroppedDir>, Vec<DroppedDirProbe>) {
    let lang_system = if cplusplus { DirGroup::CxxSystem } else { DirGroup::CSystem };
    // The search order of a spec: its part of the list, its group's
    // place, its position.
    let rank = |i: usize| {
        let g = match specs[i].group {
            DirGroup::Quoted => 0,
            DirGroup::Angled => 1,
            DirGroup::After => 3,
            g if g == lang_system || matches!(g, DirGroup::System | DirGroup::ExternCSystem) => 2,
            // The other language's system group is never searched.
            _ => 4,
        };
        (g, i)
    };
    let to_u32 = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let mut dirs_out = Vec::with_capacity(dropped.len());
    let mut probes_out = Vec::with_capacity(dropped.len());
    for &(i, reason, kept, drop_origin, not_a_dir) in dropped {
        let r = rank(i);
        let position = list.iter().filter(|e| rank(e.spec) < r).count();
        let kept_idx = kept.and_then(|k| {
            let mut part = if specs[i].group == DirGroup::Quoted {
                0..num_quoted
            } else {
                num_quoted..list.len()
            };
            part.find(|&j| list[j].spec == k)
        });
        dirs_out.push(DroppedDir {
            path: specs[i].path.clone(),
            group: specs[i].group,
            toolchain: specs[i].is_toolchain(),
            spec: to_u32(i),
            position: to_u32(position),
            reason,
            kept: kept_idx.map(to_u32),
        });
        // Skip the other language's system group (rank 4: never searched).
        if r.0 < 4 {
            let (probe_origin, probe_reason) = match reason {
                DropReason::Nonexistent => (
                    drop_origin,
                    if not_a_dir {
                        SkippedDroppedDirReason::NotADirectory
                    } else {
                        SkippedDroppedDirReason::Nonexistent
                    },
                ),
                DropReason::Duplicate | DropReason::DuplicatesSystem => {
                    let probe_kept_idx = kept_idx.or_else(|| {
                        // Follow `kept` through any intermediate user dir that was
                        // later superseded by a system dir with the same identity.
                        let mut cur = kept;
                        while let Some(k) = cur {
                            let mut part = if specs[i].group == DirGroup::Quoted {
                                0..num_quoted
                            } else {
                                num_quoted..list.len()
                            };
                            if let Some(j) = part.find(|&j| list[j].spec == k) {
                                return Some(j);
                            }
                            cur = dropped
                                .iter()
                                .find(|d| d.0 == k)
                                .and_then(|d| d.2)
                                .filter(|&next| next != k);
                        }
                        None
                    });
                    if let Some(j) = probe_kept_idx {
                        let kept_dir = &list[j].dir;
                        let origin = if drop_origin == SkippedProbeOrigin::Overlay
                            || kept_dir.probe_origin == SkippedProbeOrigin::Overlay
                        {
                            SkippedProbeOrigin::Overlay
                        } else {
                            drop_origin
                        };
                        (
                            origin,
                            SkippedDroppedDirReason::Duplicate {
                                kept: kept_dir.path.clone(),
                                canonical: kept_dir.canonical_identity.clone(),
                            },
                        )
                    } else {
                        (drop_origin, SkippedDroppedDirReason::Nonexistent)
                    }
                }
            };
            probes_out.push(DroppedDirProbe {
                path: specs[i].path.clone(),
                group: specs[i].group,
                position,
                origin: probe_origin,
                reason: probe_reason,
            });
        }
    }
    (dirs_out, probes_out)
}

/// Joins a header name onto a directory the way `llvm::sys::path::append`
/// does (no separator doubled, nothing normalized).
pub fn join_path(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        return name.to_owned();
    }
    let mut s = String::with_capacity(dir.len() + 1 + name.len());
    s.push_str(dir);
    if !dir.ends_with('/') && !name.starts_with('/') {
        s.push('/');
    }
    s.push_str(name);
    s
}

/// The directory part of a file name as clang's `FileManager` names it:
/// `llvm::sys::path::parent_path`, or `.` when there is none.
pub fn parent_dir(name: &str) -> &str {
    let trimmed = name.trim_end_matches(|c| c != '/');
    if trimmed.is_empty() {
        return ".";
    }
    let p = trimmed.trim_end_matches('/');
    if p.is_empty() { "/" } else { p }
}

/// `p` made absolute against `cwd` with `.` and `..` components removed
/// lexically (clang `make_absolute` + `remove_dots(.., true)`).
pub fn normalize_path(p: &str, cwd: &str) -> String {
    if p.starts_with('/') { normalize(p) } else { normalize(&join_path(cwd, p)) }
}

/// The header name to suggest for including `file` (clang
/// `HeaderSearch::suggestPathToFileForDiagnostics`): `file` relative to
/// the search directory (`dirs`: path, whether a system directory) that
/// is its longest path prefix, spelled `<...>` for a system directory and
/// `"..."` otherwise; failing that, relative to `main_dir` (the main
/// file's directory), or the whole normalized path, both quoted. Paths
/// are compared after [`normalize_path`] against `cwd`.
pub fn suggest_include_name<'a>(
    file: &str,
    dirs: impl IntoIterator<Item = (&'a str, bool)>,
    main_dir: Option<&str>,
    cwd: &str,
) -> String {
    let f = normalize_path(file, cwd);
    let under = |d: &str| {
        let d = normalize_path(d, cwd);
        let n = if d == "/" { 1 } else { d.len() + 1 };
        (f.len() > n && f.starts_with(&d) && f.as_bytes()[n - 1] == b'/').then_some(n)
    };
    let mut best: Option<(usize, bool)> = None;
    for (d, system) in dirs {
        if let Some(n) = under(d)
            && best.is_none_or(|(b, _)| n > b)
        {
            best = Some((n, system));
        }
    }
    let best = best.or_else(|| main_dir.and_then(under).map(|n| (n, false)));
    match best {
        Some((n, true)) => format!("<{}>", &f[n..]),
        Some((n, false)) => format!("\"{}\"", &f[n..]),
        None => format!("\"{f}\""),
    }
}

/// The file system as header search sees it. [`RealFs`] is the disk;
/// [`MemoryFs`] is a virtual tree for tests.
pub trait HeaderFs {
    /// The identity of the directory at `path` (equal for two paths naming
    /// the same directory), or `None` if it does not exist.
    fn dir_identity(&mut self, path: &str) -> Option<String>;

    /// Probes a requested search directory during [`SearchList::build`] in one
    /// step (WP-5477): returns `Ok((dedup_identity, canonical_display, origin))`
    /// when `path` is a directory, or `Err((origin, is_not_a_directory))` when
    /// it is absent or not a directory.
    #[doc(hidden)]
    fn probe_search_dir(
        &mut self,
        path: &str,
    ) -> Result<(String, String, SkippedProbeOrigin), (SkippedProbeOrigin, bool)> {
        match self.dir_identity(path) {
            Some(id) => Ok((id.clone(), id, SkippedProbeOrigin::Disk)),
            None => Err((SkippedProbeOrigin::Disk, false)),
        }
    }

    /// Whether `path` names a directory. [`HeaderSearch`](crate::HeaderSearch)
    /// asks once per directory and caches the answer (clang
    /// `FileManager::getDirectoryRef`).
    fn is_dir(&mut self, path: &str) -> bool {
        self.dir_identity(path).is_some()
    }

    /// Whether `path` names a regular file (a `stat`, nothing read): what
    /// [`LookupLog::check`](crate::LookupLog::check) asks. The default
    /// reads it.
    fn is_file(&mut self, path: &str) -> bool {
        self.read(path).is_some()
    }

    /// The names of the entries of the directory `path` (not `.` and
    /// `..`), or `None` if it cannot be read. Header search reads a
    /// directory after repeated misses in it and answers further misses
    /// from the listing. The default lists nothing.
    fn list_dir(&mut self, path: &str) -> Option<Vec<String>> {
        let _ = path;
        None
    }

    /// [`list_dir`](Self::list_dir) of each of `paths`, in order. The
    /// default lists them one after another; [`RealFs`] reads them on a
    /// few threads, since each read waits on the file system.
    fn list_dirs(&mut self, paths: &[&str]) -> Vec<Option<Vec<String>>> {
        paths.iter().map(|p| self.list_dir(p)).collect()
    }

    /// Loads the regular file at `path` into `sm` (the buffer is named
    /// `path`; the same file reached by another path is the same buffer),
    /// or `None` if there is no such file.
    fn open(&mut self, sm: &SourceManager, path: &str) -> Option<FileId>;

    /// Identifies the regular file at `path` in `sm` by file identity (`stat`)
    /// without reading its bytes or consuming file location space (WP-3862,
    /// WP-3865). Returns the existing [`FileId`] if already loaded or
    /// identified, or allocates an identify-only entry; `None` if there is no
    /// such regular file. The default falls back to [`open`](Self::open).
    fn identify(&mut self, sm: &SourceManager, path: &str) -> Option<FileId> {
        self.open(sm, path)
    }

    /// The bytes of the regular file at `path` (`#embed`), in a shared
    /// buffer so callers can keep them without copying.
    fn read(&mut self, path: &str) -> Option<Arc<[u8]>>;

    /// Returns a standalone, read-only snapshot of this filesystem for
    /// resolving and reading skipped `#include` targets after preprocessing
    /// (WP-5271), without mutating `SourceManager`. Returns `None` if
    /// unsupported (callers fail closed).
    fn skipped_fs(&self) -> Option<Arc<dyn SkippedHeaderFs>> {
        None
    }
}

/// The entry names of the directory `path`, or `None`.
fn read_names(path: &Path) -> Option<Vec<String>> {
    let mut names = Vec::new();
    for e in std::fs::read_dir(path).ok()? {
        names.push(e.ok()?.file_name().to_string_lossy().into_owned());
    }
    Some(names)
}

/// The real file system. Relative paths are relative to its working
/// directory ([`RealFs::in_dir`]; by default the process's, as the
/// operating system resolves them): only the path opened is joined, every
/// name header search builds stays as written (spec/driver.md "Working
/// directory").
///
/// A directory query uses one `stat`. A header load opens the file,
/// identifies it through the source manager, and reads any fresh buffer
/// from that descriptor (spec/source.md "`SourceManager` API"). A
/// directory listing opens the directory, reads its entries and closes
/// it. An [`Overlay`] uses [`OverlayFs`].
#[derive(Clone, Debug, Default)]
pub struct RealFs {
    work_dir: WorkDir,
    directories: CanonicalPathAliases,
}

impl RealFs {
    /// The disk, relative paths resolved against the process's current
    /// directory.
    pub fn new() -> RealFs {
        RealFs::default()
    }

    /// The disk, relative paths resolved against `work_dir`.
    pub fn in_dir(work_dir: WorkDir) -> RealFs {
        RealFs { work_dir, directories: CanonicalPathAliases::default() }
    }

    /// The path to open for `path`.
    fn disk<'p>(&self, path: &'p str) -> std::borrow::Cow<'p, Path> {
        self.work_dir.join_str(path)
    }
    /// The canonical path or an already verified spelling of it, paired with
    /// its clean canonical string for post-parse probe logging.
    #[allow(clippy::unnecessary_debug_formatting)] // preserve non-UTF-8 path bytes
    fn dir_key_with_display(&mut self, path: &Path) -> Option<(String, String)> {
        let canonical = std::fs::canonicalize(path).ok()?;
        if let Some(prior) = self.directories.get(&canonical) {
            return Some((format!("{prior:?}"), prior.to_string_lossy().into_owned()));
        }
        // Debug formatting keeps arbitrary filesystem path bytes in the key.
        let key = format!("{canonical:?}");
        let display = canonical.to_string_lossy().into_owned();
        self.directories.insert(canonical.into());
        Some((key, display))
    }

    fn dir_key(&mut self, path: &Path) -> Option<String> {
        self.dir_key_with_display(path).map(|(k, _)| k)
    }
}

impl HeaderFs for RealFs {
    fn dir_identity(&mut self, path: &str) -> Option<String> {
        let disk = self.disk(path);
        std::fs::metadata(&disk).ok().filter(std::fs::Metadata::is_dir)?;
        self.dir_key(&disk)
    }

    fn probe_search_dir(
        &mut self,
        path: &str,
    ) -> Result<(String, String, SkippedProbeOrigin), (SkippedProbeOrigin, bool)> {
        let disk = self.disk(path);
        match std::fs::metadata(&disk) {
            Ok(m) if m.is_dir() => match self.dir_key_with_display(&disk) {
                Some((key, display)) => Ok((key, display, SkippedProbeOrigin::Disk)),
                None => Err((SkippedProbeOrigin::Disk, false)),
            },
            Ok(_) => Err((SkippedProbeOrigin::Disk, true)),
            Err(_) => Err((SkippedProbeOrigin::Disk, false)),
        }
    }

    fn is_dir(&mut self, path: &str) -> bool {
        std::fs::metadata(self.disk(path)).is_ok_and(|m| m.is_dir())
    }

    fn is_file(&mut self, path: &str) -> bool {
        std::fs::metadata(self.disk(path)).is_ok_and(|m| m.is_file())
    }

    fn list_dir(&mut self, path: &str) -> Option<Vec<String>> {
        read_names(&self.disk(path))
    }

    fn list_dirs(&mut self, paths: &[&str]) -> Vec<Option<Vec<String>>> {
        /// At most this many reads at once.
        const THREADS: usize = 8;
        let paths: Vec<std::borrow::Cow<'_, Path>> = paths.iter().map(|p| self.disk(p)).collect();
        if paths.len() < 2 {
            return paths.iter().map(|p| read_names(p)).collect();
        }
        let chunk = paths.len().div_ceil(THREADS.min(paths.len()));
        std::thread::scope(|s| {
            let parts: Vec<_> = paths
                .chunks(chunk)
                .map(|c| s.spawn(move || c.iter().map(|p| read_names(p)).collect::<Vec<_>>()))
                .collect();
            // A thread that panicked (it cannot: `read_names` only
            // returns) lists nothing for its part.
            parts
                .into_iter()
                .zip(paths.chunks(chunk))
                .flat_map(|(h, c)| h.join().unwrap_or_else(|_| vec![None; c.len()]))
                .collect()
        })
    }

    fn open(&mut self, sm: &SourceManager, path: &str) -> Option<FileId> {
        // The buffer is named `path`: the source manager joins its own
        // working directory, which is this one.
        debug_assert!(
            self.work_dir.dir().is_none() || sm.work_dir() == &self.work_dir,
            "header search and its source manager have different working directories"
        );
        sm.load_regular_file(Path::new(path)).ok()
    }

    fn identify(&mut self, sm: &SourceManager, path: &str) -> Option<FileId> {
        debug_assert!(
            self.work_dir.dir().is_none() || sm.work_dir() == &self.work_dir,
            "header search and its source manager have different working directories"
        );
        sm.identify_regular_file(Path::new(path)).ok()
    }

    fn read(&mut self, path: &str) -> Option<Arc<[u8]>> {
        read_file_shared(&self.disk(path))
    }

    fn skipped_fs(&self) -> Option<Arc<dyn SkippedHeaderFs>> {
        Some(Arc::new(RealSkippedFs { work_dir: self.work_dir.clone() }))
    }
}

#[derive(Debug)]
struct RealSkippedFs {
    work_dir: WorkDir,
}

impl SkippedHeaderFs for RealSkippedFs {
    fn probe_file(&self, sm: &SourceManager, path: &str, need_text: bool) -> SkippedFsProbe {
        let disk = self.work_dir.join_str(path);
        let meta = match std::fs::metadata(&disk) {
            Ok(m) => m,
            Err(e) => {
                return if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
                {
                    SkippedFsProbe::Missing { origin: SkippedProbeOrigin::Disk }
                } else {
                    SkippedFsProbe::Opaque {
                        origin: SkippedProbeOrigin::Disk,
                        reason: SkippedOpaqueReason::StatError,
                    }
                };
            }
        };
        if meta.is_dir() {
            return SkippedFsProbe::Missing { origin: SkippedProbeOrigin::Disk };
        }
        if !meta.is_file() {
            return SkippedFsProbe::Opaque {
                origin: SkippedProbeOrigin::Disk,
                reason: SkippedOpaqueReason::NotRegularFile,
            };
        }
        let sm_file = sm.lookup_regular_file_id(Path::new(path));
        let origin = sm_file_probe_origin(sm, sm_file);
        let (key, identity) = if let Some(fid) = sm_file {
            let Ok(canon) = sm
                .canonical_loaded_path(Path::new(sm.file_name(fid)))
                .or_else(|_| sm.canonical_loaded_path(Path::new(path)))
                .or_else(|_| std::fs::canonicalize(&disk).map(Arc::from))
            else {
                return SkippedFsProbe::Opaque {
                    origin,
                    reason: SkippedOpaqueReason::CanonicalizeFailed,
                };
            };
            (SkippedTargetKey::File(fid), canon.to_string_lossy().into_owned())
        } else {
            let Ok(canon) = std::fs::canonicalize(&disk) else {
                return SkippedFsProbe::Opaque {
                    origin: SkippedProbeOrigin::Disk,
                    reason: SkippedOpaqueReason::CanonicalizeFailed,
                };
            };
            let identity = canon.to_string_lossy().into_owned();
            (SkippedTargetKey::Disk(canon), identity)
        };
        if !need_text {
            return SkippedFsProbe::Found { key, sm_file, text: None, origin, identity };
        }
        if let Some(fid) = sm_file
            && sm.is_loaded(fid)
        {
            return SkippedFsProbe::Found {
                key,
                sm_file,
                text: Some(Arc::from(sm.text(fid))),
                origin,
                identity,
            };
        }
        if meta.len() > MAX_SKIPPED_FILE_BYTES {
            return SkippedFsProbe::Opaque { origin, reason: SkippedOpaqueReason::TooLarge };
        }
        let Some(bytes) = read_file_shared(&disk) else {
            return SkippedFsProbe::Opaque { origin, reason: SkippedOpaqueReason::ReadError };
        };
        match decode_skipped_utf8(&bytes) {
            Ok(text) => SkippedFsProbe::Found { key, sm_file, text: Some(text), origin, identity },
            Err(reason) => SkippedFsProbe::Opaque { origin, reason },
        }
    }
}

/// The bytes of the regular file at `path` in a shared [`Arc<[u8]>`]: one
/// `open`, one `fstat`, one allocation and its reads (no copy).
fn read_file_shared(path: &Path) -> Option<Arc<[u8]>> {
    let mut f = std::fs::File::open(path).ok()?;
    let m = f.metadata().ok().filter(std::fs::Metadata::is_file)?;
    kiln_source::read_open_file_shared(&mut f, &m).ok()
}

/// The disk as an [`Overlay`] changes it (spec/source.md "Overlay"):
/// every query answers for the tree in which the overlay's replaced files
/// hold its bytes, its created files exist (their directories too) and
/// its removed files do not, through [`Overlay::resolve`], the one
/// resolver the source manager's loads use as well, so header search's
/// caches (listings included) see one view. Relative paths as for
/// [`RealFs`].
///
/// Costs over [`RealFs`]: a query the disk answers costs what it costs
/// there. For a file probe, an overlay with replacements or removals
/// additionally checks the canonical identity. A miss can look for
/// created files by their last component. A directory listing checks
/// the canonical anchor when the overlay creates files, once per
/// directory.
#[derive(Debug)]
pub struct OverlayFs {
    real: RealFs,
    overlay: Arc<Overlay>,
    cache: DirCache,
    failures: LoadFailures,
}

impl OverlayFs {
    /// The disk as `overlay` changes it, relative paths resolved against
    /// `work_dir`. Headers load through the source manager, which must
    /// have the same overlay ([`SourceManager::set_overlay`]).
    pub fn new(work_dir: WorkDir, overlay: Arc<Overlay>) -> OverlayFs {
        let failures = LoadFailures::default();
        OverlayFs { real: RealFs::in_dir(work_dir), overlay, cache: DirCache::default(), failures }
    }

    /// Notes the entries whose loader fails when [`HeaderFs::read`] reads
    /// them (`#embed`, `__has_embed`) in `failures`: the run's, its source
    /// manager's ([`SourceManager::overlay_failures`]).
    #[must_use]
    pub fn noting(mut self, failures: LoadFailures) -> OverlayFs {
        self.failures = failures;
        self
    }

    /// The overlay.
    pub fn overlay(&self) -> &Arc<Overlay> {
        &self.overlay
    }

    /// What `path` names under the overlay.
    fn resolve<'p>(&mut self, path: &'p str) -> (std::borrow::Cow<'p, Path>, Resolved<'_>) {
        let disk = self.real.disk(path);
        let r = self.overlay.resolve(&disk, &mut self.cache);
        (disk, r)
    }

    /// Adds the names the overlay creates in the directory `path` to its
    /// listing `names` (`None` when the disk has no such directory: then
    /// a directory the overlay creates lists its created entries).
    fn patch_listing(&mut self, path: &str, names: &mut Option<Vec<String>>) {
        if !self.overlay.creates_files() {
            return;
        }
        let disk = self.real.disk(path);
        match names {
            Some(names) => {
                let created = self.overlay.created_in(&disk, &mut self.cache);
                names.extend(created.into_iter().map(|n| n.to_string_lossy().into_owned()));
            }
            None => {
                if let Resolved::CreatedDir(d) = self.overlay.absent_path(&disk, &mut self.cache) {
                    *names = Some(d.names().map(|n| n.to_string_lossy().into_owned()).collect());
                }
            }
        }
    }
}

impl HeaderFs for OverlayFs {
    fn dir_identity(&mut self, path: &str) -> Option<String> {
        match self.resolve(path) {
            (disk, Resolved::Disk { meta, redirected, .. }) if meta.is_dir() => {
                self.real.dir_key(redirected.as_deref().unwrap_or(&disk))
            }
            (_, Resolved::CreatedDir(d)) => Some(d.identity()),
            _ => None,
        }
    }

    fn probe_search_dir(
        &mut self,
        path: &str,
    ) -> Result<(String, String, SkippedProbeOrigin), (SkippedProbeOrigin, bool)> {
        let disk = self.real.disk(path);
        match std::fs::metadata(&disk) {
            Ok(meta) => match self.overlay.on_disk(&disk, meta) {
                Resolved::Disk { meta, redirected, .. } if meta.is_dir() => {
                    let actual = redirected.as_deref().unwrap_or(&disk);
                    let origin = if redirected.is_some() {
                        SkippedProbeOrigin::Overlay
                    } else {
                        SkippedProbeOrigin::Disk
                    };
                    self.real
                        .dir_key_with_display(actual)
                        .map(|(k, d)| (k, d, origin))
                        .ok_or((origin, false))
                }
                Resolved::Disk { redirected, .. } => {
                    let origin = if redirected.is_some() {
                        SkippedProbeOrigin::Overlay
                    } else {
                        SkippedProbeOrigin::Disk
                    };
                    Err((origin, true))
                }
                Resolved::Missing => Err((SkippedProbeOrigin::Overlay, false)),
                Resolved::CreatedDir(d) => {
                    let id = d.identity();
                    Ok((id.clone(), format!("overlay:{id}"), SkippedProbeOrigin::Overlay))
                }
                Resolved::Created { .. } => Err((SkippedProbeOrigin::Overlay, true)),
            },
            Err(_) => match self.overlay.absent_path(&disk, &mut self.cache) {
                Resolved::Disk { meta, redirected, .. } if meta.is_dir() => {
                    let actual = redirected.as_deref().unwrap_or(&disk);
                    let origin = if redirected.is_some() {
                        SkippedProbeOrigin::Overlay
                    } else {
                        SkippedProbeOrigin::Disk
                    };
                    self.real
                        .dir_key_with_display(actual)
                        .map(|(k, d)| (k, d, origin))
                        .ok_or((origin, false))
                }
                Resolved::Disk { redirected, .. } => {
                    let origin = if redirected.is_some() {
                        SkippedProbeOrigin::Overlay
                    } else {
                        SkippedProbeOrigin::Disk
                    };
                    Err((origin, true))
                }
                Resolved::CreatedDir(d) => {
                    let id = d.identity();
                    Ok((id.clone(), format!("overlay:{id}"), SkippedProbeOrigin::Overlay))
                }
                Resolved::Created { .. } => Err((SkippedProbeOrigin::Overlay, true)),
                Resolved::Missing => Err((SkippedProbeOrigin::Disk, false)),
            },
        }
    }

    fn is_dir(&mut self, path: &str) -> bool {
        match self.resolve(path).1 {
            Resolved::Disk { meta, .. } => meta.is_dir(),
            Resolved::CreatedDir(_) => true,
            Resolved::Created { .. } | Resolved::Missing => false,
        }
    }

    fn is_file(&mut self, path: &str) -> bool {
        match self.resolve(path).1 {
            Resolved::Disk { meta, .. } => meta.is_file(),
            Resolved::Created { .. } => true,
            Resolved::CreatedDir(_) | Resolved::Missing => false,
        }
    }

    fn list_dir(&mut self, path: &str) -> Option<Vec<String>> {
        let mut names = self.real.list_dir(path);
        self.patch_listing(path, &mut names);
        names
    }

    fn list_dirs(&mut self, paths: &[&str]) -> Vec<Option<Vec<String>>> {
        let mut all = self.real.list_dirs(paths);
        for (p, names) in paths.iter().zip(all.iter_mut()) {
            self.patch_listing(p, names);
        }
        all
    }

    fn open(&mut self, sm: &SourceManager, path: &str) -> Option<FileId> {
        debug_assert!(
            sm.overlay().is_some_and(|o| Arc::ptr_eq(o, &self.overlay)),
            "header search and its source manager have different overlays"
        );
        self.real.open(sm, path)
    }

    fn identify(&mut self, sm: &SourceManager, path: &str) -> Option<FileId> {
        debug_assert!(
            sm.overlay().is_some_and(|o| Arc::ptr_eq(o, &self.overlay)),
            "header search and its source manager have different overlays"
        );
        self.real.identify(sm, path)
    }

    fn read(&mut self, path: &str) -> Option<Arc<[u8]>> {
        let disk = self.real.disk(path);
        match std::fs::File::open(&disk) {
            Ok(mut f) => {
                let m = f.metadata().ok().filter(std::fs::Metadata::is_file)?;
                match self.overlay.on_disk(&disk, m.clone()) {
                    Resolved::Disk { replaced: Some(c), .. } => c.bytes_noting(&self.failures),
                    Resolved::Disk { replaced: None, .. } => {
                        kiln_source::read_open_file_shared(&mut f, &m).ok()
                    }
                    _ => None,
                }
            }
            Err(_) => match self.overlay.absent_path(&disk, &mut self.cache) {
                Resolved::Created { content, .. } => content.bytes_noting(&self.failures),
                Resolved::Disk { meta, replaced, redirected: Some(at) } if meta.is_file() => {
                    match replaced {
                        Some(c) => c.bytes_noting(&self.failures),
                        None => read_file_shared(&at),
                    }
                }
                _ => None,
            },
        }
    }

    fn skipped_fs(&self) -> Option<Arc<dyn SkippedHeaderFs>> {
        Some(Arc::new(OverlaySkippedFs {
            work_dir: self.real.work_dir.clone(),
            overlay: Arc::clone(&self.overlay),
        }))
    }
}

#[derive(Debug)]
struct OverlaySkippedFs {
    work_dir: WorkDir,
    overlay: Arc<Overlay>,
}

impl OverlaySkippedFs {
    fn probe_created(
        sm: &SourceManager,
        path: &str,
        need_text: bool,
        key: &kiln_source::CreatedKey,
        content: &kiln_source::Content,
    ) -> SkippedFsProbe {
        let origin = SkippedProbeOrigin::Overlay;
        let sm_file = sm.lookup_regular_file_id(Path::new(path));
        let key_id = key.identity();
        let identity = format!("overlay:{key_id}");
        let tkey =
            sm_file.map_or_else(|| SkippedTargetKey::Overlay(key_id), SkippedTargetKey::File);
        if !need_text {
            return SkippedFsProbe::Found { key: tkey, sm_file, text: None, origin, identity };
        }
        if let Some(fid) = sm_file
            && sm.is_loaded(fid)
        {
            return SkippedFsProbe::Found {
                key: tkey,
                sm_file,
                text: Some(Arc::from(sm.text(fid))),
                origin,
                identity,
            };
        }
        let Ok(bytes) = content.bytes() else {
            return SkippedFsProbe::Opaque {
                origin,
                reason: SkippedOpaqueReason::OverlayLoadFailed,
            };
        };
        match decode_skipped_utf8(&bytes) {
            Ok(text) => {
                SkippedFsProbe::Found { key: tkey, sm_file, text: Some(text), origin, identity }
            }
            Err(reason) => SkippedFsProbe::Opaque { origin, reason },
        }
    }

    fn probe_disk(
        sm: &SourceManager,
        path: &str,
        need_text: bool,
        disk: &Path,
        meta: &std::fs::Metadata,
        replaced: Option<&kiln_source::Content>,
        redirected: Option<&Path>,
    ) -> SkippedFsProbe {
        let from_overlay = replaced.is_some() || redirected.is_some();
        let dir_origin =
            if from_overlay { SkippedProbeOrigin::Overlay } else { SkippedProbeOrigin::Disk };
        if meta.is_dir() {
            return SkippedFsProbe::Missing { origin: dir_origin };
        }
        if !meta.is_file() {
            return SkippedFsProbe::Opaque {
                origin: dir_origin,
                reason: SkippedOpaqueReason::NotRegularFile,
            };
        }
        let actual = redirected.unwrap_or(disk);
        let sm_file = sm.lookup_regular_file_id(Path::new(path));
        let origin = if from_overlay {
            SkippedProbeOrigin::Overlay
        } else {
            sm_file_probe_origin(sm, sm_file)
        };
        let (tkey, identity) = if let Some(fid) = sm_file {
            let Ok(canon) = sm
                .canonical_loaded_path(Path::new(sm.file_name(fid)))
                .or_else(|_| std::fs::canonicalize(actual).map(Arc::from))
            else {
                return SkippedFsProbe::Opaque {
                    origin,
                    reason: SkippedOpaqueReason::CanonicalizeFailed,
                };
            };
            (SkippedTargetKey::File(fid), canon.to_string_lossy().into_owned())
        } else {
            let Ok(canon) = std::fs::canonicalize(actual) else {
                return SkippedFsProbe::Opaque {
                    origin,
                    reason: SkippedOpaqueReason::CanonicalizeFailed,
                };
            };
            let identity = canon.to_string_lossy().into_owned();
            (SkippedTargetKey::Disk(canon), identity)
        };
        if !need_text {
            return SkippedFsProbe::Found { key: tkey, sm_file, text: None, origin, identity };
        }
        if let Some(fid) = sm_file
            && sm.is_loaded(fid)
        {
            return SkippedFsProbe::Found {
                key: tkey,
                sm_file,
                text: Some(Arc::from(sm.text(fid))),
                origin,
                identity,
            };
        }
        let bytes = if let Some(c) = replaced {
            let Ok(b) = c.bytes() else {
                return SkippedFsProbe::Opaque {
                    origin,
                    reason: SkippedOpaqueReason::OverlayLoadFailed,
                };
            };
            b
        } else {
            if meta.len() > MAX_SKIPPED_FILE_BYTES {
                return SkippedFsProbe::Opaque { origin, reason: SkippedOpaqueReason::TooLarge };
            }
            let Some(b) = read_file_shared(actual) else {
                return SkippedFsProbe::Opaque { origin, reason: SkippedOpaqueReason::ReadError };
            };
            b
        };
        match decode_skipped_utf8(&bytes) {
            Ok(text) => {
                SkippedFsProbe::Found { key: tkey, sm_file, text: Some(text), origin, identity }
            }
            Err(reason) => SkippedFsProbe::Opaque { origin, reason },
        }
    }
}

impl SkippedHeaderFs for OverlaySkippedFs {
    fn probe_file(&self, sm: &SourceManager, path: &str, need_text: bool) -> SkippedFsProbe {
        let disk = self.work_dir.join_str(path);
        let mut cache = DirCache::default();
        // Inspect `metadata` directly before falling back to `absent_path` so
        // non-NotFound/NotADirectory stat errors (such as EACCES or ELOOP)
        // fail closed as `Opaque(StatError)` like `RealSkippedFs`, and files
        // removed by the overlay report `Missing` with `Overlay` origin
        // without changing `Overlay::resolve` during live parsing (WP-5477).
        let (resolved, removed_by_overlay) = match std::fs::metadata(&disk) {
            Ok(meta) => {
                let r = self.overlay.on_disk(&disk, meta);
                let removed = matches!(r, Resolved::Missing);
                (r, removed)
            }
            Err(e)
                if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) =>
            {
                (self.overlay.absent_path(&disk, &mut cache), false)
            }
            Err(_) => {
                return SkippedFsProbe::Opaque {
                    origin: SkippedProbeOrigin::Disk,
                    reason: SkippedOpaqueReason::StatError,
                };
            }
        };
        match resolved {
            Resolved::Missing => SkippedFsProbe::Missing {
                origin: if removed_by_overlay {
                    SkippedProbeOrigin::Overlay
                } else {
                    SkippedProbeOrigin::Disk
                },
            },
            Resolved::CreatedDir(_) => {
                SkippedFsProbe::Missing { origin: SkippedProbeOrigin::Overlay }
            }
            Resolved::Created { key, content } => {
                Self::probe_created(sm, path, need_text, &key, content)
            }
            Resolved::Disk { meta, replaced, redirected } => {
                Self::probe_disk(sm, path, need_text, &disk, &meta, replaced, redirected.as_deref())
            }
        }
    }
}

/// An in-memory file tree for tests. Paths are normalized lexically
/// (`.` and `dir/..` collapse); relative paths are relative to an
/// implicit working directory. Every ancestor of a file is a directory.
#[derive(Debug, Default)]
pub struct MemoryFs {
    files: HashMap<String, Arc<[u8]>>,
    dirs: HashSet<String>,
    loaded: Arc<Mutex<HashMap<String, FileId>>>,
    /// Calls of [`HeaderFs::open`], [`HeaderFs::is_dir`] /
    /// [`HeaderFs::dir_identity`] and [`HeaderFs::list_dir`] (the system
    /// calls a [`RealFs`] would make).
    opens: u32,
    stats: u32,
    lists: u32,
}

impl Clone for MemoryFs {
    fn clone(&self) -> Self {
        let loaded = self.loaded.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        Self {
            files: self.files.clone(),
            dirs: self.dirs.clone(),
            loaded: Arc::new(Mutex::new(loaded)),
            opens: self.opens,
            stats: self.stats,
            lists: self.lists,
        }
    }
}

impl MemoryFs {
    /// An empty tree.
    pub fn new() -> MemoryFs {
        MemoryFs::default()
    }

    /// Adds a file (and its ancestor directories).
    #[must_use]
    pub fn with_file(mut self, path: &str, text: &str) -> MemoryFs {
        self.add_file(path, text.as_bytes());
        self
    }

    /// Adds an empty directory (and its ancestors).
    #[must_use]
    pub fn with_dir(mut self, path: &str) -> MemoryFs {
        let mut d = normalize(path);
        loop {
            self.dirs.insert(d.clone());
            match d.rfind('/') {
                Some(0) if d.len() > 1 => d.truncate(1),
                Some(i) if i > 0 => d.truncate(i),
                _ => break,
            }
        }
        self.dirs.insert(".".to_owned());
        self
    }

    /// How many `(open, stat, list)` queries were made: the system calls
    /// a [`RealFs`] would make for the same lookups.
    pub fn queries(&self) -> (u32, u32, u32) {
        (self.opens, self.stats, self.lists)
    }

    /// Adds a file (and its ancestor directories).
    pub fn add_file(&mut self, path: &str, bytes: &[u8]) {
        let n = normalize(path);
        let parent = parent_dir(&n).to_owned();
        *self = std::mem::take(self).with_dir(&parent);
        self.files.insert(n, Arc::from(bytes));
    }
}

/// Lexical normalization: drops `.` components and collapses `x/..`.
fn normalize(path: &str) -> String {
    let abs = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for c in path.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else if !abs {
                    parts.push("..");
                }
            }
            c => parts.push(c),
        }
    }
    let body = parts.join("/");
    if abs {
        format!("/{body}")
    } else if body.is_empty() {
        ".".to_owned()
    } else {
        body
    }
}

impl HeaderFs for MemoryFs {
    fn dir_identity(&mut self, path: &str) -> Option<String> {
        self.stats += 1;
        let n = normalize(path);
        self.dirs.contains(&n).then_some(n)
    }

    fn probe_search_dir(
        &mut self,
        path: &str,
    ) -> Result<(String, String, SkippedProbeOrigin), (SkippedProbeOrigin, bool)> {
        self.stats += 1;
        let n = normalize(path);
        if self.dirs.contains(&n) {
            let display = format!("memory:{n}");
            Ok((n, display, SkippedProbeOrigin::InMemory))
        } else {
            Err((SkippedProbeOrigin::InMemory, self.files.contains_key(&n)))
        }
    }

    fn open(&mut self, sm: &SourceManager, path: &str) -> Option<FileId> {
        self.opens += 1;
        let n = normalize(path);
        let mut loaded = self.loaded.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(&f) = loaded.get(&n) {
            if sm.is_loaded(f) {
                return Some(f);
            }
            let bytes = self.files.get(&n)?;
            let text = String::from_utf8_lossy(bytes).into_owned();
            sm.promote_virtual(f, text).ok()?;
            return Some(f);
        }
        let bytes = self.files.get(&n)?;
        let text = String::from_utf8_lossy(bytes).into_owned();
        let f = sm.add_virtual(path, text).ok()?;
        loaded.insert(n, f);
        Some(f)
    }

    fn identify(&mut self, sm: &SourceManager, path: &str) -> Option<FileId> {
        self.stats += 1;
        let n = normalize(path);
        let mut loaded = self.loaded.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(&f) = loaded.get(&n) {
            return Some(f);
        }
        if !self.files.contains_key(&n) {
            return None;
        }
        let f = sm.add_identified_virtual(path);
        loaded.insert(n, f);
        Some(f)
    }

    fn list_dir(&mut self, path: &str) -> Option<Vec<String>> {
        let d = normalize(path);
        if !self.dirs.contains(&d) {
            return None;
        }
        self.lists += 1;
        let names = self
            .files
            .keys()
            .chain(self.dirs.iter())
            .filter(|p| **p != d && parent_dir(p) == d)
            .map(|p| p.rsplit('/').next().unwrap_or(p).to_owned());
        Some(names.collect())
    }

    fn read(&mut self, path: &str) -> Option<Arc<[u8]>> {
        self.files.get(&normalize(path)).cloned()
    }

    fn is_file(&mut self, path: &str) -> bool {
        self.stats += 1;
        self.files.contains_key(&normalize(path))
    }

    fn skipped_fs(&self) -> Option<Arc<dyn SkippedHeaderFs>> {
        Some(Arc::new(MemorySkippedFs {
            files: self.files.clone(),
            loaded: Arc::clone(&self.loaded),
        }))
    }
}

#[derive(Debug)]
struct MemorySkippedFs {
    files: HashMap<String, Arc<[u8]>>,
    loaded: Arc<Mutex<HashMap<String, FileId>>>,
}

impl SkippedHeaderFs for MemorySkippedFs {
    fn probe_file(&self, sm: &SourceManager, path: &str, need_text: bool) -> SkippedFsProbe {
        let origin = SkippedProbeOrigin::InMemory;
        let n = normalize(path);
        let Some(bytes) = self.files.get(&n) else {
            return SkippedFsProbe::Missing { origin };
        };
        let sm_file = self
            .loaded
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&n)
            .copied()
            .or_else(|| {
                sm.file_ids().find(|&f| sm.is_virtual(f) && normalize(sm.file_name(f)) == n)
            });
        let identity = format!("memory:{n}");
        let key = sm_file.map_or_else(|| SkippedTargetKey::Memory(0, n), SkippedTargetKey::File);
        if !need_text {
            return SkippedFsProbe::Found { key, sm_file, text: None, origin, identity };
        }
        match decode_skipped_utf8(bytes) {
            Ok(text) => SkippedFsProbe::Found { key, sm_file, text: Some(text), origin, identity },
            Err(reason) => SkippedFsProbe::Opaque { origin, reason },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_and_parent() {
        assert_eq!(join_path("a", "b.h"), "a/b.h");
        assert_eq!(join_path("a/", "b.h"), "a/b.h");
        assert_eq!(join_path("/", "b.h"), "/b.h");
        assert_eq!(parent_dir("a.cpp"), ".");
        assert_eq!(parent_dir("sub/a.h"), "sub");
        assert_eq!(parent_dir("/a.h"), "/");
        assert_eq!(parent_dir("../x/y/a.h"), "../x/y");
        assert_eq!(parent_dir("a//b.h"), "a");
    }

    #[test]
    fn realized_directory_spelling_trims_one_separator() {
        let mut fs = MemoryFs::new().with_dir("dir").with_dir("/");
        let specs = [
            SearchDirSpec::new("dir///", DirGroup::Angled),
            SearchDirSpec::new("dir//", DirGroup::Angled),
            SearchDirSpec::new("absent//", DirGroup::Angled),
        ];
        let list = SearchList::build(&specs, true, &mut fs);
        assert_eq!(list.dirs()[0].path, "dir//");
        assert_eq!(
            list.messages(),
            [
                "ignoring nonexistent directory \"absent//\"",
                "ignoring duplicate directory \"dir/\"",
            ]
        );
        assert_eq!(list.dropped()[0].path, "absent//");
        assert_eq!(list.dropped()[1].path, "dir//");

        for (path, joined) in [("/", "/x.h"), ("//", "/x.h"), ("///", "//x.h")] {
            let specs = [SearchDirSpec::new(path, DirGroup::Angled)];
            let list = SearchList::build(&specs, true, &mut fs);
            assert_eq!(join_path(&list.dirs()[0].path, "x.h"), joined);
        }
    }

    #[test]
    fn normalization() {
        assert_eq!(normalize("./a/../b/./c.h"), "b/c.h");
        assert_eq!(normalize("/usr/lib/../include"), "/usr/include");
        assert_eq!(normalize("../a"), "../a");
        assert_eq!(normalize("."), ".");
    }

    #[test]
    fn suggest_include_name_follows_clang() {
        let dirs = [("inc", false), ("/sys/inc", true), ("/sys", true)];
        let s = |f: &str, main: Option<&str>| suggest_include_name(f, dirs, main, "/w");
        // Longest matching search directory; angled for a system one.
        assert_eq!(s("/sys/inc/a/b.h", None), "<a/b.h>");
        assert_eq!(s("inc/./x/../g.h", None), "\"g.h\"");
        // Else the main file's directory, else the whole path.
        assert_eq!(s("/w/t/Inputs/g.h", Some("t")), "\"Inputs/g.h\"");
        assert_eq!(s("/elsewhere/g.h", Some("t")), "\"/elsewhere/g.h\"");
        assert_eq!(normalize_path("../a//./b", "/w/x"), "/w/a/b");
    }
}
