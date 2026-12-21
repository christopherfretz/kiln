//! The `#include` / `#embed` hook ([cpp.include], [cpp.embed]).
//!
//! The core parses the directive into an [`IncludeRequest`] /
//! [`EmbedRequest`] and asks the installed [`IncludeResolver`] for the
//! file. Search paths, header maps and the file cache are WP-014
//! (`#include`) and WP-016 (`#embed`); they plug in by implementing
//! this trait. [`MemoryResolver`] is an in-memory resolver for tests.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use kiln_source::{FileId, SourceManager, Span};

/// Storage layer that answered a post-parse skipped-header probe (WP-5477).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SkippedProbeOrigin {
    /// Probed against the real filesystem on disk.
    Disk,
    /// Answered by an active [`kiln_source::Overlay`] (created, replaced, or
    /// removed entry).
    Overlay,
    /// Answered by an in-memory buffer or resolver (`MemoryFs`,
    /// `MemoryResolver`, or a virtual `SourceManager` file).
    InMemory,
}

/// Reason a skipped-header probe returned [`SkippedProbeOutcome::Opaque`]
/// (WP-5477).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SkippedOpaqueReason {
    /// `metadata` failed with an error other than `NotFound` or
    /// `NotADirectory` (for example `EACCES` or `ELOOP`).
    StatError,
    /// Target exists but is neither a regular file nor a directory (for
    /// example a device, FIFO, or socket).
    NotRegularFile,
    /// `canonicalize` failed on an existing regular file.
    CanonicalizeFailed,
    /// File exceeds the 4 MiB skipped-header read limit.
    TooLarge,
    /// Opening or reading the regular file failed.
    ReadError,
    /// Overlay lazy loader failed when reading the entry's bytes.
    OverlayLoadFailed,
    /// File bytes are not valid UTF-8.
    InvalidUtf8,
}

/// Why a search directory skipped during post-parse include resolution was
/// dropped when [`crate::SearchList`] was built (WP-5477).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SkippedDroppedDirReason {
    /// The search directory did not exist.
    Nonexistent,
    /// A filesystem entry existed at the path, but it was not a directory.
    NotADirectory,
    /// The directory resolved to the same canonical directory as `kept` and
    /// was deduplicated away (`DropReason::Duplicate` or
    /// `DropReason::DuplicatesSystem`).
    Duplicate {
        /// The kept search directory spelling that remained in the search list.
        kept: String,
        /// The shared canonical directory identity of both this path and `kept`.
        canonical: String,
    },
}

/// Outcome of probing one candidate path during post-parse skipped-include
/// analysis (WP-5477).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum SkippedProbeOutcome {
    /// Regular file found at this candidate path.
    Found {
        /// `true` if file text was read (or served from `SourceManager` /
        /// overlay / memory); `false` if only existence was checked
        /// (`need_text == false`).
        text_read: bool,
        /// Resolved canonical identity of the target (canonical disk path,
        /// `"overlay:<id>"` for an overlay-created file, or `"memory:<key>"`
        /// for an in-memory header). Two spellings reaching the same target
        /// report the same `identity`.
        identity: String,
    },
    /// Definitively no regular file at this path (missing, non-directory
    /// ancestor, or directory).
    Missing,
    /// Probe could not prove absence or could not safely read/decode (callers
    /// fail closed).
    Opaque(SkippedOpaqueReason),
    /// A search directory preceding a searched slot in the include search list
    /// was dropped when the search list was built.
    DroppedSearchDir(SkippedDroppedDirReason),
}

/// One candidate path probed outside entered files during post-parse queries
/// on a translation unit (WP-5477).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub struct SkippedProbeEntry {
    /// Candidate path in the same spelling/identity space as
    /// `SourceManager::file_name` and `Consulted::path` (or the requested
    /// search directory spelling for [`SkippedProbeOutcome::DroppedSearchDir`]).
    pub path: String,
    /// Storage layer that answered this probe.
    pub origin: SkippedProbeOrigin,
    /// Probe outcome (`Found { text_read, identity }`, `Missing`, `Opaque`, or
    /// `DroppedSearchDir`).
    pub outcome: SkippedProbeOutcome,
}

/// Independent dependency facet recorded in [`SkippedProbeLog`] so mixed
/// outcomes on the same path never overwrite an incomparable dependency fact
/// (WP-5477):
/// - `File`: existence / text-read probe (`Missing < Found(false) < Found(true)`).
/// - `FileOpaque`: opaque file-probe failure (`Opaque(_)`), kept alongside any
///   existence-only `Found { text_read: false, identity }` so retargeting a
///   symlink to another opaque file still invalidates `identity`.
/// - `DroppedDir`: dropped search directory (`DroppedSearchDir(_)`), kept
///   alongside any file candidate probe at the same path so `Missing`, `Found`,
///   or `Opaque` never erases `Duplicate { kept, canonical }` or `Nonexistent` /
///   `NotADirectory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum ProbeFacet {
    File,
    FileOpaque,
    DroppedDir,
}

type ProbeLogMap = BTreeMap<(String, ProbeFacet), (SkippedProbeOrigin, SkippedProbeOutcome)>;

/// Lazy, thread-safe, monotone per-unit log of post-parse skipped-header
/// probes (WP-5477).
///
/// Allocates nothing and takes no lock until the first probe is recorded.
/// Recovers from mutex poisoning rather than panicking a query or dropping
/// recorded entries.
#[derive(Debug, Default)]
pub(crate) struct SkippedProbeLog {
    entries: OnceLock<Mutex<ProbeLogMap>>,
}

impl SkippedProbeLog {
    pub(crate) const fn new() -> Self {
        Self { entries: OnceLock::new() }
    }

    pub(crate) fn record(
        &self,
        path: &str,
        origin: SkippedProbeOrigin,
        outcome: SkippedProbeOutcome,
    ) {
        let facet = match &outcome {
            SkippedProbeOutcome::Missing | SkippedProbeOutcome::Found { .. } => ProbeFacet::File,
            SkippedProbeOutcome::Opaque(_) => ProbeFacet::FileOpaque,
            SkippedProbeOutcome::DroppedSearchDir(_) => ProbeFacet::DroppedDir,
        };
        let map = self.entries.get_or_init(|| Mutex::new(BTreeMap::new()));
        let mut guard = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = (path.to_owned(), facet);
        if let Some((cur_origin, cur_outcome)) = guard.get_mut(&key) {
            if file_outcome_rank(&outcome) > file_outcome_rank(cur_outcome) {
                *cur_origin = origin;
                *cur_outcome = outcome;
            }
        } else {
            guard.insert(key, (origin, outcome));
        }
    }

    pub(crate) fn snapshot(&self) -> Vec<SkippedProbeEntry> {
        let Some(map) = self.entries.get() else {
            return Vec::new();
        };
        let guard = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut out: Vec<SkippedProbeEntry> = guard
            .iter()
            .map(|((path, _), (origin, outcome))| SkippedProbeEntry {
                path: path.clone(),
                origin: *origin,
                outcome: outcome.clone(),
            })
            .collect();
        out.sort();
        out
    }
}

/// Monotone rank within [`ProbeFacet::File`]:
/// `Missing < Found { text_read: false, .. } < Found { text_read: true, .. }`.
fn file_outcome_rank(outcome: &SkippedProbeOutcome) -> u8 {
    match outcome {
        SkippedProbeOutcome::Found { text_read: false, .. } => 1,
        SkippedProbeOutcome::Found { text_read: true, .. } => 2,
        SkippedProbeOutcome::Missing
        | SkippedProbeOutcome::Opaque(_)
        | SkippedProbeOutcome::DroppedSearchDir(_) => 0,
    }
}

/// Canonical identity of a resolved skipped `#include` target (WP-5271).
/// Used for cycle detection, memoization, and matching against live `FileId`s
/// in `SourceManager`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SkippedTargetKey {
    /// Already known in the TU's `SourceManager` (loaded, lazy, or identified).
    File(FileId),
    /// Regular disk file identified by canonical path.
    Disk(PathBuf),
    /// Overlay-created virtual file identified by its stable overlay identity.
    Overlay(String),
    /// In-memory file (`MemoryResolver` / `MemoryFs`) identified by `(space, path)`.
    Memory(u8, String),
}

/// One resolved, readable non-platform skipped `#include` target (WP-5271).
#[derive(Clone, Debug)]
pub struct ResolvedSkippedHeader {
    /// Canonical identity for memoization and cycle detection.
    pub key: SkippedTargetKey,
    /// The `FileId` in the TU's `SourceManager`, if this file is already known
    /// to `sm` (live entered, guard-skipped, identified, or virtual).
    pub sm_file: Option<FileId>,
    /// Path/name used as `include_search_name` when resolving nested `"..."`
    /// includes inside this header.
    pub search_name: String,
    /// Decoded UTF-8 source text.
    pub text: Arc<str>,
}

/// Result of resolving a literal `#include` directive for skipped-include
/// analysis (WP-5271), without mutating the preprocessor or `SourceManager`.
#[derive(Clone, Debug)]
pub enum SkippedLookupResult {
    /// Resolved to a readable non-platform file to be verified by bounded
    /// transitive lexing.
    Found(ResolvedSkippedHeader),
    /// Literal angle `#include <...>` resolved to a system or toolchain
    /// resource-dir header (platform text under A2'(i); not read or lexed).
    PlatformSystem {
        /// Existing `FileId` in `sm`, if this file is already known to `sm`.
        sm_file: Option<FileId>,
    },
    /// Search completed cleanly across this run's include search path and no
    /// matching file exists (A1/A3'-unresolvable).
    NotFound,
    /// Lookup could not prove non-existence or could not read/decode the file
    /// (e.g. unsupported resolver, I/O error, non-UTF-8, size limit, or overlay
    /// loader failure). Callers must fail closed.
    Opaque,
}

/// Read-only, side-effect-free `#include` lookup snapshot attached to a
/// [`crate::PpRecord`] for post-preprocessing skipped-include analysis (WP-5271).
pub trait SkippedIncludeLookup: std::fmt::Debug + Send + Sync {
    /// Resolves a literal `#include "name"` (`angled = false`) or
    /// `#include <name>` (`angled = true`) from an includer whose search path
    /// name is `includer_search_name`, using the exact same search rules as live
    /// `#include` without mutating `sm`.
    fn resolve_skipped(
        &self,
        sm: &SourceManager,
        name: &str,
        angled: bool,
        includer_search_name: Option<&str>,
    ) -> SkippedLookupResult;

    /// Resolves a literal `#include` like [`Self::resolve_skipped`], but also
    /// reads and returns [`SkippedLookupResult::Found`] when an angled
    /// `#include <...>` resolves to a system or toolchain resource-dir header
    /// (used by bounded transitive-closure proofs that do not assume A2').
    fn resolve_skipped_readable(
        &self,
        sm: &SourceManager,
        name: &str,
        angled: bool,
        includer_search_name: Option<&str>,
    ) -> SkippedLookupResult {
        self.resolve_skipped(sm, name, angled, includer_search_name)
    }

    /// Resolves a header already identified by its `SourceManager` search path
    /// (as recorded by `SourceManager::include_search_name`) without prepending
    /// a redundant `./` prefix (WP-5477).
    #[doc(hidden)]
    fn resolve_skipped_path(&self, sm: &SourceManager, path: &str) -> SkippedLookupResult {
        let trimmed = path.strip_prefix("./").unwrap_or(path);
        self.resolve_skipped_readable(sm, trimmed, path.starts_with('/'), None)
    }

    /// Cumulative, deterministically sorted (by `path` bytes) snapshot of all
    /// candidate paths probed through this lookup so far (WP-5477).
    ///
    /// Returns `None` if this lookup implementation does not track probes so
    /// callers never mistake an unlogged custom resolver for "no probes".
    fn skipped_probes(&self) -> Option<Vec<SkippedProbeEntry>> {
        None
    }
}

/// Which construct asked for a file.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum IncludeKind {
    /// `#include`.
    Include,
    /// `#include_next` (GNU): continue the search after the directory the
    /// current file was found in.
    IncludeNext,
    /// `#import` (Objective-C / GNU; `#include` with implicit `#pragma once`).
    Import,
    /// `__has_include(...)`: only existence is asked; the file is not entered.
    HasInclude,
    /// `__has_include_next(...)`.
    HasIncludeNext,
}

/// One request to find a header ([cpp.include]/2-4).
#[derive(Clone, Debug)]
pub struct IncludeRequest {
    /// The directive or operator.
    pub kind: IncludeKind,
    /// The name between the delimiters (`<` `>` or `"` `"`), as written
    /// (escape sequences are not processed, [lex.header]).
    pub name: String,
    /// `<...>` form.
    pub angled: bool,
    /// The physical file containing the directive (`None` for the
    /// predefines buffer or an unknown context).
    pub includer: Option<FileId>,
    /// For `#include_next` / `__has_include_next`: the
    /// [`ResolvedInclude::lookup_index`] of the file containing the
    /// directive, `None` if it was not found through a search path (the
    /// main file), in which case the search starts at the beginning, as
    /// for `#include` (clang warns `pp_include_next_in_primary`).
    pub lookup_from: Option<u32>,
    /// Span of the header name (the whole `<...>` / `"..."` token or token
    /// sequence).
    pub name_span: Span,
    /// Span of the directive name (`include`, `__has_include`, ...).
    pub directive_span: Span,
}

/// A found header.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResolvedInclude {
    /// The buffer, already loaded into the source manager.
    pub file: FileId,
    /// Position in the search path where it was found (for
    /// `#include_next`); `None` if found relative to the includer.
    pub lookup_index: Option<u32>,
    /// Found in a system directory, or relative to a system header
    /// (suppresses warnings; line-marker flag 3).
    pub system: bool,
    /// Found in an `extern "C"` system directory (clang
    /// `C_ExternCSystem`, `-internal-externc-isystem`; line-marker flag
    /// 4). Implies `system`.
    pub extern_c: bool,
    /// The path it was found by: the directory joined with the name, not
    /// normalized (clang's `FileEntryRef` name). The `-M` dependency output
    /// lists every distinct path a file was reached by, while `__FILE__`
    /// and line markers keep the name the file was first loaded by, so the
    /// two differ for a second spelling through a symlink or a `..` path.
    /// `None` when the resolver has no path (in-memory headers): the
    /// file's name is used.
    pub path: Option<String>,
}

/// One `#embed` request ([cpp.embed]). The resource name is resolved like
/// an include; the parameters were already parsed by the core.
#[derive(Clone, Debug)]
pub struct EmbedRequest {
    /// The name between the delimiters.
    pub name: String,
    /// `<...>` form.
    pub angled: bool,
    /// The physical file containing the directive.
    pub includer: Option<FileId>,
    /// `limit(N)`: read at most this many bytes.
    pub limit: Option<u64>,
    /// `clang::offset(N)`: skip this many bytes first.
    pub offset: Option<u64>,
    /// Span of the resource name.
    pub name_span: Span,
    /// True for `__has_embed`: only existence and emptiness are asked.
    pub query_only: bool,
    /// True when the caller wants the resource's [`FileId`] in the
    /// [`SourceManager`] (for [`crate::PpRecord`] `Embedded` rows, WP-3862).
    /// False when recording is off or for `__has_embed` (zero cost).
    pub need_file: bool,
}

/// The contents of an embedded resource.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EmbedData {
    /// The bytes, already cut to `offset`/`limit`.
    pub bytes: Vec<u8>,
    /// The path the resource was read from, as the resolver spelled it
    /// (`None`: not known, a resource replayed from a module file); the
    /// preprocessing record keeps it ([`crate::PpRecord::resource`]).
    pub path: Option<String>,
    /// The index in the `--embed-dir` list it was found at (`None`:
    /// relative to the includer, as written, or an absolute name), as an
    /// inclusion's [`crate::Inclusion::lookup`].
    pub lookup: Option<u32>,
    /// The resource's [`FileId`] in the [`SourceManager`] (same identity as
    /// `Entered` rows' `file`) when [`EmbedRequest::need_file`] was set and
    /// the bytes came from a file; `None` when `need_file` was false or when
    /// replayed from a module file (WP-3862).
    pub file: Option<FileId>,
}

/// Finds headers and resources for the preprocessor.
///
/// Implemented by WP-014's header search (and WP-016 for `#embed`).
/// Methods take `&mut self` so implementations can cache freely.
pub trait IncludeResolver {
    /// Finds and loads the header named by `req`, or `None` if it does not
    /// exist (the core reports `pp_file_not_found`, a fatal error, for
    /// `#include`; `__has_include` evaluates to 0).
    fn resolve(&mut self, sm: &SourceManager, req: &IncludeRequest) -> Option<ResolvedInclude>;

    /// Checks a header-unit capsule's include results against this resolver.
    /// A successful check proves that the same files and text are selected.
    /// It does not emit lookup events or change header characteristics.
    /// A resolver without this capability returns `false`.
    #[doc(hidden)]
    fn capsule_includes_match(
        &mut self,
        _sm: &SourceManager,
        _capsule: &crate::bmi::Capsule,
        _main: FileId,
    ) -> bool {
        false
    }

    /// The path built from the requested search directory when it differs
    /// from the realized path in `result`. GCC source-location builtins and
    /// BMI replay need the requested spelling.
    fn requested_path(&self, req: &IncludeRequest, result: &ResolvedInclude) -> Option<String> {
        let _ = (req, result);
        None
    }

    /// Finds and reads the resource named by `req`, or `None` if it does
    /// not exist. The default supports no resources.
    fn resolve_embed(&mut self, sm: &SourceManager, req: &EmbedRequest) -> Option<EmbedData> {
        let _ = (sm, req);
        None
    }

    /// Probes what a skipped-group inclusion directive (`#include`,
    /// `#include_next`, `#import`, or `#embed`) with a header-name operand
    /// would resolve to under the current search state, without opening or
    /// reading target files, firing observers, updating header characteristic
    /// state, or emitting diagnostics (spec/pp.md "Preprocessing record",
    /// WP-3865). When lookup logging is enabled, implementations such as
    /// [`crate::HeaderSearch`] record the probe in [`crate::LookupLog`]
    /// (WP-5181).
    ///
    /// The default returns [`crate::SkippedIncResolution::Unresolved`].
    fn probe_skipped(
        &mut self,
        sm: &SourceManager,
        kind: crate::record::IncKind,
        name: &str,
        angled: bool,
        includer: Option<FileId>,
        lookup_from: Option<u32>,
    ) -> crate::record::SkippedIncResolution {
        let _ = (sm, kind, name, angled, includer, lookup_from);
        crate::record::SkippedIncResolution::Unresolved
    }

    /// The lookups recorded so far, if this resolver records them
    /// (WP-1403, spec/pp.md "Lookup log"); the default records none.
    fn take_lookup_log(&mut self) -> Option<crate::LookupLog> {
        None
    }

    /// Records a module probe of `import` (WP-3276, spec/pp.md "Lookup
    /// log"): the candidate `path` (absolute) and whether it is a file,
    /// in probe order, if this resolver records lookups; the default
    /// records none.
    fn record_module_probe(&mut self, path: &str, found: bool) {
        let _ = (path, found);
    }

    /// The header name, `<...>` or `"..."`, to suggest in a diagnostic
    /// asking for `file` to be included, given the main file's directory
    /// (clang `suggestPathToFileForDiagnostics`). The default suggests
    /// nothing.
    fn suggest_include(
        &self,
        sm: &SourceManager,
        file: FileId,
        main_dir: Option<&str>,
    ) -> Option<String> {
        let _ = (sm, file, main_dir);
        None
    }

    /// Returns a standalone read-only snapshot of this resolver's `#include`
    /// lookup state for post-preprocessing skipped-include analysis (WP-5271).
    /// Returns `None` if unsupported (callers fail closed).
    fn skipped_include_lookup(&self) -> Option<Arc<dyn SkippedIncludeLookup>> {
        None
    }
}

/// The resolver installed by default: finds nothing. `#include` then
/// reports `pp_file_not_found`.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoIncludes;

impl IncludeResolver for NoIncludes {
    fn resolve(&mut self, _sm: &SourceManager, _req: &IncludeRequest) -> Option<ResolvedInclude> {
        None
    }

    fn probe_skipped(
        &mut self,
        _sm: &SourceManager,
        _kind: crate::record::IncKind,
        _name: &str,
        _angled: bool,
        _includer: Option<FileId>,
        _lookup_from: Option<u32>,
    ) -> crate::record::SkippedIncResolution {
        crate::record::SkippedIncResolution::NotFound
    }
}

/// An in-memory resolver for tests: a flat map from header name to text
/// (both `"name"` and `<name>` look in the same map; `system_headers`
/// lists names found through the angled path only, with
/// `lookup_index = Some(1)`; others get `Some(0)`). Each header is added
/// to the source manager as a virtual buffer the first time it is found.
///
/// `#include_next` from a header found at index `i` finds only
/// `next_headers` entries (a second "directory" at index `i + 1`).
#[derive(Debug, Default)]
pub struct MemoryResolver {
    headers: HashMap<String, String>,
    system_headers: HashMap<String, String>,
    next_headers: HashMap<String, String>,
    resources: HashMap<String, Vec<u8>>,
    loaded: Arc<Mutex<HashMap<(u8, String), FileId>>>,
}

impl Clone for MemoryResolver {
    fn clone(&self) -> Self {
        let loaded = self.loaded.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        Self {
            headers: self.headers.clone(),
            system_headers: self.system_headers.clone(),
            next_headers: self.next_headers.clone(),
            resources: self.resources.clone(),
            loaded: Arc::new(Mutex::new(loaded)),
        }
    }
}

impl MemoryResolver {
    /// An empty resolver.
    pub fn new() -> MemoryResolver {
        MemoryResolver::default()
    }

    /// Adds a header found by both `"name"` and `<name>`.
    #[must_use]
    pub fn with_header(mut self, name: &str, text: &str) -> MemoryResolver {
        self.headers.insert(name.into(), text.into());
        self
    }

    /// Adds a header found only by `<name>`, as a system header.
    #[must_use]
    pub fn with_system_header(mut self, name: &str, text: &str) -> MemoryResolver {
        self.system_headers.insert(name.into(), text.into());
        self
    }

    /// Adds a header found only by `#include_next` from a header.
    #[must_use]
    pub fn with_next_header(mut self, name: &str, text: &str) -> MemoryResolver {
        self.next_headers.insert(name.into(), text.into());
        self
    }

    /// Adds an `#embed` resource.
    #[must_use]
    pub fn with_resource(mut self, name: &str, bytes: &[u8]) -> MemoryResolver {
        self.resources.insert(name.into(), bytes.to_vec());
        self
    }

    fn load(&mut self, sm: &SourceManager, dir: u8, name: &str, text: &str) -> Option<FileId> {
        let mut loaded = self.loaded.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(&f) = loaded.get(&(dir, name.to_string())) {
            if sm.is_loaded(f) {
                return Some(f);
            }
            sm.promote_virtual(f, text.to_string()).ok()?;
            return Some(f);
        }
        let f = sm.add_virtual(name, text.to_string()).ok()?;
        loaded.insert((dir, name.to_string()), f);
        Some(f)
    }

    fn identify(&mut self, sm: &SourceManager, dir: u8, name: &str) -> FileId {
        let mut loaded = self.loaded.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(&f) = loaded.get(&(dir, name.to_string())) {
            return f;
        }
        let f = sm.add_identified_virtual(name);
        loaded.insert((dir, name.to_string()), f);
        f
    }
}

#[derive(Debug)]
struct MemorySkippedLookup {
    headers: HashMap<String, Arc<str>>,
    system_headers: HashSet<String>,
    loaded: Arc<Mutex<HashMap<(u8, String), FileId>>>,
    log: SkippedProbeLog,
}

impl SkippedIncludeLookup for MemorySkippedLookup {
    fn resolve_skipped(
        &self,
        sm: &SourceManager,
        name: &str,
        angled: bool,
        _includer_search_name: Option<&str>,
    ) -> SkippedLookupResult {
        if let Some(text) = self.headers.get(name) {
            self.log.record(
                name,
                SkippedProbeOrigin::InMemory,
                SkippedProbeOutcome::Found {
                    text_read: true,
                    identity: format!("memory:0:{name}"),
                },
            );
            let sm_file = self
                .loaded
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&(0, name.to_owned()))
                .copied()
                .or_else(|| sm.file_ids().find(|&f| sm.is_virtual(f) && sm.file_name(f) == name));
            let key = sm_file.map_or_else(
                || SkippedTargetKey::Memory(0, name.to_owned()),
                SkippedTargetKey::File,
            );
            return SkippedLookupResult::Found(ResolvedSkippedHeader {
                key,
                sm_file,
                search_name: name.to_owned(),
                text: Arc::clone(text),
            });
        }
        if angled && self.system_headers.contains(name) {
            self.log.record(
                name,
                SkippedProbeOrigin::InMemory,
                SkippedProbeOutcome::Found {
                    text_read: false,
                    identity: format!("memory:1:{name}"),
                },
            );
            let sm_file = self
                .loaded
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&(1, name.to_owned()))
                .copied();
            return SkippedLookupResult::PlatformSystem { sm_file };
        }
        self.log.record(name, SkippedProbeOrigin::InMemory, SkippedProbeOutcome::Missing);
        SkippedLookupResult::NotFound
    }

    fn skipped_probes(&self) -> Option<Vec<SkippedProbeEntry>> {
        Some(self.log.snapshot())
    }
}

impl IncludeResolver for MemoryResolver {
    fn resolve(&mut self, sm: &SourceManager, req: &IncludeRequest) -> Option<ResolvedInclude> {
        let next = matches!(req.kind, IncludeKind::IncludeNext | IncludeKind::HasIncludeNext)
            && req.lookup_from.is_some();
        if next {
            let text = self.next_headers.get(&req.name)?.clone();
            let file = self.load(sm, 2, &req.name, &text)?;
            return Some(ResolvedInclude {
                file,
                lookup_index: Some(2),
                system: false,
                extern_c: false,
                path: None,
            });
        }
        if let Some(text) = self.headers.get(&req.name).cloned() {
            let file = self.load(sm, 0, &req.name, &text)?;
            return Some(ResolvedInclude {
                file,
                lookup_index: Some(0),
                system: false,
                extern_c: false,
                path: None,
            });
        }
        if req.angled
            && let Some(text) = self.system_headers.get(&req.name).cloned()
        {
            let file = self.load(sm, 1, &req.name, &text)?;
            return Some(ResolvedInclude {
                file,
                lookup_index: Some(1),
                system: true,
                extern_c: false,
                path: None,
            });
        }
        None
    }

    fn resolve_embed(&mut self, sm: &SourceManager, req: &EmbedRequest) -> Option<EmbedData> {
        let (bytes, file_dir) = {
            let all = self.resources.get(&req.name)?;
            let start =
                usize::try_from(req.offset.unwrap_or(0)).unwrap_or(usize::MAX).min(all.len());
            let rest = &all[start..];
            let len = req
                .limit
                .map_or(rest.len(), |l| usize::try_from(l).unwrap_or(usize::MAX).min(rest.len()));
            let file_dir = req.need_file.then(|| {
                if self.headers.get(&req.name).is_some_and(|t| t.as_bytes() == all.as_slice()) {
                    0
                } else {
                    3
                }
            });
            (rest[..len].to_vec(), file_dir)
        };
        let file = file_dir.map(|dir| self.identify(sm, dir, &req.name));
        Some(EmbedData { bytes, path: Some(req.name.clone()), lookup: None, file })
    }

    fn probe_skipped(
        &mut self,
        sm: &SourceManager,
        kind: crate::record::IncKind,
        name: &str,
        angled: bool,
        _includer: Option<FileId>,
        lookup_from: Option<u32>,
    ) -> crate::record::SkippedIncResolution {
        use crate::record::{IncKind, SkippedIncResolution};
        if kind == IncKind::Embed {
            let Some(all) = self.resources.get(name) else {
                return SkippedIncResolution::NotFound;
            };
            let dir = if self.headers.get(name).is_some_and(|t| t.as_bytes() == all.as_slice()) {
                0
            } else {
                3
            };
            return SkippedIncResolution::Found(self.identify(sm, dir, name));
        }
        if kind == IncKind::IncludeNext && lookup_from.is_some() {
            return if self.next_headers.contains_key(name) {
                SkippedIncResolution::Found(self.identify(sm, 2, name))
            } else {
                SkippedIncResolution::NotFound
            };
        }
        if self.headers.contains_key(name) {
            return SkippedIncResolution::Found(self.identify(sm, 0, name));
        }
        if angled && self.system_headers.contains_key(name) {
            return SkippedIncResolution::Found(self.identify(sm, 1, name));
        }
        SkippedIncResolution::NotFound
    }

    fn skipped_include_lookup(&self) -> Option<Arc<dyn SkippedIncludeLookup>> {
        Some(Arc::new(MemorySkippedLookup {
            headers: self
                .headers
                .iter()
                .map(|(k, v)| (k.clone(), Arc::<str>::from(v.as_str())))
                .collect(),
            system_headers: self.system_headers.keys().cloned().collect(),
            loaded: Arc::clone(&self.loaded),
            log: SkippedProbeLog::new(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct UnloggedLookup;

    impl SkippedIncludeLookup for UnloggedLookup {
        fn resolve_skipped(
            &self,
            _sm: &SourceManager,
            _name: &str,
            _angled: bool,
            _includer_search_name: Option<&str>,
        ) -> SkippedLookupResult {
            SkippedLookupResult::NotFound
        }
    }

    #[test]
    fn probe_log_is_lazy_monotone_sorted_and_poison_tolerant() {
        let log = SkippedProbeLog::new();
        assert!(log.entries.get().is_none());
        assert!(log.snapshot().is_empty());
        assert!(log.entries.get().is_none(), "snapshot on empty log allocates nothing");

        // Record out of order and exercise the file-facet monotone merge lattice.
        log.record("z.h", SkippedProbeOrigin::Disk, SkippedProbeOutcome::Missing);
        log.record(
            "a.h",
            SkippedProbeOrigin::Disk,
            SkippedProbeOutcome::Found { text_read: false, identity: "/id/a.h".to_owned() },
        );
        log.record("a.h", SkippedProbeOrigin::Disk, SkippedProbeOutcome::Missing);
        log.record(
            "m.h",
            SkippedProbeOrigin::Overlay,
            SkippedProbeOutcome::Found { text_read: false, identity: "overlay:m.h".to_owned() },
        );
        log.record(
            "m.h",
            SkippedProbeOrigin::Overlay,
            SkippedProbeOutcome::Found { text_read: true, identity: "overlay:m.h".to_owned() },
        );
        log.record(
            "m.h",
            SkippedProbeOrigin::Disk,
            SkippedProbeOutcome::Found { text_read: false, identity: "/disk/m.h".to_owned() },
        );

        // Poison the mutex and verify snapshot and record both recover without panicking.
        let lock = log.entries.get().expect("initialized");
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = lock.lock().unwrap();
            panic!("intentional poison");
        }));
        log.record(
            "z.h",
            SkippedProbeOrigin::Disk,
            SkippedProbeOutcome::Found { text_read: true, identity: "/id/z.h".to_owned() },
        );

        assert_eq!(
            log.snapshot(),
            vec![
                SkippedProbeEntry {
                    path: "a.h".to_owned(),
                    origin: SkippedProbeOrigin::Disk,
                    outcome: SkippedProbeOutcome::Found {
                        text_read: false,
                        identity: "/id/a.h".to_owned(),
                    },
                },
                SkippedProbeEntry {
                    path: "m.h".to_owned(),
                    origin: SkippedProbeOrigin::Overlay,
                    outcome: SkippedProbeOutcome::Found {
                        text_read: true,
                        identity: "overlay:m.h".to_owned(),
                    },
                },
                SkippedProbeEntry {
                    path: "z.h".to_owned(),
                    origin: SkippedProbeOrigin::Disk,
                    outcome: SkippedProbeOutcome::Found {
                        text_read: true,
                        identity: "/id/z.h".to_owned(),
                    },
                },
            ]
        );
    }

    #[test]
    fn probe_log_preserves_incomparable_mixed_facets_on_same_path() {
        let log = SkippedProbeLog::new();
        // Found(false, identity) + Opaque(TooLarge) on the same path keep BOTH.
        log.record(
            "b.h",
            SkippedProbeOrigin::Disk,
            SkippedProbeOutcome::Found { text_read: false, identity: "/id/b.h".to_owned() },
        );
        log.record(
            "b.h",
            SkippedProbeOrigin::Disk,
            SkippedProbeOutcome::Opaque(SkippedOpaqueReason::TooLarge),
        );
        // DroppedSearchDir(Nonexistent) + Missing on the same path keep BOTH.
        log.record("d_dir", SkippedProbeOrigin::Disk, SkippedProbeOutcome::Missing);
        log.record(
            "d_dir",
            SkippedProbeOrigin::Disk,
            SkippedProbeOutcome::DroppedSearchDir(SkippedDroppedDirReason::Nonexistent),
        );
        // DroppedSearchDir(Duplicate) + Opaque(NotRegularFile) keep BOTH regardless of order.
        log.record(
            "dup_dir",
            SkippedProbeOrigin::Disk,
            SkippedProbeOutcome::Opaque(SkippedOpaqueReason::NotRegularFile),
        );
        log.record(
            "dup_dir",
            SkippedProbeOrigin::Disk,
            SkippedProbeOutcome::DroppedSearchDir(SkippedDroppedDirReason::Duplicate {
                kept: "d1".to_owned(),
                canonical: "/abs/d1".to_owned(),
            }),
        );

        assert_eq!(
            log.snapshot(),
            vec![
                SkippedProbeEntry {
                    path: "b.h".to_owned(),
                    origin: SkippedProbeOrigin::Disk,
                    outcome: SkippedProbeOutcome::Found {
                        text_read: false,
                        identity: "/id/b.h".to_owned(),
                    },
                },
                SkippedProbeEntry {
                    path: "b.h".to_owned(),
                    origin: SkippedProbeOrigin::Disk,
                    outcome: SkippedProbeOutcome::Opaque(SkippedOpaqueReason::TooLarge),
                },
                SkippedProbeEntry {
                    path: "d_dir".to_owned(),
                    origin: SkippedProbeOrigin::Disk,
                    outcome: SkippedProbeOutcome::Missing,
                },
                SkippedProbeEntry {
                    path: "d_dir".to_owned(),
                    origin: SkippedProbeOrigin::Disk,
                    outcome: SkippedProbeOutcome::DroppedSearchDir(
                        SkippedDroppedDirReason::Nonexistent,
                    ),
                },
                SkippedProbeEntry {
                    path: "dup_dir".to_owned(),
                    origin: SkippedProbeOrigin::Disk,
                    outcome: SkippedProbeOutcome::Opaque(SkippedOpaqueReason::NotRegularFile),
                },
                SkippedProbeEntry {
                    path: "dup_dir".to_owned(),
                    origin: SkippedProbeOrigin::Disk,
                    outcome: SkippedProbeOutcome::DroppedSearchDir(
                        SkippedDroppedDirReason::Duplicate {
                            kept: "d1".to_owned(),
                            canonical: "/abs/d1".to_owned(),
                        },
                    ),
                },
            ]
        );
    }

    #[test]
    fn memory_skipped_lookup_logs_in_memory_probes_and_unlogged_returns_none() {
        let sm = SourceManager::new();
        let unlogged = UnloggedLookup;
        assert_eq!(unlogged.skipped_probes(), None);

        let resolver = MemoryResolver::new()
            .with_header("u.h", "int u;\n")
            .with_system_header("sys.h", "int s;\n");
        let lookup = resolver.skipped_include_lookup().expect("memory skipped lookup");
        assert_eq!(lookup.skipped_probes(), Some(Vec::new()));

        assert!(matches!(
            lookup.resolve_skipped(&sm, "missing.h", false, None),
            SkippedLookupResult::NotFound
        ));
        assert!(matches!(
            lookup.resolve_skipped(&sm, "sys.h", true, None),
            SkippedLookupResult::PlatformSystem { .. }
        ));
        assert!(matches!(
            lookup.resolve_skipped(&sm, "u.h", false, None),
            SkippedLookupResult::Found(_)
        ));

        assert_eq!(
            lookup.skipped_probes(),
            Some(vec![
                SkippedProbeEntry {
                    path: "missing.h".to_owned(),
                    origin: SkippedProbeOrigin::InMemory,
                    outcome: SkippedProbeOutcome::Missing,
                },
                SkippedProbeEntry {
                    path: "sys.h".to_owned(),
                    origin: SkippedProbeOrigin::InMemory,
                    outcome: SkippedProbeOutcome::Found {
                        text_read: false,
                        identity: "memory:1:sys.h".to_owned(),
                    },
                },
                SkippedProbeEntry {
                    path: "u.h".to_owned(),
                    origin: SkippedProbeOrigin::InMemory,
                    outcome: SkippedProbeOutcome::Found {
                        text_read: true,
                        identity: "memory:0:u.h".to_owned(),
                    },
                },
            ])
        );
    }
}
