//! `SourceManager`: buffers, location mapping, expansions, presumed locations.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock, RwLockReadGuard};
use std::{error, fmt, fs, io};

use kiln_snap::Snap;

use crate::arena::AppendVec;
use crate::filesystem::{CanonicalPathAliases, canonical_paths_equal};
use crate::fx::FxHashMap;
use crate::hash::content_hash;
use crate::loc::{FileId, Loc, MACRO_BIT, Span};
use crate::overlay::{self, DirCache, Held, LoadFailures, Overlay, Resolved};
use crate::workdir::WorkDir;

mod inclusions;
mod snap;

pub use inclusions::InclusionRoot;

/// Exclusive end of the file-location space (`[1, 2^31)`).
const FILE_SPACE_END: u64 = 1 << 31;

/// The name of the token-paste and stringizing buffers
/// ([`SourceManager::is_written_in_scratch_space`]; `kiln_diag`'s
/// `SCRATCH_BUFFER_NAME`).
const SCRATCH: &str = "<scratch space>";

/// Exclusive end of the macro-location space (`[2^31, 2^32)`).
const MACRO_SPACE_END: u64 = 1 << 32;

/// The location space (2^31 positions each for buffers and for macro
/// expansions) is exhausted. Fatal for the translation unit, like clang's
/// "ran out of source locations".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocSpaceExhausted;

impl fmt::Display for LocSpaceExhausted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ran out of source locations; translation unit too large")
    }
}

impl error::Error for LocSpaceExhausted {}

/// Why [`SourceManager::load_file`] failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum LoadError {
    /// Opening or reading the path failed.
    Io(io::Error),
    /// The file does not fit in the remaining location space.
    LocSpaceExhausted,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Io(e) => e.fmt(f),
            LoadError::LocSpaceExhausted => LocSpaceExhausted.fmt(f),
        }
    }
}

impl error::Error for LoadError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            LoadError::Io(e) => Some(e),
            LoadError::LocSpaceExhausted => None,
        }
    }
}

impl From<io::Error> for LoadError {
    fn from(e: io::Error) -> Self {
        LoadError::Io(e)
    }
}

impl From<LocSpaceExhausted> for LoadError {
    fn from(_: LocSpaceExhausted) -> Self {
        LoadError::LocSpaceExhausted
    }
}

/// One maximal invalid UTF-8 sequence replaced by U+FFFD at load time.
#[derive(Debug, Clone, PartialEq, Eq, Snap)]
pub struct Replacement {
    /// Byte offset of the U+FFFD (3 bytes) in the decoded text.
    pub offset: u32,
    /// The original invalid bytes (1 to 3 bytes).
    pub bytes: Box<[u8]>,
}

/// What happened while decoding a buffer, returned as data so that
/// `kiln_diag` can render it (this crate has no diagnostics dependency).
#[derive(Debug, Clone, Default, PartialEq, Eq, Snap)]
pub struct LoadReport {
    /// Invalid UTF-8 sequences in file order. Each maximal invalid
    /// subsequence (as defined by [`std::str::Utf8Chunk`]) became one U+FFFD.
    pub replacements: Vec<Replacement>,
}

impl LoadReport {
    /// True if the buffer was valid UTF-8.
    pub fn is_clean(&self) -> bool {
        self.replacements.is_empty()
    }
}

/// A physical line/column position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snap)]
pub struct LineCol {
    /// The buffer.
    pub file: FileId,
    /// 1-based line number.
    pub line: u32,
    /// 1-based column, counted in bytes.
    pub col: u32,
}

/// A presumed position: the physical position adjusted by `#line`
/// directives ([cpp.line]); what `__LINE__`, `__FILE__` and diagnostics
/// report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresumedLoc<'a> {
    /// The physical buffer.
    pub file: FileId,
    /// Presumed file name: the last `#line` name in effect, else the
    /// buffer's name.
    pub file_name: &'a str,
    /// Presumed 1-based line number.
    pub line: u32,
    /// 1-based byte column (unaffected by `#line`).
    pub col: u32,
}

/// What an expansion entry represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snap)]
pub enum ExpansionKind {
    /// Tokens produced by expanding a macro: its replacement list, or the
    /// result of a builtin macro, `#` or `##`. `name` is the span of the
    /// macro-name token at the invocation (used for "expanded from macro"
    /// notes; its text is `SourceManager::span_text(name)`).
    Macro {
        /// Span of the macro-name token of the invocation.
        name: Span,
    },
    /// Tokens of a macro argument substituted for a parameter. The
    /// spelling is where the argument was written; the expansion span is
    /// the parameter token in the macro's replacement list (itself a macro
    /// location of the enclosing [`ExpansionKind::Macro`] entry).
    MacroArg,
    /// The bytes of an `#embed` directive ([cpp.embed]; WP-2544): the
    /// integer literals and commas the preprocessor spells for the
    /// resource in a scratch buffer. The expansion span is the
    /// directive's `#` (one character), where clang puts its one
    /// `annot_embed` token: a diagnostic in the bytes points there, with
    /// no "expanded from" note, and the bytes have a place in the unit's
    /// order (spec/source.md "Expansion entries").
    Embed,
}

/// One expansion entry (modeled on clang's expansion `SLocEntry`).
///
/// Location `base + n` (for `n <= len`) is spelled at `spelling + n` and
/// was produced by the invocation covering `expansion`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snap)]
pub struct ExpansionInfo {
    /// First location of the entry's range `[base, base + len]`.
    pub base: Loc,
    /// Length in bytes of the spelled range.
    pub len: u32,
    /// Where `base` is spelled; may itself be a macro location.
    pub spelling: Loc,
    /// The range that was replaced: the macro invocation for
    /// [`ExpansionKind::Macro`], the parameter token for
    /// [`ExpansionKind::MacroArg`], the directive's `#` for
    /// [`ExpansionKind::Embed`].
    pub expansion: Span,
    /// What produced the entry.
    pub kind: ExpansionKind,
}

impl ExpansionInfo {
    /// The spelled range `[spelling, spelling + len)`: where the entry's
    /// characters are written (itself a macro range when `spelling` is a
    /// macro location).
    pub fn spelling_range(&self) -> Span {
        Span::new(self.spelling, self.spelling.with_offset(self.len))
    }
}

/// One expansion entry as [`SourceManager::expansion_entries`] lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpansionEntry {
    /// The entry's position in creation order (0-based). It never changes:
    /// the table is append-only.
    pub index: u32,
    /// The entry: kind, spelled range ([`ExpansionInfo::spelling_range`])
    /// and expansion range.
    pub info: ExpansionInfo,
    /// The entry holding `info.expansion.lo` (the enclosing expansion the
    /// invocation or parameter token was produced by), by index; `None`
    /// when that is a file location. Always below `index`.
    pub parent: Option<u32>,
}

/// The iterator of [`SourceManager::expansion_entries`].
#[derive(Debug, Clone)]
pub struct ExpansionEntries<'a> {
    sm: &'a SourceManager,
    next: u32,
    end: u32,
    /// Index into `macro_names` of the next macro entry's name.
    name: u32,
    /// The last parent found (a hint for the next lookup).
    hint: u32,
}

impl Iterator for ExpansionEntries<'_> {
    type Item = ExpansionEntry;

    fn next(&mut self) -> Option<ExpansionEntry> {
        if self.next >= self.end {
            return None;
        }
        let index = self.next;
        let e = self.sm.expansions.get(index)?;
        self.next += 1;
        let kind = if e.is_macro_kind() {
            let &(b, name) = self.sm.macro_names.get(self.name)?;
            debug_assert_eq!(b, e.base);
            self.name += 1;
            ExpansionKind::Macro { name }
        } else if e.is_embed_kind() {
            ExpansionKind::Embed
        } else {
            ExpansionKind::MacroArg
        };
        let info = ExpansionInfo {
            base: e.base,
            len: e.len(),
            spelling: e.spelling,
            expansion: e.expansion,
            kind,
        };
        let parent = self.sm.expansion_index(e.expansion.lo, self.hint);
        if let Some(p) = parent {
            self.hint = p;
        }
        Some(ExpansionEntry { index, info, parent })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = (self.end - self.next) as usize;
        (n, Some(n))
    }
}

impl ExactSizeIterator for ExpansionEntries<'_> {}

/// Set in [`Entry::len_kind`] for [`ExpansionKind::Macro`] entries.
/// Free because an entry is shorter than the 2^31-position macro space.
const MACRO_KIND: u32 = 1 << 31;
/// Set in [`Entry::len_kind`] for [`ExpansionKind::Embed`] entries; an
/// entry is shorter than 2^30 positions (`add_expansion` refuses a longer
/// one), so the bit is free too.
const EMBED_KIND: u32 = 1 << 30;

/// How an expansion entry is stored (24 bytes; [`ExpansionInfo`] is the
/// public view). The macro-name span of a [`ExpansionKind::Macro`] entry
/// lives in [`SourceManager::macro_names`]: argument entries, which
/// dominate deep expansions, do not need one.
#[derive(Debug, Clone, Copy, Snap)]
struct Entry {
    base: Loc,
    /// `len` | [`MACRO_KIND`] or [`EMBED_KIND`].
    len_kind: u32,
    spelling: Loc,
    /// [`SourceManager::spelling_loc`] of `spelling`, computed once when
    /// the entry is created so that spelling lookups are O(1) whatever the
    /// depth of the chain (every link maps the entry by a constant offset).
    file_spelling: Loc,
    expansion: Span,
}

impl Entry {
    fn len(&self) -> u32 {
        self.len_kind & !(MACRO_KIND | EMBED_KIND)
    }

    fn is_macro_kind(&self) -> bool {
        self.len_kind & MACRO_KIND != 0
    }

    fn is_embed_kind(&self) -> bool {
        self.len_kind & EMBED_KIND != 0
    }

    /// An [`ExpansionKind::MacroArg`] entry.
    fn is_arg_kind(&self) -> bool {
        self.len_kind & (MACRO_KIND | EMBED_KIND) == 0
    }

    fn contains(&self, loc: Loc) -> bool {
        loc.0.checked_sub(self.base.0).is_some_and(|off| off <= self.len())
    }
}

#[derive(Debug, Clone, Copy, Snap)]
struct LineDirective {
    /// Offset of the first byte of the line the directive renumbers.
    offset: u32,
    /// Physical 1-based line containing `offset`.
    phys_line: u32,
    /// Presumed line number of that line.
    new_line: u32,
    /// Index into `presumed_names`, or `None` for the buffer's own name.
    name: Option<u32>,
}

/// The recorded text of a lazy buffer, when the file on disk no longer
/// holds it ([`SourceManager::add_lazy_file`]): a module file's copy of
/// the file, read again on demand.
pub type LazyCopy = Box<dyn Fn() -> Option<String> + Send + Sync>;

/// How a lazy buffer's text was found ([`SourceManager::lazy_fallbacks`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snap)]
pub enum LazyOutcome {
    /// The file on disk had the recorded length and content hash.
    Disk,
    /// The file changed; the recorded copy was used.
    Copy,
    /// Neither the file nor a copy had the recorded content: the buffer
    /// has no lines or columns (its locations are not printed).
    Unavailable,
}

/// Where a buffer's text comes from ([`SourceManager::file_origin`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileOrigin {
    /// Read from disk when it was created ([`SourceManager::load_file`]
    /// and its variants).
    Disk,
    /// In memory ([`SourceManager::add_virtual`]): the predefines, the
    /// command line's macros, standard input, token-paste results.
    Virtual,
    /// A file a module file or a snapshot recorded, read on first use
    /// ([`SourceManager::add_lazy_file`]).
    Lazy,
    /// A file on disk whose content the run's [`Overlay`] replaces
    /// ([`SourceManager::set_overlay`]): the overlay's bytes, loaded as
    /// [`SourceManager::load_file`] loads a file.
    Overlay,
    /// Identified by file identity (`stat`) only, with zero bytes read and
    /// zero location space consumed ([`SourceManager::identify_regular_file`],
    /// [`SourceManager::add_identified_virtual`]). If later loaded, the same
    /// [`FileId`] transitions to its loaded origin.
    Identified,
}

/// Where a buffer's text comes from.
enum Origin {
    /// Read from disk ([`SourceManager::load_file`]).
    Disk,
    /// Accepted from a module file's recorded text after matching only the
    /// on-disk file size ([`SourceManager::load_regular_file_expecting`]),
    /// without reading the disk file. `matches` caches the on-demand byte
    /// check, and `path_verified` confirms the buffer name resolves to `path`.
    ExpectedDisk {
        path: PathBuf,
        matches: OnceLock<bool>,
        path_verified: OnceLock<bool>,
        live_name: OnceLock<Option<Box<str>>>,
    },
    /// In memory ([`SourceManager::add_virtual`]).
    Virtual,
    /// In-memory fallback copy of a recorded module file whose on-disk file
    /// was missing or changed ([`SourceManager::add_recorded_copy`]).
    RecordedCopy,
    /// On disk at `path`, read on first use and checked against the
    /// recorded `hash`; `copy` is the fallback. `path_verified` caches the
    /// one-time path-identity check confirming that `work_dir().join(name)`
    /// resolves to the same on-disk file as `path`.
    Lazy {
        path: PathBuf,
        hash: u64,
        copy: Option<LazyCopy>,
        path_verified: OnceLock<bool>,
        live_name: OnceLock<Option<Box<str>>>,
    },
    /// A file on disk, its bytes the overlay's ([`SourceManager::set_overlay`]).
    Overlay,
}

impl fmt::Debug for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Origin::Disk => f.write_str("Disk"),
            Origin::ExpectedDisk { path, .. } => write!(f, "ExpectedDisk({})", path.display()),
            Origin::Virtual => f.write_str("Virtual"),
            Origin::RecordedCopy => f.write_str("RecordedCopy"),
            Origin::Lazy { path, .. } => write!(f, "Lazy({})", path.display()),
            Origin::Overlay => f.write_str("Overlay"),
        }
    }
}

#[derive(Debug)]
struct Body {
    text: Box<str>,
    /// Shared original bytes of this buffer: moved in directly for overlaid
    /// buffers (no copy) or populated lazily on the first
    /// [`SourceManager::shared_original_bytes`] call (never allocated on
    /// the default path).
    original: OnceLock<Arc<[u8]>>,
    report: LoadReport,
    outcome: LazyOutcome,
}

/// The loaded state of a [`FileEntry`]: populated at creation for loaded,
/// virtual, or lazy buffers, or populated once when an identify-only entry is
/// promoted by a later load.
#[derive(Debug)]
struct LoadedEntry {
    /// Raw value of the buffer's first location (always >= 1).
    start: u32,
    /// Length of the text, known before a lazy buffer is read.
    len: u32,
    origin: Origin,
    /// Name given on live load when it differs from `FileEntry::name` (set on
    /// promotion from an identify-only entry so an earlier skipped-group probe
    /// using an alternate spelling never perturbs `__FILE__`).
    name: Option<Box<str>>,
}

#[derive(Debug)]
struct FileEntry {
    name: Box<str>,
    /// Disk path (joined with `work_dir`) recorded for an identify-only entry
    /// so snapshot save/restore can re-identify it by `stat` without reading.
    identified_path: Option<PathBuf>,
    /// Present once the buffer has been loaded; `None` while identify-only
    /// (zero bytes read, zero location space consumed).
    loaded: OnceLock<LoadedEntry>,
    /// The text: set at creation, on promotion from identify-only, or on first
    /// use for a lazy buffer.
    body: OnceLock<Body>,
    /// Offsets of the first byte of every line; built on first use.
    lines: OnceLock<Box<[u32]>>,
    /// Sorted by `offset`.
    line_directives: RwLock<Vec<LineDirective>>,
}

impl FileEntry {
    fn is_loaded(&self) -> bool {
        self.loaded.get().is_some()
    }

    fn is_identified_only(&self) -> bool {
        self.loaded.get().is_none()
    }

    fn start(&self) -> u32 {
        self.loaded.get().map_or(0, |l| l.start)
    }

    fn len(&self) -> u32 {
        self.loaded.get().map_or(0, |l| l.len)
    }

    fn name(&self) -> &str {
        self.loaded.get().and_then(|l| l.name.as_deref()).unwrap_or(&self.name)
    }

    fn origin(&self) -> Option<&Origin> {
        self.loaded.get().map(|l| &l.origin)
    }

    /// Only module-file buffers can have an exporter-relative display
    /// name that is unsuitable for live includes in this invocation.
    fn recorded_live_name(&self) -> Option<&OnceLock<Option<Box<str>>>> {
        match self.origin()? {
            Origin::ExpectedDisk { live_name, .. }
            | Origin::Lazy { live_name, copy: Some(_), .. } => Some(live_name),
            _ => None,
        }
    }

    fn note_live_name(&self, path: &Path) {
        if let Some(live_name) = self.recorded_live_name() {
            live_name
                .get_or_init(|| path.to_str().filter(|name| *name != self.name()).map(Into::into));
        }
    }

    /// On-disk path used to index this entry in `by_path`, if any.
    fn disk_path(&self) -> Option<&Path> {
        match self.origin() {
            Some(Origin::Lazy { path, .. } | Origin::ExpectedDisk { path, .. }) => {
                Some(path.as_path())
            }
            Some(Origin::Disk) => Some(Path::new(self.name())),
            None => self.identified_path.as_deref(),
            Some(Origin::Virtual | Origin::RecordedCopy | Origin::Overlay) => None,
        }
    }

    /// True if this is a loaded buffer usable as a disk load (false for an
    /// identify-only entry or a lazy buffer whose file on disk changed).
    fn available_as_disk(&self, work_dir: &WorkDir) -> bool {
        match self.origin() {
            None => false,
            Some(Origin::ExpectedDisk { matches, .. }) => matches.get() != Some(&false),
            Some(Origin::Lazy { .. }) => {
                self.body_if_loaded(work_dir).is_some_and(|b| b.outcome == LazyOutcome::Disk)
            }
            Some(_) => true,
        }
    }

    /// True if this entry can be returned directly by `identify_regular_file`
    /// without reading any file (covers identify-only, eager, and unread or
    /// disk-matching lazy buffers).
    fn reusable_for_identify(&self) -> bool {
        match self.loaded.get() {
            None => true,
            Some(l) => match l.origin {
                Origin::Lazy { .. } => {
                    self.body.get().is_none_or(|b| b.outcome == LazyOutcome::Disk)
                }
                Origin::Disk
                | Origin::ExpectedDisk { .. }
                | Origin::Virtual
                | Origin::RecordedCopy
                | Origin::Overlay => true,
            },
        }
    }

    fn body_if_loaded(&self, work_dir: &WorkDir) -> Option<&Body> {
        let l = self.loaded.get()?;
        Some(self.body.get_or_init(|| match &l.origin {
            Origin::Lazy { path, hash, copy, .. } => {
                let disk = work_dir.join(path);
                let body = resolve_lazy(&disk, l.len, *hash, copy.as_ref());
                self.check_directives(body, l.len)
            }
            // Eager buffers set their body at creation or promotion.
            Origin::Disk
            | Origin::ExpectedDisk { .. }
            | Origin::Virtual
            | Origin::RecordedCopy
            | Origin::Overlay => Body {
                text: String::new().into_boxed_str(),
                original: OnceLock::new(),
                report: LoadReport::default(),
                outcome: LazyOutcome::Unavailable,
            },
        }))
    }

    /// The text, if it is what the file on disk holds. An unread lazy
    /// buffer whose file is gone or changed stays unread: asking here must
    /// not make it one of [`SourceManager::lazy_fallbacks`], which can
    /// fail a compile.
    fn text_on_disk(&self, work_dir: &WorkDir) -> Option<&str> {
        let l = self.loaded.get()?;
        if let Origin::Lazy { path, hash, .. } = &l.origin
            && self.body.get().is_none()
        {
            let body = resolve_lazy(&work_dir.join(path), l.len, *hash, None);
            let body = self.check_directives(body, l.len);
            if body.outcome != LazyOutcome::Disk {
                return None;
            }
            let _ = self.body.set(body);
        }
        self.body_if_loaded(work_dir).filter(|b| b.outcome == LazyOutcome::Disk).map(|b| &*b.text)
    }

    /// The `#line` directives of a lazy buffer that was just read hold
    /// the physical line of their offset, which a snapshot could not
    /// check before the text was there (spec/source.md "Snapshots"): a
    /// directive whose `phys_line` is not that line makes the buffer
    /// unavailable, as a changed file does, so no wrong presumed line is
    /// ever printed. The line starts computed for the check are kept.
    fn check_directives(&self, body: Body, len: u32) -> Body {
        let dirs = self.line_directives.read().unwrap_or_else(PoisonError::into_inner);
        if dirs.is_empty() || body.outcome == LazyOutcome::Unavailable {
            return body;
        }
        let starts = compute_line_starts(&body.text);
        let fits = dirs.iter().all(|d| {
            d.offset as usize <= body.text.len() && line_col_in(&starts, d.offset).0 == d.phys_line
        });
        if !fits {
            return unavailable(len);
        }
        let _ = self.lines.set(starts);
        body
    }

    fn text(&self, work_dir: &WorkDir) -> &str {
        self.body_if_loaded(work_dir).map_or("", |b| &b.text)
    }

    /// False for an identify-only entry or a lazy buffer whose recorded text
    /// could not be found.
    fn available(&self, work_dir: &WorkDir) -> bool {
        self.body_if_loaded(work_dir).is_some_and(|b| b.outcome != LazyOutcome::Unavailable)
    }

    fn line_starts(&self, work_dir: &WorkDir) -> &[u32] {
        static EMPTY_LINES: [u32; 1] = [0];
        // The text first: reading a lazy buffer may fill `lines` itself
        // (`check_directives`), which must not happen inside this init.
        let Some(body) = self.body_if_loaded(work_dir) else {
            return &EMPTY_LINES;
        };
        self.lines.get_or_init(|| compute_line_starts(&body.text))
    }

    fn load_report(&self, work_dir: &WorkDir) -> &LoadReport {
        static EMPTY_REPORT: LoadReport = LoadReport { replacements: Vec::new() };
        self.body_if_loaded(work_dir).map_or(&EMPTY_REPORT, |b| &b.report)
    }
}

/// Reads a lazy buffer: the file at `path` when its decoded text has
/// length `len` and content hash `hash`, else `copy` under the same
/// check, else `len` spaces marked unavailable (so offsets stay in
/// bounds while no line or column is reported).
fn resolve_lazy(path: &Path, len: u32, hash: u64, copy: Option<&LazyCopy>) -> Body {
    let matches = |t: &str| t.len() == len as usize && content_hash(t.as_bytes()) == hash;
    let disk = fs::File::open(path)
        .and_then(|mut f| f.metadata().and_then(|m| read_open_file(&mut f, &m)))
        .ok()
        .map(decode_utf8)
        .filter(|(t, _)| matches(t));
    if let Some((text, report)) = disk {
        return Body {
            text: text.into_boxed_str(),
            original: OnceLock::new(),
            report,
            outcome: LazyOutcome::Disk,
        };
    }
    if let Some(t) = copy.and_then(|c| c()).filter(|t| matches(t)) {
        return Body {
            text: t.into_boxed_str(),
            original: OnceLock::new(),
            report: LoadReport::default(),
            outcome: LazyOutcome::Copy,
        };
    }
    unavailable(len)
}

/// The text of a buffer whose recorded text could not be found: `len`
/// spaces, marked unavailable (offsets stay in bounds, no line or column
/// is reported).
fn unavailable(len: u32) -> Body {
    Body {
        text: " ".repeat(len as usize).into_boxed_str(),
        original: OnceLock::new(),
        report: LoadReport::default(),
        outcome: LazyOutcome::Unavailable,
    }
}

/// What [`SourceManager::add_lazy_file`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LazyFile {
    /// A lazy buffer was added.
    Added(FileId),
    /// The file is loaded already, as this buffer: compare its text.
    Loaded(FileId),
    /// The file is missing or not a regular file.
    Missing,
    /// The file's size is not the recorded length.
    Changed,
    /// File location space is used up.
    Exhausted,
}

/// One range of file location space: a buffer's own range (created with
/// the buffer) or one inclusion of it ([`SourceManager::add_inclusion`]).
/// Every range of a buffer spells the same text.
#[derive(Debug, Clone, Copy, Snap)]
struct FileRange {
    /// Raw value of the range's first location.
    start: u32,
    /// Length of the buffer's text (the range is `[start, start + len]`).
    len: u32,
    /// The buffer whose text the range spells.
    file: FileId,
    /// The `#include` that entered this inclusion; invalid for a buffer's
    /// own range.
    included_from: Loc,
    /// The captured source spellings of a module-file inclusion.
    spelling: Option<u32>,
    gcc_spelling: Option<u32>,
}

/// Whether a location is in a user or a system header (clang
/// `SrcMgr::CharacteristicKind`). Ordered: `User < System < ExternCSystem`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Snap)]
pub enum FileKind {
    /// An ordinary source file.
    #[default]
    User,
    /// A system header: found in a system directory, marked by
    /// `#pragma GCC system_header` or by line-marker flag 3. Warnings in it
    /// are suppressed unless `-Wsystem-headers`.
    System,
    /// An `extern "C"` system header (line-marker flags `3 4`).
    ExternCSystem,
}

impl FileKind {
    /// `System` or `ExternCSystem`.
    pub const fn is_system(self) -> bool {
        !matches!(self, FileKind::User)
    }
}

/// A builtin that uses the spelling of a physical source file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourcePathUse {
    /// The `__FILE__` macro.
    FileMacro,
    /// The `__FILE_NAME__` macro.
    FileNameMacro,
    /// The `__builtin_FILE()` expression.
    FileBuiltin,
    /// The `__builtin_FILE_NAME()` expression.
    FileNameBuiltin,
    /// The file field of `__builtin_source_location()`.
    SourceLocation,
}

impl SourcePathUse {
    /// The builtin whose result can change with the spelling.
    pub fn spelling(self) -> &'static str {
        match self {
            Self::FileMacro => "__FILE__",
            Self::FileNameMacro => "__FILE_NAME__",
            Self::FileBuiltin => "__builtin_FILE",
            Self::FileNameBuiltin => "__builtin_FILE_NAME",
            Self::SourceLocation => "__builtin_source_location",
        }
    }

    /// Whether the builtin reads only the last path component.
    pub fn basename(self) -> bool {
        matches!(self, Self::FileNameMacro | Self::FileNameBuiltin)
    }

    /// Whether the builtin honors the GCC source path style.
    pub fn uses_gcc_style(self) -> bool {
        !matches!(self, Self::FileMacro | Self::FileNameMacro)
    }
}

#[derive(Debug, Snap)]
struct Alloc {
    next_file: u64,
    next_macro: u64,
}

/// Lazily-built sorted indexes behind [`SourceManager::has_inclusion_or_embed_in`]
/// and [`SourceManager::has_cross_file_macro_in`] (transient; never
/// serialized). Each half has its own cursors and its own lock, and each
/// query brings only its own half up to date: ordinary compiles ask for
/// inclusions, only the declaration extents ask for cross-file macros.
#[derive(Debug, Default)]
struct RangeBoundaryIndex {
    inclusions: RwLock<InclusionIndex>,
    cross_macros: RwLock<CrossMacroIndex>,
}

impl RangeBoundaryIndex {
    /// How many expansion entries the cross-file macro half covers: 0 until
    /// a query asks for it. Shown by the manager's `Debug` text, where the
    /// tests check that ordinary compiles never fill that half.
    fn cross_macros_scanned(&self) -> u32 {
        self.cross_macros.read().unwrap_or_else(PoisonError::into_inner).expansions_scanned
    }
}

/// The `#include`/`#embed` half of [`RangeBoundaryIndex`].
#[derive(Debug, Default)]
struct InclusionIndex {
    /// How many entries of [`SourceManager::ranges`] `sites` covers.
    ranges_scanned: u32,
    /// How many entries of [`SourceManager::expansions`] were tested for
    /// [`ExpansionKind::Embed`].
    expansions_scanned: u32,
    /// Sorted raw file `Loc`s of `#include`/`#include_next`/`#import`
    /// (`included_from`) and `#embed` (`ExpansionKind::Embed` expansion start).
    sites: Vec<u32>,
}

/// The cross-file macro half of [`RangeBoundaryIndex`].
#[derive(Debug, Default)]
struct CrossMacroIndex {
    /// How many entries of [`SourceManager::expansions`] the lists cover.
    expansions_scanned: u32,
    /// How many entries of [`SourceManager::macro_names`] belong to those.
    macro_names_scanned: u32,
    /// Sorted raw file `Loc`s of cross-file macro invocation starts (`lo`).
    starts: Vec<u32>,
    /// Sorted raw file `Loc`s of cross-file macro invocation ends (`hi`).
    ends: Vec<u32>,
}

/// Owns every buffer of a translation unit and maps [`Loc`]s back to
/// buffers, lines, columns, spellings and expansions.
///
/// The manager is append-only and every method takes `&self`: the lexer,
/// the preprocessor (which keeps loading files and creating expansion
/// entries while lexers are live) and the diagnostics engine all share one
/// `&SourceManager`. Text returned by [`text`](Self::text) never moves.
/// The type is `Send + Sync`; appends are serialized by an internal mutex
/// and reads are lock-free (except presumed-location lookup, which takes a
/// read lock).
///
/// Methods taking a [`FileId`] panic if the id was not created by this
/// manager; methods taking a [`Loc`] treat unknown locations as invalid.
pub struct SourceManager {
    files: AppendVec<FileEntry>,
    /// Every file location range, in allocation (and so `start`) order.
    ranges: AppendVec<FileRange>,
    expansions: AppendVec<Entry>,
    /// `(base, name)` of every [`ExpansionKind::Macro`] entry, in creation
    /// (and so base) order.
    macro_names: AppendVec<(Loc, Span)>,
    presumed_names: AppendVec<Box<str>>,
    /// File-kind marks `(raw file location, kind)`, sorted by location:
    /// a mark sets the kind from its location to the end of its range or
    /// the next mark in the range ([`set_file_kind`](Self::set_file_kind)).
    kinds: RwLock<Vec<(u32, FileKind)>>,
    /// Canonical paths and known aliases of loaded and identified files.
    by_path: Mutex<FileIndex>,
    alloc: Mutex<Alloc>,
    /// Index of the range found by the last lookup (clang's
    /// `LastFileIDLookup`): a hint only, checked before use.
    last_file: AtomicU32,
    /// The `last_file` before the latest change of `last_file`.
    prev_file: AtomicU32,
    /// Index of the expansion entry found by the last lookup.
    last_expansion: AtomicU32,
    /// Include-guarded files and the `#include` spelling suggested for
    /// each, set by the preprocessor.
    guarded: Mutex<FxHashMap<FileId, Box<str>>>,
    /// `-ffile-prefix-map=` / `-fmacro-prefix-map=` entries `(old, new)`,
    /// in clang's lookup order ([`Self::set_macro_prefix_map`]).
    macro_prefix_map: OnceLock<PrefixMap>,
    /// `-fkiln-source-path-style=` ([`Self::set_source_path_style`]).
    source_path_style: OnceLock<SourcePathStyle>,
    /// GCC 16.1's spelling of each included file, recorded by the
    /// preprocessor under [`SourcePathStyle::Gcc`]
    /// ([`Self::set_gcc_file_name`]).
    gcc_names: Mutex<FxHashMap<FileId, Box<str>>>,
    /// The working directory relative paths open against
    /// ([`Self::set_work_dir`]).
    work_dir: OnceLock<WorkDir>,
    /// The files of the run that differ from the disk
    /// ([`Self::set_overlay`]); never an empty overlay.
    overlay: OnceLock<Arc<Overlay>>,
    /// The directories the overlay's resolution `stat`ed (the run's).
    overlay_dirs: Mutex<DirCache>,
    /// The overlay's entries whose loader failed when this run read them.
    overlay_failures: LoadFailures,
    /// Lazily-built sorted index for O(log N) interior inclusion / `#embed` /
    /// cross-file macro checks ([`Self::has_inclusion_or_embed_in`],
    /// [`Self::has_cross_file_macro_in`]).
    range_boundaries: RangeBoundaryIndex,
    /// Directly empty macro invocations allocate no expansion location.
    /// The preprocessor records these when it keeps a preprocessing record.
    empty_macros: RwLock<Vec<Span>>,
    /// Outermost invocation starts for macros that produced parser tokens.
    macro_output: RwLock<crate::fx::FxHashSet<Loc>>,
    /// Actual source path observations used while validating header units.
    source_path_uses: Mutex<FxHashMap<FileId, u8>>,
    /// The first file location after the prefix of a restored snapshot.
    restored_file_end: u32,
    /// Sorted raw base [`Loc`]s (`FileRange::start` or expansion `Entry::base`)
    /// recreated from a partial location table (a BMI declaration image or
    /// preprocessor-state record, [`crate::image_locs::Locs::build_rooted`]).
    /// Empty when none were loaded (zero allocation).
    partial_bases: RwLock<Vec<u32>>,
    /// Sorted file locations where a `_Pragma` ran or a `__COUNTER__` was
    /// expanded (written there, or taken in by an invocation or argument
    /// written there). [`Self::editable_range`] and
    /// [`Self::editable_file_range`] refuse any non-empty file range holding
    /// one. Empty when none ran (zero allocation).
    volatile_locs: RwLock<Vec<Loc>>,
    /// This run's main file, command line buffers and `#include`
    /// directives, told by the preprocessor
    /// ([`Self::inclusion_chain`]; transient, never serialized).
    unit_entry: RwLock<inclusions::UnitEntry>,
}

/// How the source-location builtins (`__builtin_FILE()`,
/// `__builtin_FILE_NAME()`, `std::source_location::current()`) and
/// `std::meta::source_location_of` spell a file
/// ([`SourceManager::presumed_file_name`]; `-fkiln-source-path-style=`,
/// spec/driver.md). `__FILE__` keeps clang's spelling under both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Snap)]
pub enum SourcePathStyle {
    /// clang's: the presumed name as written (`SourceLocExpr::EvaluateInContext`).
    #[default]
    Clang,
    /// GCC 16.1's: an included file named as GCC's search built its
    /// path, canonicalized when found through a system directory.
    Gcc,
}

/// `(old, new)` prefix pairs of a `-f*-prefix-map=` option.
type PrefixMap = Box<[(Box<str>, Box<str>)]>;

/// The contents of the open file `file`, whose metadata is `meta`: a
/// regular file is read up to its size at `fstat` time (usually one
/// `read`; clang's `MemoryBuffer::getOpenFile` reads that many bytes too),
/// anything else to its end.
///
/// # Errors
/// The read failed.
pub fn read_open_file(file: &mut fs::File, meta: &fs::Metadata) -> io::Result<Vec<u8>> {
    if !meta.is_file() {
        let mut bytes = Vec::new();
        io::Read::read_to_end(file, &mut bytes)?;
        return Ok(bytes);
    }
    let len = usize::try_from(meta.len()).map_err(|_| io::ErrorKind::OutOfMemory)?;
    let mut bytes = vec![0; len];
    let mut n = 0;
    while n < len {
        match io::Read::read(file, &mut bytes[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    bytes.truncate(n);
    Ok(bytes)
}

/// [`read_open_file`] into a shared [`Arc<[u8]>`] in one allocation for a
/// regular file whose size does not shrink during the read (no copy of the
/// bytes into a second buffer).
///
/// # Errors
/// The read failed.
pub fn read_open_file_shared(file: &mut fs::File, meta: &fs::Metadata) -> io::Result<Arc<[u8]>> {
    if !meta.is_file() {
        return read_open_file(file, meta).map(Arc::from);
    }
    let len = usize::try_from(meta.len()).map_err(|_| io::ErrorKind::OutOfMemory)?;
    let mut arc: Arc<[u8]> = std::iter::repeat_n(0u8, len).collect();
    let Some(buf) = Arc::get_mut(&mut arc) else {
        return read_open_file(file, meta).map(Arc::from);
    };
    let mut n = 0;
    while n < len {
        match io::Read::read(file, &mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    if n == len { Ok(arc) } else { Ok(Arc::from(&arc[..n])) }
}

/// A canonical file path, filesystem alias, or overlay key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum FileKey {
    /// Device and inode number.
    #[cfg_attr(not(unix), allow(dead_code))]
    Unique(u64, u64),
    /// The canonical path.
    Canonical(Arc<Path>),
    /// A file or directory an [`Overlay`] creates: the key of its deepest
    /// ancestor directory on disk (the anchor) and the components below
    /// it (spec/source.md "Overlay").
    Created(Box<FileKey>, PathBuf),
}

/// Load-time physical or overlay identity of a loaded buffer in
/// [`SourceManager`] (captured when the file was opened, never derived by
/// lexically collapsing `..` across symlinks).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LoadedFileKey {
    /// Device and inode number of a regular file on disk (Unix).
    Disk(u64, u64),
    /// Canonical filesystem path (non-Unix).
    Canonical(PathBuf),
    /// Overlay-created file anchored at its symlink-resolved ancestor directory.
    OverlayCreated(String),
}

impl FileKey {
    /// The key of the path `rel` below the existing directory `anchor`.
    pub(crate) fn created<S: AsRef<Path>>(anchor: &FileKey, rel: &[S]) -> FileKey {
        FileKey::Created(Box::new(anchor.clone()), rel.iter().map(AsRef::as_ref).collect())
    }

    /// A created directory identity for header search. This representation
    /// keeps the anchor and relative path distinct from disk paths.
    pub(crate) fn identity(&self) -> String {
        format!("{self:?}")
    }

    pub(crate) fn to_loaded_key(&self) -> LoadedFileKey {
        match self {
            FileKey::Unique(dev, ino) => LoadedFileKey::Disk(*dev, *ino),
            FileKey::Canonical(p) => LoadedFileKey::Canonical(p.to_path_buf()),
            FileKey::Created(_, _) => LoadedFileKey::OverlayCreated(self.identity()),
        }
    }
}

/// The key for a canonical path. Directory callers verify the file type
/// before resolving this key.
pub(crate) fn canonical_key(path: &Path) -> io::Result<FileKey> {
    fs::canonicalize(path).map(|p| FileKey::Canonical(p.into()))
}

/// Device and inode for a regular file with another hard link on Unix.
/// A directory's link count does not identify a hard-linked alias.
pub fn hard_link_identity(meta: &fs::Metadata) -> Option<(u64, u64)> {
    spelling_inode(meta).filter(|_| has_hard_links(meta))
}

#[cfg(unix)]
pub(crate) fn has_hard_links(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.is_file() && meta.nlink() > 1
}

#[cfg(not(unix))]
pub(crate) fn has_hard_links(_meta: &fs::Metadata) -> bool {
    false
}

// A metadata hint to invalidate a cached spelling. It never aliases
// one path with another.
#[cfg(unix)]
#[allow(clippy::unnecessary_wraps)] // the non-Unix twin has no inode hint
fn spelling_inode(meta: &fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let ino = meta.ino();
    #[cfg(test)]
    let ino = test_inode(ino);
    Some((meta.dev(), ino))
}

#[cfg(not(unix))]
fn spelling_inode(_meta: &fs::Metadata) -> Option<(u64, u64)> {
    None
}

#[cfg(all(unix, test))]
thread_local! {
    static INODE_PROBE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

#[cfg(all(unix, test))]
fn test_inode(ino: u64) -> u64 {
    INODE_PROBE.with(|probe| {
        probe.get().map_or(ino, |offset| {
            probe.set(Some(offset + 1));
            ino ^ (1 << 63 | offset)
        })
    })
}

/// A canonical path has priority over an observed hard-link alias.
pub(crate) struct FileIdentity {
    pub(crate) primary: FileKey,
    alias: Option<FileKey>,
}

impl FileIdentity {
    fn single(primary: FileKey) -> Self {
        Self { primary, alias: None }
    }

    pub(crate) fn on_disk(path: &Path, meta: &fs::Metadata) -> io::Result<Self> {
        Self::with_canonical(canonical_key(path), hard_link_identity(meta))
    }

    fn with_canonical(primary: io::Result<FileKey>, inode: Option<(u64, u64)>) -> io::Result<Self> {
        let alias = inode.map(|(dev, ino)| FileKey::Unique(dev, ino));
        match primary {
            Ok(primary) => Ok(Self { primary, alias }),
            Err(e) => alias.map(Self::single).ok_or(e),
        }
    }
}

/// Keys for file groups. A conflicting inode is no longer a usable alias.
#[derive(Clone, Debug)]
pub(crate) struct AliasIndex<T> {
    keys: HashMap<FileKey, Option<T>>,
    canonicals: CanonicalPathAliases,
}

impl<T> Default for AliasIndex<T> {
    fn default() -> Self {
        Self { keys: HashMap::new(), canonicals: CanonicalPathAliases::default() }
    }
}

impl<T: Clone + Eq> AliasIndex<T> {
    pub(crate) fn get(&self, identity: &FileIdentity) -> Option<&T> {
        self.keys
            .get(&identity.primary)
            .and_then(Option::as_ref)
            .or_else(|| {
                let FileKey::Canonical(path) = &identity.primary else { return None };
                let prior = self.canonicals.get(path)?;
                self.keys.get(&FileKey::Canonical(Arc::clone(prior)))?.as_ref()
            })
            .or_else(|| self.keys.get(identity.alias.as_ref()?).and_then(Option::as_ref))
    }

    fn record_key(&mut self, key: &FileKey, group: &T) {
        use std::collections::hash_map::Entry;
        match self.keys.entry(key.clone()) {
            Entry::Vacant(slot) => {
                if let FileKey::Canonical(path) = key {
                    self.canonicals.insert(Arc::clone(path));
                }
                slot.insert(Some(group.clone()));
            }
            Entry::Occupied(mut slot) => {
                if slot.get().as_ref().is_some_and(|old| old != group) {
                    slot.insert(None);
                }
            }
        }
    }

    pub(crate) fn record(&mut self, identity: &FileIdentity, group: &T) {
        self.record_key(&identity.primary, group);
        if let Some(alias) = &identity.alias {
            self.record_key(alias, group);
        }
    }

    fn compatible(&self, first: &FileIdentity, second: &FileIdentity) -> bool {
        matches!(
            (&first.primary, &second.primary),
            (FileKey::Canonical(a), FileKey::Canonical(b)) if canonical_paths_equal(a, b)
        ) || first.alias.as_ref().is_some_and(|key| {
            second.alias.as_ref() == Some(key) && self.keys.get(key) != Some(&None)
        })
    }
}

/// Canonical names cached for absolute spellings with unchanged metadata.
#[derive(Default)]
struct CanonicalFiles {
    files: HashMap<std::ffi::OsString, CanonicalSpelling>,
}

struct CanonicalSpelling {
    inode: (u64, u64),
    path: Arc<Path>,
}

impl CanonicalFiles {
    fn key(
        &mut self,
        path: &Path,
        inode: Option<(u64, u64)>,
        opened: Option<&fs::File>,
    ) -> io::Result<FileKey> {
        let Some(inode) = inode.filter(|_| path.is_absolute()) else {
            // A process-relative path resolves against the current
            // working directory on each operation.
            return canonical_open_path(path, opened).map(|path| FileKey::Canonical(path.into()));
        };
        if let Some(cached) = self.files.get(path.as_os_str()).filter(|f| f.inode == inode) {
            return Ok(FileKey::Canonical(Arc::clone(&cached.path)));
        }
        let canonical: Arc<Path> = canonical_open_path(path, opened)?.into();
        self.files.insert(
            path.as_os_str().to_owned(),
            CanonicalSpelling { inode, path: Arc::clone(&canonical) },
        );
        Ok(FileKey::Canonical(canonical))
    }
}

/// The held regular file's current resolved path on Linux. This costs
/// one readlink per new spelling and does not reuse a previous parent
/// target after a directory symlink is retargeted.
fn canonical_open_path(path: &Path, opened: Option<&fs::File>) -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd as _;
        if let Some(file) = opened
            && let Ok(name) = fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
            && name.is_absolute()
            && !name.as_os_str().as_encoded_bytes().ends_with(b" (deleted)")
        {
            return Ok(name);
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = opened;
    fs::canonicalize(path)
}

#[derive(Default)]
struct FileIndex {
    aliases: AliasIndex<usize>,
    /// Every alias in a group sees the same current `FileId`, including after
    /// an outdated lazy buffer is replaced by a new disk buffer.
    groups: Vec<FileId>,
    /// When a group needs a new live buffer, older locations still name
    /// their own buffer. This maps new IDs to their group's original ID.
    previous_buffers: HashMap<FileId, FileId>,
    canonical: CanonicalFiles,
    /// A file may gain its first hard link after it was loaded. A name
    /// observed with one link is only a candidate for a fresh check.
    single_link_paths: HashMap<(u64, u64), Arc<Path>>,
}

impl FileIndex {
    fn disk_identity(
        &mut self,
        path: &Path,
        meta: &fs::Metadata,
        opened: Option<&fs::File>,
    ) -> io::Result<FileIdentity> {
        let inode = spelling_inode(meta);
        let alias = inode.filter(|_| has_hard_links(meta));
        let opened = opened.filter(|_| meta.is_file());
        let identity =
            FileIdentity::with_canonical(self.canonical.key(path, inode, opened), alias)?;
        if let Some(FileKey::Unique(dev, ino)) = identity.alias {
            self.register_new_hard_link(&identity, (dev, ino));
        } else if meta.is_file()
            && let FileKey::Canonical(path) = &identity.primary
            && let Some(inode) = inode
        {
            self.single_link_paths.entry(inode).or_insert_with(|| Arc::clone(path));
        }
        Ok(identity)
    }

    fn register_new_hard_link(&mut self, identity: &FileIdentity, inode: (u64, u64)) {
        let Some(prior) = self.single_link_paths.get(&inode) else { return };
        if self.aliases.get(identity).is_some()
            || self.aliases.keys.get(&FileKey::Unique(inode.0, inode.1)) == Some(&None)
        {
            return;
        }
        let original = FileIdentity::single(FileKey::Canonical(Arc::clone(prior)));
        let Some(&group) = self.aliases.get(&original) else { return };
        if fs::metadata(prior).ok().and_then(|m| hard_link_identity(&m)) == Some(inode) {
            self.aliases.record(identity, &group);
        }
    }

    fn get(&mut self, identity: &FileIdentity) -> Option<FileId> {
        let group = *self.aliases.get(identity)?;
        self.aliases.record(identity, &group);
        Some(self.groups[group])
    }

    fn insert(&mut self, identity: &FileIdentity, id: FileId) {
        let group = self.aliases.get(identity).copied().unwrap_or_else(|| {
            let group = self.groups.len();
            self.groups.push(id);
            group
        });
        let previous = std::mem::replace(&mut self.groups[group], id);
        if previous != id {
            let first = self.previous_buffers.get(&previous).copied().unwrap_or(previous);
            self.previous_buffers.insert(id, first);
        }
        self.aliases.record(identity, &group);
    }
}

/// The error of a file whose overlay loader failed (noted in
/// [`SourceManager::overlay_failures`]).
fn load_failed() -> io::Error {
    io::Error::other("the overlay's loader for this file failed")
}

fn is_a_directory() -> io::Error {
    io::Error::new(io::ErrorKind::IsADirectory, "is a directory")
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Default for SourceManager {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for SourceManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceManager")
            .field("files", &self.files.len())
            .field("expansions", &self.expansions.len())
            .field("cross_macros_scanned", &self.range_boundaries.cross_macros_scanned())
            .finish_non_exhaustive()
    }
}

impl SourceManager {
    /// Creates an empty manager.
    pub fn new() -> Self {
        Self {
            files: AppendVec::new(),
            ranges: AppendVec::new(),
            expansions: AppendVec::new(),
            macro_names: AppendVec::new(),
            presumed_names: AppendVec::new(),
            kinds: RwLock::new(Vec::new()),
            by_path: Mutex::new(FileIndex::default()),
            alloc: Mutex::new(Alloc { next_file: 1, next_macro: u64::from(MACRO_BIT) }),
            last_file: AtomicU32::new(0),
            prev_file: AtomicU32::new(0),
            last_expansion: AtomicU32::new(0),
            guarded: Mutex::new(FxHashMap::default()),
            macro_prefix_map: OnceLock::new(),
            source_path_style: OnceLock::new(),
            gcc_names: Mutex::new(FxHashMap::default()),
            work_dir: OnceLock::new(),
            overlay: OnceLock::new(),
            overlay_dirs: Mutex::new(DirCache::default()),
            overlay_failures: LoadFailures::default(),
            range_boundaries: RangeBoundaryIndex::default(),
            empty_macros: RwLock::new(Vec::new()),
            macro_output: RwLock::default(),
            source_path_uses: Mutex::default(),
            restored_file_end: 0,
            partial_bases: RwLock::new(Vec::new()),
            volatile_locs: RwLock::new(Vec::new()),
            unit_entry: RwLock::default(),
        }
    }

    /// Sets the working directory every relative path this manager opens
    /// resolves against (default [`WorkDir::process`]); only the first
    /// call has an effect. A buffer is still named by the path as given.
    ///
    /// When the first call installs a fixed directory on a manager that
    /// already holds any relative on-disk or identify-only path (e.g. a
    /// restored snapshot), `by_path` is rebuilt against the new `work_dir`;
    /// otherwise (`WorkDir::process()` or no relative paths) the rebuild is
    /// skipped.
    pub fn set_work_dir(&self, dir: WorkDir) {
        let has_fixed_dir = dir.dir().is_some();
        if self.work_dir.set(dir).is_ok() && has_fixed_dir && self.has_relative_disk_path() {
            self.rebuild_by_path();
        }
    }

    /// True if any existing file entry has a non-empty relative disk path
    /// whose resolved location changes under a fixed [`WorkDir`].
    fn has_relative_disk_path(&self) -> bool {
        (0..self.files.len()).any(|i| {
            self.files
                .get(i)
                .and_then(FileEntry::disk_path)
                .is_some_and(|p| p.is_relative() && !p.as_os_str().is_empty())
        })
    }

    /// Sets the run's [`Overlay`] (spec/source.md "Overlay"): from then on
    /// a load of a file the overlay replaces (by identity, through any
    /// path) takes the overlay's bytes instead of reading the file, as if
    /// the file held them ([`FileOrigin::Overlay`]); a file it creates
    /// loads from its bytes as well, and a file it removes is not found.
    /// Everything else (identity, the buffer's name, decoding, the load
    /// report) is as for a file on disk. Call it before any load; only
    /// the first call has an effect, and an empty overlay is none.
    pub fn set_overlay(&self, overlay: Arc<Overlay>) {
        if !overlay.is_empty() {
            let _ = self.overlay.set(overlay);
        }
    }

    /// The overlay in effect ([`Self::set_overlay`]), `None` without one
    /// (or with an empty one).
    pub fn overlay(&self) -> Option<&Arc<Overlay>> {
        self.overlay.get()
    }

    /// The overlay's entries whose [`Loader`](crate::Loader) failed when
    /// this run read them (such a file is not found in the run): a handle
    /// that header search's `kiln_pp::OverlayFs` notes into as well.
    pub fn overlay_failures(&self) -> &LoadFailures {
        &self.overlay_failures
    }

    /// What the overlay holds for the file on disk identified by `key`.
    fn overlaid(&self, identity: &FileIdentity) -> Option<Held<'_>> {
        self.overlay.get().and_then(|o| o.lookup(identity))
    }

    /// [`Overlay::absent_path`] of `disk`, with this run's directory cache.
    fn absent<'o>(&self, o: &'o Overlay, disk: &Path) -> Resolved<'o> {
        o.absent_path(disk, &mut lock(&self.overlay_dirs))
    }

    /// Whether `path` (joined to the working directory) names a regular
    /// file, the overlay's view when there is one: a file it creates is
    /// one, a file it removes is not. A `stat`.
    pub fn is_regular_file(&self, path: &Path) -> bool {
        let disk = self.work_dir().join(path);
        match self.overlay.get() {
            None => disk.is_file(),
            Some(o) => match o.resolve(&disk, &mut lock(&self.overlay_dirs)) {
                Resolved::Disk { meta, .. } => meta.is_file(),
                Resolved::Created { .. } => true,
                Resolved::CreatedDir(_) | Resolved::Missing => false,
            },
        }
    }

    /// The working directory in effect ([`Self::set_work_dir`]).
    pub fn work_dir(&self) -> &WorkDir {
        static PROCESS: WorkDir = WorkDir::process();
        self.work_dir.get().unwrap_or(&PROCESS)
    }

    /// Sets the `-fmacro-prefix-map=` (and `-ffile-prefix-map=`) entries
    /// `(old, new)` that [`Self::remap_macro_path`] applies; only the first
    /// call has an effect. Kept, as clang's `LangOptions::MacroPrefixMap`,
    /// in descending order of `old`, so a longer prefix is tried before a
    /// shorter one it extends.
    pub fn set_macro_prefix_map(&self, entries: &[(String, String)]) {
        let mut v: Vec<(Box<str>, Box<str>)> =
            entries.iter().map(|(o, n)| (o.as_str().into(), n.as_str().into())).collect();
        v.sort_by(|a, b| b.0.cmp(&a.0));
        let _ = self.macro_prefix_map.set(v.into_boxed_slice());
    }

    /// `path` as `__FILE__`, `__builtin_FILE()` and `std::source_location`
    /// spell it: with the prefix of the first matching
    /// `-fmacro-prefix-map=` entry replaced (clang
    /// `Preprocessor::processPathForFileMacro`; a plain string prefix, as
    /// `llvm::sys::path::replace_path_prefix`).
    pub fn remap_macro_path(&self, path: &str) -> String {
        if let Some(map) = self.macro_prefix_map.get() {
            for (old, new) in map {
                if let Some(rest) = path.strip_prefix(&**old) {
                    return format!("{new}{rest}");
                }
            }
        }
        path.to_owned()
    }

    /// Sets the [`SourcePathStyle`] [`Self::presumed_file_name`] follows
    /// (default [`SourcePathStyle::Clang`]); only the first call has an
    /// effect.
    pub fn set_source_path_style(&self, style: SourcePathStyle) {
        let _ = self.source_path_style.set(style);
    }

    /// The [`SourcePathStyle`] in effect.
    pub fn source_path_style(&self) -> SourcePathStyle {
        self.source_path_style.get().copied().unwrap_or_default()
    }

    /// Records GCC 16.1's spelling of the included `file` (spec/reflection.md
    /// §3.9): `path`, the name GCC's header search built (libcpp
    /// `append_file_to_dir`: the directory as given, a `/` unless it ends
    /// in one, the header name), and, when `system_dir` (the directory
    /// it was found in is a system one: libcpp `dir->sysp`), its
    /// `realpath` instead when that is shorter (libcpp
    /// `maybe_shorter_path`, `-fcanonical-system-headers`, on by default).
    /// Only the first spelling of a file is kept, as its
    /// [`file_name`](Self::file_name) is.
    pub fn set_gcc_file_name(&self, file: FileId, path: &str, system_dir: bool) {
        let mut names = lock(&self.gcc_names);
        if names.contains_key(&file) {
            return;
        }
        let real = system_dir
            .then(|| self.work_dir().canonicalize(Path::new(path)).ok())
            .flatten()
            .and_then(|p| p.to_str().map(str::to_owned))
            .filter(|p| p.len() < path.len());
        names.insert(file, real.map_or_else(|| path.into(), String::into_boxed_str));
    }

    /// The spelling [`Self::set_gcc_file_name`] recorded for `file`, else
    /// its [`file_name`](Self::file_name) (the main file, a buffer the
    /// preprocessor did not include).
    pub fn gcc_file_name(&self, file: FileId) -> String {
        match lock(&self.gcc_names).get(&file) {
            Some(n) => n.to_string(),
            None => self.file_name(file).to_owned(),
        }
    }

    /// The file name of `p` (at `loc`) under the current source path
    /// style, before [`Self::remap_macro_path`]:
    ///
    /// - [`SourcePathStyle::Clang`]: `p.file_name` as supplied.
    /// - [`SourcePathStyle::Gcc`]: as GCC 16.1 spells it (spec/reflection.md
    ///   §3.9): a buffer reached through `#include` by its
    ///   [`gcc_file_name`](Self::gcc_file_name) (`-I //p/inc/./` gives
    ///   `//p/inc/./x.h`, `-I inc//` gives `inc//x.h`, `-isystem //p/inc`
    ///   gives `/p/inc/x.h`). The main file and a `#line` name are kept as
    ///   written.
    pub fn presumed_file_name(&self, p: &PresumedLoc<'_>, loc: Loc) -> String {
        self.file_name_in_style(p, loc, false)
    }

    /// The name returned by source-location builtins. Pass the position
    /// from [`Self::builtin_presumed_line_col`].
    pub fn builtin_presumed_file_name(&self, p: &PresumedLoc<'_>, loc: Loc) -> String {
        self.file_name_in_style(p, loc, true)
    }

    fn file_name_in_style(&self, p: &PresumedLoc<'_>, loc: Loc, recorded: bool) -> String {
        if self.source_path_style() == SourcePathStyle::Gcc
            && let Some((range, _)) = self.find_range(self.expansion_loc(loc))
            && p.file_name == self.range_file_name(range, recorded)
        {
            if recorded
                && let Some(name) = range.gcc_spelling.and_then(|id| self.presumed_names.get(id))
            {
                return name.to_string();
            }
            if range.included_from.is_valid() {
                return self.gcc_file_name(p.file);
            }
        }
        p.file_name.to_owned()
    }

    // ----- buffers -------------------------------------------------------

    /// Loads the file at `path`.
    ///
    /// The canonical path identifies a buffer. On Unix the opened file's
    /// device and inode can also identify a hard-link alias. A subsequent
    /// load of the file (including through a symlink or a `..` spelling)
    /// returns the existing buffer. A fresh load reads from the same
    /// descriptor it opened (spec/source.md "`SourceManager` API").
    /// The buffer's [`file_name`](Self::file_name) is `path` as given on
    /// first load. Invalid UTF-8 is replaced with U+FFFD and recorded in
    /// the [`load_report`](Self::load_report).
    pub fn load_file(&self, path: &Path) -> Result<FileId, LoadError> {
        self.load(path, false)
    }

    /// [`load_file`](Self::load_file) for a header: only a regular file
    /// loads; anything else that exists (a directory, a device) is an
    /// [`io::ErrorKind::InvalidInput`] error.
    pub fn load_regular_file(&self, path: &Path) -> Result<FileId, LoadError> {
        self.load(path, true)
    }

    /// Identifies the regular file at `path` by canonical path and
    /// metadata without opening, reading, or UTF-8-decoding it,
    /// and without consuming file location space (WP-3862, WP-3865).
    ///
    /// If the file already has a [`FileId`] (loaded, lazy, or previously
    /// identified), returns that same id. Otherwise allocates an
    /// identify-only entry ([`FileOrigin::Identified`]); a later
    /// [`load_file`](Self::load_file) / [`load_regular_file`](Self::load_regular_file)
    /// / [`add_lazy_file`](Self::add_lazy_file) of the same file promotes that
    /// exact [`FileId`] in place. Overlay entries are resolved without
    /// invoking lazy overlay loaders.
    ///
    /// # Errors
    /// The path does not exist, cannot be `stat`ed, is a directory, or is not
    /// a regular file.
    pub fn identify_regular_file(&self, path: &Path) -> io::Result<FileId> {
        let disk = self.work_dir().join(path);
        self.identify_from(path, &disk)
    }

    fn identify_from(&self, path: &Path, disk: &Path) -> io::Result<FileId> {
        let meta = match fs::metadata(disk) {
            Ok(m) => m,
            Err(e) => {
                return match self.overlay.get() {
                    Some(o) => self.identify_absent(o, path, disk, e),
                    None => Err(e),
                };
            }
        };
        if meta.is_dir() {
            return Err(is_a_directory());
        }
        if !meta.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file"));
        }
        let mut by_path = lock(&self.by_path);
        let identity = by_path.disk_identity(disk, &meta, None)?;
        if matches!(self.overlaid(&identity), Some(Held::Removed)) {
            return Err(overlay::not_found());
        }
        if let Some(id) = by_path.get(&identity)
            && self.file(id).reusable_for_identify()
        {
            return Ok(id);
        }
        let id = self.push_identified(path.to_string_lossy().into(), Some(disk.to_owned()));
        by_path.insert(&identity, id);
        Ok(id)
    }

    fn identify_absent(
        &self,
        o: &Overlay,
        path: &Path,
        disk: &Path,
        error: io::Error,
    ) -> io::Result<FileId> {
        let key = match self.absent(o, disk) {
            Resolved::Created { key, .. } => key.0,
            Resolved::CreatedDir(_) => return Err(is_a_directory()),
            Resolved::Disk { redirected: Some(at), .. } => {
                return self.identify_from(path, &at);
            }
            Resolved::Disk { redirected: None, .. } | Resolved::Missing => {
                return Err(error);
            }
        };
        let mut by_path = lock(&self.by_path);
        let identity = FileIdentity::single(key);
        if let Some(id) = by_path.get(&identity) {
            return Ok(id);
        }
        let id = self.push_identified(path.to_string_lossy().into(), None);
        by_path.insert(&identity, id);
        Ok(id)
    }

    /// Returns the existing [`FileId`] of the regular file at `path` if it is
    /// already known to this source manager (loaded, lazy, or identified),
    /// without opening, reading, or allocating any new entry or location space
    /// (WP-5271).
    pub fn lookup_regular_file_id(&self, path: &Path) -> Option<FileId> {
        let disk = self.work_dir().join(path);
        self.lookup_from(&disk)
    }

    fn lookup_from(&self, disk: &Path) -> Option<FileId> {
        let Ok(meta) = fs::metadata(disk) else {
            let o = self.overlay.get()?;
            return match self.absent(o, disk) {
                Resolved::Created { key, .. } => {
                    let mut by_path = lock(&self.by_path);
                    by_path.get(&FileIdentity::single(key.0))
                }
                Resolved::Disk { redirected: Some(at), .. } => self.lookup_from(&at),
                Resolved::CreatedDir(_)
                | Resolved::Disk { redirected: None, .. }
                | Resolved::Missing => None,
            };
        };
        if !meta.is_file() {
            return None;
        }
        let mut by_path = lock(&self.by_path);
        let identity = by_path.disk_identity(disk, &meta, None).ok()?;
        if matches!(self.overlaid(&identity), Some(Held::Removed)) {
            return None;
        }
        by_path.get(&identity).filter(|&id| self.file(id).reusable_for_identify())
    }

    /// [`load_regular_file`](Self::load_regular_file) when the caller
    /// already holds the file's expected text (a module file's copy of it,
    /// spec/modules.md §11.3): when the file is not loaded yet and its size
    /// is `text`'s length, `text` becomes its buffer without reading the
    /// file. Returns the id, and `text` back when it was not used (the
    /// file was loaded before, or its size differs and it was read).
    ///
    /// # Errors
    /// As [`load_regular_file`](Self::load_regular_file), with `text` back.
    pub fn load_regular_file_expecting(
        &self,
        path: &Path,
        text: String,
    ) -> Result<(FileId, Option<String>), (LoadError, String)> {
        self.load_regular_file_expecting_as(&path.to_string_lossy(), path, text)
    }

    /// Like [`load_regular_file_expecting`](Self::load_regular_file_expecting),
    /// opening `path` on disk while naming the buffer `name` (when a module
    /// image carries both the display name and the absolute path of its main
    /// file).
    ///
    /// # Errors
    /// As [`load_regular_file`](Self::load_regular_file), with `text` back.
    pub fn load_regular_file_expecting_as(
        &self,
        name: &str,
        path: &Path,
        text: String,
    ) -> Result<(FileId, Option<String>), (LoadError, String)> {
        let disk = self.work_dir().join(path);
        let opened = fs::File::open(&disk).and_then(|f| f.metadata().map(|m| (f, m)));
        let (file, meta) = match opened {
            Ok(fm) => fm,
            // A file the overlay creates was not there when the module
            // file was built: loaded as it is now.
            Err(_) if self.overlay.get().is_some() => {
                return match self.load(path, true) {
                    Ok(id) => Ok((id, Some(text))),
                    Err(e) => Err((e, text)),
                };
            }
            Err(e) => return Err((e.into(), text)),
        };
        if !meta.is_file() || meta.len() != text.len() as u64 {
            drop(file);
            return match self.load(path, true) {
                Ok(id) => Ok((id, Some(text))),
                Err(e) => Err((e, text)),
            };
        }
        let mut by_path = lock(&self.by_path);
        let identity = match by_path.disk_identity(&disk, &meta, Some(&file)) {
            Ok(k) => k,
            Err(e) => return Err((e.into(), text)),
        };
        drop(file);
        if self.overlaid(&identity).is_some() {
            drop(by_path);
            // The expected text is the disk's, which the overlay replaces
            // (or removes).
            return match self.load(path, true) {
                Ok(id) => Ok((id, Some(text))),
                Err(e) => Err((e, text)),
            };
        }
        let existing_identified = match by_path.get(&identity) {
            Some(id) if self.file(id).is_identified_only() => Some(id),
            Some(id) if self.file(id).available_as_disk(self.work_dir()) => {
                return Ok((id, Some(text)));
            }
            _ => None,
        };
        let origin = Origin::ExpectedDisk {
            path: disk.into_owned(),
            matches: OnceLock::new(),
            path_verified: OnceLock::new(),
            live_name: OnceLock::new(),
        };
        let name: Box<str> = name.into();
        if let Some(id) = existing_identified {
            return match self.promote_file(id, name, text, LoadReport::default(), origin) {
                Ok(()) => Ok((id, None)),
                Err(e) => Err((e.into(), String::new())),
            };
        }
        match self.push_file(name, text, LoadReport::default(), origin) {
            Ok(id) => {
                by_path.insert(&identity, id);
                Ok((id, None))
            }
            Err(e) => Err((e.into(), String::new())),
        }
    }

    fn load(&self, path: &Path, regular_only: bool) -> Result<FileId, LoadError> {
        let disk = self.work_dir().join(path);
        self.load_from(path, &disk, regular_only)
    }

    /// [`Self::load`] of the buffer named `path`, opened at `disk`.
    fn load_from(&self, path: &Path, disk: &Path, regular_only: bool) -> Result<FileId, LoadError> {
        let mut file = match fs::File::open(disk) {
            Ok(f) => f,
            Err(e) => {
                return match self.overlay.get() {
                    Some(o) => self.load_absent(o, path, disk, regular_only, e),
                    None => Err(e.into()),
                };
            }
        };
        let meta = file.metadata()?;
        if meta.is_dir() {
            return Err(is_a_directory().into());
        }
        if regular_only && !meta.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file").into());
        }
        let mut by_path = lock(&self.by_path);
        let identity = by_path.disk_identity(disk, &meta, Some(&file))?;
        let replaced = match self.overlaid(&identity) {
            Some(Held::Removed) => return Err(overlay::not_found().into()),
            Some(Held::Replaced(c)) => Some(c),
            None => None,
        };
        let mut bytes = None;
        let existing_identified = match by_path.get(&identity) {
            Some(id) if self.file(id).is_identified_only() => Some(id),
            Some(id) if let Some(Origin::ExpectedDisk { matches, .. }) = self.file(id).origin() => {
                // A replay can use recorded bytes without reading the file.
                // A live load checks those bytes before sharing its buffer.
                let same = if let Some(&same) = matches.get() {
                    same
                } else {
                    if meta.len() >= FILE_SPACE_END {
                        return Err(LoadError::LocSpaceExhausted);
                    }
                    let loaded = read_open_file(&mut file, &meta)?;
                    let same = loaded == self.text(id).as_bytes();
                    let _ = matches.set(same);
                    bytes = Some(loaded);
                    same
                };
                if same {
                    self.file(id).note_live_name(path);
                    return Ok(id);
                }
                None
            }
            Some(id) if self.file(id).available_as_disk(self.work_dir()) => {
                self.file(id).note_live_name(path);
                return Ok(id);
            }
            _ => None,
        };
        let (text, report, original, origin) = if let Some(c) = replaced {
            let Some(b) = c.bytes_noting(&self.overlay_failures) else {
                return Err(load_failed().into());
            };
            drop(file);
            if b.len() as u64 >= FILE_SPACE_END {
                return Err(LoadError::LocSpaceExhausted);
            }
            let (text, report) = decode_utf8_slice(&b);
            (text, report, Some(b), Origin::Overlay)
        } else {
            if meta.len() >= FILE_SPACE_END {
                return Err(LoadError::LocSpaceExhausted);
            }
            let bytes = bytes.map_or_else(|| read_open_file(&mut file, &meta), Ok)?;
            drop(file);
            if bytes.len() as u64 >= FILE_SPACE_END {
                return Err(LoadError::LocSpaceExhausted);
            }
            let (text, report) = decode_utf8(bytes);
            (text.into_boxed_str(), report, None, Origin::Disk)
        };
        let name: Box<str> = path.to_string_lossy().into();
        if let Some(id) = existing_identified {
            self.promote_file_boxed(id, name, text, original, report, origin)?;
            return Ok(id);
        }
        let id = self.push_file_boxed(name, text, original, report, origin)?;
        by_path.insert(&identity, id);
        Ok(id)
    }

    /// [`Self::load`] of `path` (`disk` joined), which the operating
    /// system could not open (`error`): a file the overlay `o` creates
    /// loads from its bytes, as a file on disk with them would; a path
    /// that leaves a created directory with `..` loads what it reaches.
    fn load_absent(
        &self,
        o: &Overlay,
        path: &Path,
        disk: &Path,
        regular_only: bool,
        error: io::Error,
    ) -> Result<FileId, LoadError> {
        let (key, content) = match self.absent(o, disk) {
            Resolved::Created { key, content } => (key.0, content),
            Resolved::CreatedDir(_) => return Err(is_a_directory().into()),
            Resolved::Disk { redirected: Some(at), .. } => {
                return self.load_from(path, &at, regular_only);
            }
            Resolved::Disk { redirected: None, .. } | Resolved::Missing => {
                return Err(error.into());
            }
        };
        let mut by_path = lock(&self.by_path);
        let identity = FileIdentity::single(key);
        let existing_identified = match by_path.get(&identity) {
            Some(id) if self.file(id).is_identified_only() => Some(id),
            Some(id) => return Ok(id),
            None => None,
        };
        let Some(bytes) = content.bytes_noting(&self.overlay_failures) else {
            return Err(load_failed().into());
        };
        if bytes.len() as u64 >= FILE_SPACE_END {
            return Err(LoadError::LocSpaceExhausted);
        }
        let (text, report) = decode_utf8_slice(&bytes);
        let name: Box<str> = path.to_string_lossy().into();
        if let Some(id) = existing_identified {
            self.promote_file_boxed(id, name, text, Some(bytes), report, Origin::Overlay)?;
            return Ok(id);
        }
        let id = self.push_file_boxed(name, text, Some(bytes), report, Origin::Overlay)?;
        by_path.insert(&identity, id);
        Ok(id)
    }

    /// Adds an in-memory buffer named `name` (e.g. `<built-in>`,
    /// `<command line>`, `<scratch space>`). Never deduplicated.
    pub fn add_virtual(&self, name: &str, contents: String) -> Result<FileId, LocSpaceExhausted> {
        self.push_file(name.into(), contents, LoadReport::default(), Origin::Virtual)
    }

    /// Adds an in-memory fallback copy of a recorded module file whose on-disk
    /// file was missing or changed. Never deduplicated; [`Self::file_matches_disk`]
    /// always returns `false` for it.
    pub fn add_recorded_copy(
        &self,
        name: &str,
        contents: String,
    ) -> Result<FileId, LocSpaceExhausted> {
        self.push_file(name.into(), contents, LoadReport::default(), Origin::RecordedCopy)
    }

    /// Adds an identify-only virtual entry named `name`, consuming zero file
    /// location space (for in-memory test resolvers, mirroring
    /// [`identify_regular_file`](Self::identify_regular_file)). Call
    /// [`promote_virtual`](Self::promote_virtual) if the file is later loaded.
    pub fn add_identified_virtual(&self, name: &str) -> FileId {
        self.push_identified(name.into(), None)
    }

    /// Promotes an identify-only entry created by
    /// [`add_identified_virtual`](Self::add_identified_virtual) to a loaded
    /// virtual buffer with `contents` on the same [`FileId`]. No-op if `file`
    /// is already loaded.
    ///
    /// # Errors
    /// [`LocSpaceExhausted`] if file location space is used up.
    pub fn promote_virtual(&self, file: FileId, contents: String) -> Result<(), LocSpaceExhausted> {
        let f = self.file(file);
        if f.is_loaded() {
            return Ok(());
        }
        let name: Box<str> = f.name().into();
        self.promote_file(file, name, contents, LoadReport::default(), Origin::Virtual)
    }

    /// Adds the file at `path`, recorded (by a declaration image,
    /// spec/modules.md §11.11 "File table") with decoded length `len` and
    /// [`content_hash`] `hash`, under the buffer name `name`, without
    /// reading it: the file is only opened and identified, so a later
    /// [`load_file`](Self::load_file) of it finds this buffer. The text is
    /// read on first use (a line, a column, the text itself) and checked
    /// against `len` and `hash`; when it no longer matches, `copy` (the
    /// recorded text) is used under the same check, and failing that the
    /// buffer is unavailable: [`line_col`](Self::line_col) and
    /// [`presumed_line_col`](Self::presumed_line_col) are `None` in it, so
    /// no wrong position is ever printed. A later load of a lazy buffer
    /// whose file changed gets a new buffer with the file's text.
    pub fn add_lazy_file(
        &self,
        name: &str,
        path: &Path,
        len: u32,
        hash: u64,
        copy: Option<LazyCopy>,
    ) -> LazyFile {
        let path = &*self.work_dir().join(path);
        let Ok(meta) = fs::metadata(path) else { return LazyFile::Missing };
        if !meta.is_file() {
            return LazyFile::Missing;
        }
        let mut by_path = lock(&self.by_path);
        let Ok(identity) = by_path.disk_identity(path, &meta, None) else {
            return LazyFile::Missing;
        };
        match self.overlaid(&identity) {
            Some(Held::Removed) => return LazyFile::Missing,
            // The recorded text is the disk's, which the overlay replaces.
            Some(Held::Replaced(_)) => return LazyFile::Changed,
            None => {}
        }
        let existing_identified = match by_path.get(&identity) {
            Some(id) if self.file(id).is_identified_only() => Some(id),
            Some(id) => return LazyFile::Loaded(id),
            None => None,
        };
        if meta.len() != u64::from(len) {
            return LazyFile::Changed;
        }
        let origin = Origin::Lazy {
            path: path.to_owned(),
            hash,
            copy,
            path_verified: OnceLock::new(),
            live_name: OnceLock::new(),
        };
        if let Some(id) = existing_identified {
            return match self.promote_entry(id, name.into(), len, None, origin) {
                Ok(()) => LazyFile::Added(id),
                Err(LocSpaceExhausted) => LazyFile::Exhausted,
            };
        }
        match self.push_entry(name.into(), len, None, origin) {
            Ok(id) => {
                by_path.insert(&identity, id);
                LazyFile::Added(id)
            }
            Err(LocSpaceExhausted) => LazyFile::Exhausted,
        }
    }

    /// Every lazy buffer read so far ([`add_lazy_file`](Self::add_lazy_file))
    /// whose file no longer held the recorded text, with how it was
    /// resolved, in creation order.
    pub fn lazy_fallbacks(&self) -> Vec<(FileId, LazyOutcome)> {
        (0..self.files.len())
            .filter_map(|i| {
                let f = self.files.get(i)?;
                let o = f.body.get()?.outcome;
                (matches!(f.origin(), Some(Origin::Lazy { .. })) && o != LazyOutcome::Disk)
                    .then_some((FileId(i), o))
            })
            .collect()
    }

    /// The lazy buffers among the first `below` whose text was read so
    /// far: their number and total length (what checking them against
    /// their recorded hash cost; spec/source.md "Snapshots").
    pub fn lazy_reads(&self, below: usize) -> (usize, u64) {
        (0..self.files.len().min(u32::try_from(below).unwrap_or(u32::MAX)))
            .filter_map(|i| self.files.get(i))
            .filter(|f| matches!(f.origin(), Some(Origin::Lazy { .. })) && f.body.get().is_some())
            .fold((0, 0), |(n, b), f| (n + 1, b + u64::from(f.len())))
    }

    /// True if `file`'s text has length `len` and [`content_hash`]
    /// `hash`. A lazy buffer not read yet is compared by what it was
    /// recorded with, without reading it. False for an identify-only entry.
    pub fn same_content(&self, file: FileId, len: u32, hash: u64) -> bool {
        let f = self.file(file);
        let Some(l) = f.loaded.get() else {
            return false;
        };
        if l.len != len {
            return false;
        }
        if let Origin::Lazy { hash: h, .. } = &l.origin
            && f.body.get().is_none()
        {
            return *h == hash;
        }
        let wd = self.work_dir();
        f.available(wd) && content_hash(f.text(wd).as_bytes()) == hash
    }

    /// The buffer of the file at `path`, if it is loaded (identified as
    /// [`load_file`](Self::load_file) identifies it), without reading it.
    /// Returns `None` for an identify-only entry whose bytes were not loaded.
    pub fn loaded_file(&self, path: &Path) -> Option<FileId> {
        let disk = self.work_dir().join(path);
        let resolved = match fs::metadata(&disk) {
            Ok(meta) => Ok((disk, meta)),
            Err(_) => match self.absent(self.overlay.get()?, &disk) {
                Resolved::Created { key, .. } => Err(key.0),
                Resolved::Disk { meta, redirected: Some(at), .. } => {
                    Ok((std::borrow::Cow::Owned(at), meta))
                }
                _ => return None,
            },
        };
        let mut by_path = lock(&self.by_path);
        let identity = match resolved {
            Ok((path, meta)) => by_path.disk_identity(&path, &meta, None).ok()?,
            Err(created) => FileIdentity::single(created),
        };
        let id = by_path.get(&identity)?;
        self.file(id).is_loaded().then_some(id)
    }

    /// True if `file` has a loaded buffer (false for an identify-only entry
    /// created by [`identify_regular_file`](Self::identify_regular_file) or
    /// [`add_identified_virtual`](Self::add_identified_virtual) that has not
    /// been promoted by a load).
    pub fn is_loaded(&self, file: FileId) -> bool {
        self.file(file).is_loaded()
    }

    /// Load-time physical or overlay keys of every loaded disk/overlay buffer,
    /// read directly from the manager's load-time identity map without
    /// re-statting disk or collapsing `..` lexically.
    pub fn loaded_file_keys(&self) -> Vec<(FileId, LoadedFileKey)> {
        let by_path = lock(&self.by_path);
        let mut best: std::collections::BTreeMap<FileId, LoadedFileKey> =
            std::collections::BTreeMap::new();
        for (k, group) in &by_path.aliases.keys {
            let Some(&g) = group.as_ref() else {
                continue;
            };
            let id = by_path.groups[g];
            if !self.file(id).is_loaded() {
                continue;
            }
            let lk = k.to_loaded_key();
            match best.entry(id) {
                std::collections::btree_map::Entry::Vacant(v) => {
                    v.insert(lk);
                }
                std::collections::btree_map::Entry::Occupied(mut o) => {
                    if lk < *o.get() {
                        o.insert(lk);
                    }
                }
            }
        }
        for (&(dev, ino), canonical) in &by_path.single_link_paths {
            let Some(&Some(g)) =
                by_path.aliases.keys.get(&FileKey::Canonical(Arc::clone(canonical)))
            else {
                continue;
            };
            let id = by_path.groups[g];
            if !self.file(id).is_loaded() {
                continue;
            }
            let lk = LoadedFileKey::Disk(dev, ino);
            match best.entry(id) {
                std::collections::btree_map::Entry::Vacant(v) => {
                    v.insert(lk);
                }
                std::collections::btree_map::Entry::Occupied(mut o) => {
                    if lk < *o.get() {
                        o.insert(lk);
                    }
                }
            }
        }
        best.into_iter().collect()
    }

    /// Load-time physical or overlay key of a single loaded buffer `file`, if
    /// it was loaded from disk or an overlay.
    pub fn loaded_file_key(&self, file: FileId) -> Option<LoadedFileKey> {
        if !self.file(file).is_loaded() {
            return None;
        }
        let by_path = lock(&self.by_path);
        let from_aliases = by_path
            .aliases
            .keys
            .iter()
            .filter_map(|(k, group)| {
                let g = (*group)?;
                (by_path.groups[g] == file).then(|| k.to_loaded_key())
            })
            .min();
        let from_single = by_path
            .single_link_paths
            .iter()
            .filter_map(|(&(dev, ino), canonical)| {
                let g = (*by_path.aliases.keys.get(&FileKey::Canonical(Arc::clone(canonical)))?)?;
                (by_path.groups[g] == file).then_some(LoadedFileKey::Disk(dev, ino))
            })
            .min();
        match (from_aliases, from_single) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Total file location-space positions allocated so far (out of 2^31 - 1).
    /// Identify-only entries consume 0 positions.
    pub fn file_loc_space_used(&self) -> u64 {
        lock(&self.alloc).next_file.saturating_sub(1)
    }

    /// True for an in-memory buffer ([`add_virtual`](Self::add_virtual) or
    /// [`add_recorded_copy`](Self::add_recorded_copy)).
    pub fn is_virtual(&self, file: FileId) -> bool {
        matches!(self.file(file).origin(), Some(Origin::Virtual | Origin::RecordedCopy))
    }

    /// The absolute on-disk path of `file` when it originated from a disk file
    /// (resolved against [`Self::work_dir`]); `None` for virtual/recorded-copy
    /// buffers or identify-only entries.
    pub fn disk_path(&self, file: FileId) -> Option<PathBuf> {
        let f = self.files.get(file.0)?;
        let path = match f.origin()? {
            Origin::Disk | Origin::Overlay => Path::new(f.name()),
            Origin::ExpectedDisk { path, .. } | Origin::Lazy { path, .. } => path.as_path(),
            Origin::Virtual | Origin::RecordedCopy => return None,
        };
        self.work_dir().absolute(path).ok()
    }

    /// Resolves an already-opened file's disk path, reusing its canonical
    /// spelling when the load established one. Module replay can also use
    /// the exporter path of a recorded fallback buffer.
    #[doc(hidden)]
    pub fn canonical_loaded_path(&self, path: &Path) -> io::Result<Arc<Path>> {
        let path = self.work_dir().join(path);
        if let Some(spelling) = lock(&self.by_path).canonical.files.get(path.as_os_str()) {
            return Ok(Arc::clone(&spelling.path));
        }
        self.work_dir().canonicalize(&path).map(Arc::from)
    }

    /// The first buffer associated with this physical file group. The
    /// ID stays stable across a stale replay buffer and its live successor.
    #[doc(hidden)]
    pub fn original_file_id(&self, file: FileId) -> FileId {
        lock(&self.by_path).previous_buffers.get(&file).copied().unwrap_or(file)
    }

    /// True when `self.work_dir().join(name)` and `self.work_dir().join(verified_path)`
    /// both refer to the same regular on-disk file by path or filesystem
    /// identity, with neither spelling overlaid.
    fn same_disk_file(&self, name: &str, verified_path: &Path) -> bool {
        if name.is_empty() || verified_path.as_os_str().is_empty() {
            return false;
        }
        let named = self.work_dir().join(Path::new(name));
        let verified = self.work_dir().join(verified_path);
        let Ok(named_meta) = fs::metadata(&named) else { return false };
        if !named_meta.is_file() {
            return false;
        }
        let Ok(verified_meta) = fs::metadata(&verified) else { return false };
        if !verified_meta.is_file() {
            return false;
        }
        let Ok(named) = FileIdentity::on_disk(&named, &named_meta) else { return false };
        let Ok(verified) = FileIdentity::on_disk(&verified, &verified_meta) else { return false };
        self.overlaid(&named).is_none()
            && self.overlaid(&verified).is_none()
            && lock(&self.by_path).aliases.compatible(&named, &verified)
    }

    /// Returns `true` when `file`'s buffer text is known to match its source:
    /// - buffers read from disk ([`Origin::Disk`]), overlaid buffers
    ///   ([`Origin::Overlay`]), and ordinary virtual buffers
    ///   ([`Origin::Virtual`]) return `true` with no disk I/O;
    /// - a lazy buffer ([`Origin::Lazy`]) resolves against disk on first check
    ///   and returns `true` only if the on-disk file matches its recorded
    ///   length and 64-bit FNV-1a content hash ([`LazyOutcome::Disk`]) AND
    ///   `self.work_dir().join(self.file_name(file))` identifies the same
    ///   on-disk file as the verified path (cached once per
    ///   buffer);
    /// - a buffer accepted by size match alone
    ///   ([`Self::load_regular_file_expecting`]) verifies path identity and
    ///   reads the on-disk file once, caching whether `self.work_dir().join(file_name)`
    ///   identifies the same on-disk file as the verified path and whether its
    ///   bytes match the recorded text;
    /// - a recorded fallback copy ([`Self::add_recorded_copy`]), an
    ///   identify-only entry, or an unknown [`FileId`] returns `false`.
    pub fn file_matches_disk(&self, file: FileId) -> bool {
        let Some(f) = self.files.get(file.0) else { return false };
        let Some(origin) = f.origin() else { return false };
        match origin {
            Origin::Disk | Origin::Virtual | Origin::Overlay => true,
            Origin::RecordedCopy => false,
            Origin::Lazy { path, path_verified, .. } => {
                f.body_if_loaded(self.work_dir()).is_some_and(|b| b.outcome == LazyOutcome::Disk)
                    && *path_verified.get_or_init(|| self.same_disk_file(f.name(), path))
            }
            Origin::ExpectedDisk { path, matches, path_verified, .. } => {
                *path_verified.get_or_init(|| self.same_disk_file(f.name(), path))
                    && *matches.get_or_init(|| {
                        let verified_path = self.work_dir().join(path);
                        fs::File::open(&verified_path)
                            .and_then(|mut file| {
                                file.metadata().and_then(|m| read_open_file(&mut file, &m))
                            })
                            .is_ok_and(|bytes| bytes == f.text(self.work_dir()).as_bytes())
                    })
            }
        }
    }

    /// Whether a file location has source text from this run or a
    /// recorded buffer that matches its disk file. A provisional
    /// buffer is verified through [`Self::file_matches_disk`].
    #[doc(hidden)]
    pub fn file_loc_has_current_text(&self, loc: Loc) -> bool {
        let Some((file, _)) = self.offset_of(loc) else { return false };
        if self.is_snapshot_prefix_loc(loc)
            && matches!(self.file(file).origin(), Some(Origin::Virtual | Origin::Overlay))
        {
            return false;
        }
        self.file_matches_disk(file)
    }

    /// Records the base [`Loc`]s of file ranges and expansion entries recreated
    /// from a partial location table (e.g. a BMI declaration image).
    pub fn mark_partial_entries(&self, bases: &[Loc]) {
        if bases.is_empty() {
            return;
        }
        let mut partial = self.partial_bases.write().unwrap_or_else(PoisonError::into_inner);
        partial.extend(bases.iter().filter(|l| l.is_valid()).map(|l| l.0));
        partial.sort_unstable();
        partial.dedup();
    }

    /// True if the file range or macro expansion entry starting at `base` was
    /// recreated from a partial location table ([`Self::mark_partial_entries`]).
    pub fn is_partial_entry(&self, base: Loc) -> bool {
        if !base.is_valid() {
            return false;
        }
        let partial = self.partial_bases.read().unwrap_or_else(PoisonError::into_inner);
        !partial.is_empty() && partial.binary_search(&base.0).is_ok()
    }

    /// Records file locations where a `_Pragma` ran or a `__COUNTER__` was
    /// expanded (written there, or taken in by an invocation or argument
    /// written there). [`Self::editable_range`] and
    /// [`Self::editable_file_range`] refuse any non-empty file range holding
    /// one (spec/source.md "Editable file ranges").
    pub fn record_volatile_locs(&self, points: &[Loc]) {
        if !points.iter().any(|l| l.is_file()) {
            return;
        }
        let mut volatile = self.volatile_locs.write().unwrap_or_else(PoisonError::into_inner);
        for &p in points.iter().filter(|p| p.is_file()) {
            let at = volatile.partition_point(|&c| c < p);
            if volatile.get(at) != Some(&p) {
                volatile.insert(at, p);
            }
        }
    }

    /// Whether the file bytes `[lo, hi)` hold a recorded `_Pragma` or
    /// `__COUNTER__` location ([`Self::record_volatile_locs`]).
    pub(crate) fn has_volatile_in(&self, lo: Loc, hi: Loc) -> bool {
        if !lo.is_file() || !hi.is_file() || lo >= hi {
            return false;
        }
        let volatile = self.volatile_locs.read().unwrap_or_else(PoisonError::into_inner);
        if volatile.is_empty() {
            return false;
        }
        let at = volatile.partition_point(|&c| c < lo);
        volatile.get(at).is_some_and(|&c| c < hi)
    }

    /// True if `file` has a `#line` directive or line marker
    /// ([`add_line_directive`](Self::add_line_directive)).
    pub fn has_line_directives(&self, file: FileId) -> bool {
        !self.file(file).line_directives.read().unwrap_or_else(PoisonError::into_inner).is_empty()
    }

    /// The `#line` directives and line markers recorded in `file`
    /// ([`add_line_directive`](Self::add_line_directive)), in offset
    /// order: `(offset, presumed line, presumed name)`, the name `None`
    /// for the buffer's own. Adding them again in order to a buffer with
    /// the same text gives the same presumed locations.
    pub fn line_directives(&self, file: FileId) -> Vec<(u32, u32, Option<String>)> {
        let f = self.file(file);
        let dirs = f.line_directives.read().unwrap_or_else(PoisonError::into_inner);
        dirs.iter()
            .map(|d| {
                let name =
                    d.name.and_then(|n| self.presumed_names.get(n)).map(|n| (**n).to_owned());
                (d.offset, d.new_line, name)
            })
            .collect()
    }

    /// The file-kind marks ([`set_file_kind`](Self::set_file_kind)) in the
    /// buffer range or inclusion range containing the file location
    /// `loc`, as `(offset in the range, kind)` in offset order.
    pub fn file_kind_marks(&self, loc: Loc) -> Vec<(u32, FileKind)> {
        let Some((r, _)) = self.find_range(loc) else { return Vec::new() };
        let kinds = self.kinds.read().unwrap_or_else(PoisonError::into_inner);
        let from = kinds.partition_point(|&(l, _)| l < r.start);
        kinds[from..]
            .iter()
            .take_while(|&&(l, _)| l <= r.start + r.len)
            .map(|&(l, k)| (l - r.start, k))
            .collect()
    }

    fn push_file(
        &self,
        name: Box<str>,
        text: String,
        report: LoadReport,
        origin: Origin,
    ) -> Result<FileId, LocSpaceExhausted> {
        self.push_file_boxed(name, text.into_boxed_str(), None, report, origin)
    }

    fn push_file_boxed(
        &self,
        name: Box<str>,
        text: Box<str>,
        original: Option<Arc<[u8]>>,
        report: LoadReport,
        origin: Origin,
    ) -> Result<FileId, LocSpaceExhausted> {
        if text.len() as u64 >= FILE_SPACE_END {
            return Err(LocSpaceExhausted);
        }
        let len = text.len() as u32;
        let orig = OnceLock::new();
        if let Some(b) = original {
            let _ = orig.set(b);
        }
        let body = Body { text, original: orig, report, outcome: LazyOutcome::Disk };
        self.push_entry(name, len, Some(body), origin)
    }

    fn push_entry(
        &self,
        name: Box<str>,
        len: u32,
        body: Option<Body>,
        origin: Origin,
    ) -> Result<FileId, LocSpaceExhausted> {
        let mut alloc = lock(&self.alloc);
        let start = alloc.next_file;
        let end = start + u64::from(len) + 1;
        if end > FILE_SPACE_END {
            return Err(LocSpaceExhausted);
        }
        let loaded = OnceLock::new();
        let _ = loaded.set(LoadedEntry { start: start as u32, len, origin, name: None });
        let cell = OnceLock::new();
        if let Some(b) = body {
            let _ = cell.set(b);
        }
        let idx = self.files.push(FileEntry {
            name,
            identified_path: None,
            loaded,
            body: cell,
            lines: OnceLock::new(),
            line_directives: RwLock::new(Vec::new()),
        });
        self.ranges.push(FileRange {
            start: start as u32,
            len: (end - start - 1) as u32,
            file: FileId(idx),
            included_from: Loc::INVALID,
            spelling: None,
            gcc_spelling: None,
        });
        alloc.next_file = end;
        Ok(FileId(idx))
    }

    fn push_identified(&self, name: Box<str>, identified_path: Option<PathBuf>) -> FileId {
        let _alloc = lock(&self.alloc);
        let idx = self.files.push(FileEntry {
            name,
            identified_path,
            loaded: OnceLock::new(),
            body: OnceLock::new(),
            lines: OnceLock::new(),
            line_directives: RwLock::new(Vec::new()),
        });
        FileId(idx)
    }

    fn promote_file(
        &self,
        id: FileId,
        name: Box<str>,
        text: String,
        report: LoadReport,
        origin: Origin,
    ) -> Result<(), LocSpaceExhausted> {
        self.promote_file_boxed(id, name, text.into_boxed_str(), None, report, origin)
    }

    fn promote_file_boxed(
        &self,
        id: FileId,
        name: Box<str>,
        text: Box<str>,
        original: Option<Arc<[u8]>>,
        report: LoadReport,
        origin: Origin,
    ) -> Result<(), LocSpaceExhausted> {
        if text.len() as u64 >= FILE_SPACE_END {
            return Err(LocSpaceExhausted);
        }
        let len = text.len() as u32;
        let orig = OnceLock::new();
        if let Some(b) = original {
            let _ = orig.set(b);
        }
        let body = Body { text, original: orig, report, outcome: LazyOutcome::Disk };
        self.promote_entry(id, name, len, Some(body), origin)
    }

    fn promote_entry(
        &self,
        id: FileId,
        name: Box<str>,
        len: u32,
        body: Option<Body>,
        origin: Origin,
    ) -> Result<(), LocSpaceExhausted> {
        let mut alloc = lock(&self.alloc);
        let f = self.file(id);
        if f.is_loaded() {
            return Ok(());
        }
        let start = alloc.next_file;
        let end = start + u64::from(len) + 1;
        if end > FILE_SPACE_END {
            return Err(LocSpaceExhausted);
        }
        if let Some(b) = body {
            let _ = f.body.set(b);
        }
        self.ranges.push(FileRange {
            start: start as u32,
            len,
            file: id,
            included_from: Loc::INVALID,
            spelling: None,
            gcc_spelling: None,
        });
        let name_override = (*name != *f.name).then_some(name);
        let _ = f.loaded.set(LoadedEntry { start: start as u32, len, origin, name: name_override });
        alloc.next_file = end;
        Ok(())
    }

    /// Allocates a new location range for one inclusion of `file`,
    /// entered by the `#include` at `included_from`, and returns the
    /// location of its byte 0 (clang's `createFileID` per inclusion). The
    /// range spells the buffer's text exactly as the buffer's own range
    /// does: offsets, lines, columns, text and `#line` directives are
    /// those of `file`. Locations in it remember the inclusion
    /// ([`include_loc`](Self::include_loc)), so diagnostics can print the
    /// include stack. [`loc`](Self::loc) keeps returning locations in the
    /// buffer's own range (the main file is lexed there).
    ///
    /// # Errors
    /// [`LocSpaceExhausted`] if file location space is used up.
    ///
    /// # Panics
    /// If `file` was not created by this manager or is identify-only.
    pub fn add_inclusion(
        &self,
        file: FileId,
        included_from: Loc,
    ) -> Result<Loc, LocSpaceExhausted> {
        self.add_inclusion_as(file, included_from, None)
    }

    /// Allocates an inclusion of the existing file buffer with optional
    /// spellings captured by a module producer. An invalid
    /// `included_from` creates a separate range without an include stack.
    ///
    /// # Errors
    /// The file location space is exhausted.
    ///
    /// # Panics
    /// The file does not belong to this manager or is identify-only.
    pub fn add_inclusion_as(
        &self,
        file: FileId,
        included_from: Loc,
        spelling: Option<(&str, Option<&str>)>,
    ) -> Result<Loc, LocSpaceExhausted> {
        let f = self.file(file);
        assert!(f.is_loaded(), "add_inclusion on identify-only {file:?}");
        let len = f.len();
        let mut alloc = lock(&self.alloc);
        let start = alloc.next_file;
        let end = start + u64::from(len) + 1;
        if end > FILE_SPACE_END {
            return Err(LocSpaceExhausted);
        }
        let (spelling, gcc_spelling) = spelling.map_or((None, None), |(name, gcc_name)| {
            (
                Some(self.presumed_names.push(name.into())),
                gcc_name.map(|n| self.presumed_names.push(n.into())),
            )
        });
        self.ranges.push(FileRange {
            start: start as u32,
            len,
            file,
            included_from,
            spelling,
            gcc_spelling,
        });
        alloc.next_file = end;
        Ok(Loc(start as u32))
    }

    /// Whether a file location belongs to a restored snapshot prefix.
    pub fn is_snapshot_prefix_loc(&self, at: Loc) -> bool {
        at.is_file() && at.to_raw() < self.restored_file_end
    }

    /// Whether the source manager has a restored precompiled prefix.
    pub fn has_snapshot_prefix(&self) -> bool {
        self.restored_file_end != 0
    }

    /// Records a macro invocation which produced no location entry.
    #[doc(hidden)]
    pub fn record_empty_macro(&self, span: Span) {
        self.empty_macros.write().unwrap_or_else(PoisonError::into_inner).push(span);
    }

    /// Reads the invocations which produced no location entry.
    #[doc(hidden)]
    pub fn empty_macro_invocations(&self) -> Vec<Span> {
        self.empty_macros.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Marks an outer invocation that delivered a token to the parser.
    #[doc(hidden)]
    pub fn record_macro_output(&self, loc: Loc) {
        let at = self.expansion_loc(loc);
        if at.is_file() {
            self.macro_output.write().unwrap_or_else(PoisonError::into_inner).insert(at);
        }
    }

    /// Outer invocation sites that delivered tokens to the parser.
    #[doc(hidden)]
    pub fn macro_output_sites(&self) -> crate::fx::FxHashSet<Loc> {
        self.macro_output.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The location of the `#include` that entered the inclusion holding
    /// `loc` (clang `getIncludeLoc`); macro locations use their
    /// [`expansion_loc`](Self::expansion_loc). Invalid for locations in a
    /// buffer's own range (the main file, virtual buffers, files lexed
    /// without [`add_inclusion`](Self::add_inclusion)) and for invalid or
    /// unknown locations.
    pub fn include_loc(&self, loc: Loc) -> Loc {
        self.find_range(self.expansion_loc(loc)).map_or(Loc::INVALID, |(r, _)| r.included_from)
    }

    /// Makes the file location `at`, and every later location of its
    /// range up to the next mark, of kind `kind` (clang adds a line-table
    /// entry with a `FileKind`: entering a system header, `#pragma GCC
    /// system_header`, a line marker). A range starts as
    /// [`FileKind::User`]. Marking the same location again replaces the
    /// mark. Macro and invalid locations are ignored.
    pub fn set_file_kind(&self, at: Loc, kind: FileKind) {
        if !at.is_file() || self.find_range(at).is_none() {
            return;
        }
        let mut kinds = self.kinds.write().unwrap_or_else(PoisonError::into_inner);
        let pos = kinds.partition_point(|&(l, _)| l < at.0);
        match kinds.get_mut(pos) {
            Some(m) if m.0 == at.0 => m.1 = kind,
            _ => kinds.insert(pos, (at.0, kind)),
        }
    }

    /// The kind of `loc`'s file at `loc` (clang `getFileCharacteristic`):
    /// macro locations use their [`expansion_loc`](Self::expansion_loc).
    /// `User` for invalid and unknown locations.
    pub fn file_kind(&self, loc: Loc) -> FileKind {
        let loc = self.expansion_loc(loc);
        let Some((r, _)) = self.find_range(loc) else { return FileKind::User };
        let kinds = self.kinds.read().unwrap_or_else(PoisonError::into_inner);
        let i = kinds.partition_point(|&(l, _)| l <= loc.0);
        match i.checked_sub(1).map(|i| kinds[i]) {
            Some((l, k)) if l >= r.start => k,
            _ => FileKind::User,
        }
    }

    /// Records that `file` is include-guarded (the preprocessor found a
    /// controlling macro, clang `isFileMultipleIncludeGuarded`) and the
    /// header name to suggest for it in diagnostics, `<a/b.h>` or `"a.h"`
    /// (clang `suggestPathToFileForDiagnostics`).
    pub fn mark_include_guarded(&self, file: FileId, suggestion: Box<str>) {
        lock(&self.guarded).insert(file, suggestion);
    }

    /// The suggestion recorded by
    /// [`mark_include_guarded`](Self::mark_include_guarded), if `file` is
    /// include-guarded.
    pub fn include_guarded_suggestion(&self, file: FileId) -> Option<Box<str>> {
        lock(&self.guarded).get(&file).cloned()
    }

    /// Whether `loc` (its expansion location) is in a system header
    /// (clang `isInSystemHeader`).
    pub fn is_in_system_header(&self, loc: Loc) -> bool {
        self.file_kind(loc).is_system()
    }

    /// Whether `loc` (its expansion location) was written in a
    /// token-paste or stringizing buffer, `<scratch space>` (clang
    /// `isWrittenInScratchSpace`). Decided by the buffer's identity, an
    /// in-memory buffer ([`add_virtual`](Self::add_virtual)) of that
    /// name, never by the presumed name, which `#line` sets in any file
    /// (WP-2622).
    pub fn is_written_in_scratch_space(&self, loc: Loc) -> bool {
        self.find_file(self.expansion_loc(loc)).is_some_and(|(_, f, _)| {
            matches!(f.origin(), Some(Origin::Virtual)) && f.name() == SCRATCH
        })
    }

    /// Whether `loc` is a macro location spelled in a system header
    /// (clang `isInSystemMacro`): the body of a macro defined in a system
    /// header, but not an argument written in a user file. A location
    /// spelled in `<scratch space>` (the result of a `##` paste) takes the
    /// first macro caller outward that is not spelled there. False for
    /// file and invalid locations.
    pub fn is_in_system_macro(&self, mut loc: Loc) -> bool {
        loop {
            if !loc.is_macro() {
                return false;
            }
            if !self.is_written_in_scratch_space(self.spelling_loc(loc)) {
                return self.is_in_system_header(self.spelling_loc(loc));
            }
            // Walk out of the pasted tokens (there may be several levels
            // of pasting), then apply the rule again to the caller.
            loop {
                let caller = self.immediate_macro_caller_loc(loc);
                if caller == loc {
                    return false;
                }
                loc = caller;
                if !self.is_written_in_scratch_space(self.spelling_loc(loc)) {
                    break;
                }
            }
        }
    }

    fn file(&self, id: FileId) -> &FileEntry {
        self.files
            .get(id.0)
            .unwrap_or_else(|| panic!("{id:?} was not created by this SourceManager"))
    }

    /// Number of buffers created so far.
    pub fn file_count(&self) -> usize {
        self.files.len() as usize
    }

    /// Byte length of `file`'s buffer, or `None` if `file` was not created by
    /// this manager. Does not read a lazy buffer.
    pub fn file_len(&self, file: FileId) -> Option<u32> {
        self.files.get(file.0).map(FileEntry::len)
    }

    /// The buffer's text: always valid UTF-8.
    pub fn text(&self, file: FileId) -> &str {
        self.file(file).text(self.work_dir())
    }

    /// The buffer's name: the path as first loaded, or the virtual name.
    pub fn file_name(&self, file: FileId) -> &str {
        self.file(file).name()
    }

    /// The includer name for live header search. A buffer shared with a
    /// module replay keeps its recorded display name for old locations,
    /// while a live lookup uses the path that reached it in this run.
    #[doc(hidden)]
    pub fn include_search_name(&self, file: FileId) -> &str {
        let f = self.file(file);
        f.recorded_live_name()
            .and_then(OnceLock::get)
            .and_then(Option::as_deref)
            .unwrap_or(f.name())
    }

    /// Decoding report for the buffer (empty for virtual and identify-only buffers).
    pub fn load_report(&self, file: FileId) -> &LoadReport {
        self.file(file).load_report(self.work_dir())
    }

    /// Every buffer created so far, in [`FileId`] order (creation order).
    /// Buffers created while the iterator runs may or may not be included.
    pub fn file_ids(&self) -> impl Iterator<Item = FileId> + '_ {
        (0..self.files.len()).map(FileId)
    }

    /// Where the buffer's text comes from. Does not read a lazy buffer.
    pub fn file_origin(&self, file: FileId) -> FileOrigin {
        match self.file(file).origin() {
            None => FileOrigin::Identified,
            Some(Origin::Disk | Origin::ExpectedDisk { .. }) => FileOrigin::Disk,
            Some(Origin::Virtual | Origin::RecordedCopy) => FileOrigin::Virtual,
            Some(Origin::Lazy { .. }) => FileOrigin::Lazy,
            Some(Origin::Overlay) => FileOrigin::Overlay,
        }
    }

    /// The bytes the buffer's text was decoded from: for a file read from
    /// disk, the file's bytes as read (an overlaid file's: the overlay's), rebuilt from the decoded
    /// [`text`](Self::text) and the [`load_report`](Self::load_report)'s
    /// replacements (borrowed from the text when the file was valid UTF-8;
    /// a byte-order mark is part of the text, so it is there too). For a
    /// virtual buffer, its text. `None` for an identify-only entry, a lazy
    /// buffer that was never read, or whose file no longer held the recorded
    /// text (its text is a recorded copy or blank, not bytes read from disk).
    /// Does not read a lazy buffer.
    pub fn original_bytes(&self, file: FileId) -> Option<std::borrow::Cow<'_, [u8]>> {
        let f = self.file(file);
        let body = match f.origin()? {
            Origin::Lazy { .. } => f.body.get().filter(|b| b.outcome == LazyOutcome::Disk)?,
            Origin::Disk
            | Origin::ExpectedDisk { .. }
            | Origin::Virtual
            | Origin::RecordedCopy
            | Origin::Overlay => f.body_if_loaded(self.work_dir())?,
        };
        if let Some(orig) = body.original.get() {
            return Some(std::borrow::Cow::Borrowed(orig));
        }
        let text = body.text.as_bytes();
        if body.report.is_clean() {
            return Some(std::borrow::Cow::Borrowed(text));
        }
        let mut out = Vec::with_capacity(text.len());
        let mut at = 0;
        for r in &body.report.replacements {
            let off = r.offset as usize;
            out.extend_from_slice(&text[at..off]);
            out.extend_from_slice(&r.bytes);
            at = off + char::REPLACEMENT_CHARACTER.len_utf8();
        }
        out.extend_from_slice(&text[at..]);
        Some(std::borrow::Cow::Owned(out))
    }

    /// Shared buffer of the bytes [`original_bytes`](Self::original_bytes)
    /// returns (WP-3692). The bytes are byte-identical to the bytes read:
    /// no BOM stripping, no newline normalisation, and invalid UTF-8
    /// replacements restored from the [`load_report`](Self::load_report).
    /// For an overlaid file, shares the overlay's own buffer (no copy);
    /// otherwise built once on first call without re-reading the file and
    /// shared across callers (`Arc::ptr_eq`). Returns `None` when kiln
    /// holds no read bytes (whenever
    /// [`original_bytes`](Self::original_bytes) is `None`, such as an
    /// identify-only entry or an unread or changed lazy buffer). Does not
    /// read a lazy buffer.
    pub fn shared_original_bytes(&self, file: FileId) -> Option<Arc<[u8]>> {
        let f = self.file(file);
        let body = match f.origin()? {
            Origin::Lazy { .. } => f.body.get().filter(|b| b.outcome == LazyOutcome::Disk)?,
            Origin::Disk
            | Origin::ExpectedDisk { .. }
            | Origin::Virtual
            | Origin::RecordedCopy
            | Origin::Overlay => f.body_if_loaded(self.work_dir())?,
        };
        Some(Arc::clone(body.original.get_or_init(|| {
            let text = body.text.as_bytes();
            if body.report.is_clean() {
                Arc::from(text)
            } else {
                let mut out = Vec::with_capacity(text.len());
                let mut at = 0;
                for r in &body.report.replacements {
                    let off = r.offset as usize;
                    out.extend_from_slice(&text[at..off]);
                    out.extend_from_slice(&r.bytes);
                    at = off + char::REPLACEMENT_CHARACTER.len_utf8();
                }
                out.extend_from_slice(&text[at..]);
                Arc::from(out)
            }
        })))
    }

    /// The location of byte `offset` of `file`. `offset == text.len()` is
    /// the end-of-file location. In the buffer's own range: a location
    /// of a header lexed through [`add_inclusion`](Self::add_inclusion) is
    /// in that inclusion's range instead, and an offset read from it maps
    /// back with [`loc_in_range_of`](Self::loc_in_range_of).
    ///
    /// # Panics
    /// If `file` is identify-only or `offset > text(file).len()`.
    pub fn loc(&self, file: FileId, offset: u32) -> Loc {
        let f = self.file(file);
        assert!(f.is_loaded(), "loc on identify-only {file:?}");
        assert!(offset <= f.len(), "offset {offset} past end of {file:?} (len {})", f.len());
        Loc(f.start() + offset)
    }

    /// Maps a file offset to its entered range when that range is unique.
    /// A file without an inclusion range uses its own buffer range.
    pub fn unique_file_loc(&self, file: FileId, offset: u32) -> Option<Loc> {
        if file.index() >= self.file_count() {
            return None;
        }
        let f = self.file(file);
        if !f.is_loaded() || offset > f.len() {
            return None;
        }
        let mut inclusion = None;
        for i in 0..self.ranges.len() {
            let range = self.ranges.get(i).expect("allocated source range");
            if range.file == file
                && range.start != f.start()
                && inclusion.replace(range.start).is_some()
            {
                return None;
            }
        }
        Some(Loc(inclusion.unwrap_or_else(|| f.start()) + offset))
    }

    /// The span of the whole buffer, `[offset 0, end-of-file)`.
    /// Returns [`Span::INVALID`] for an identify-only entry.
    pub fn file_span(&self, file: FileId) -> Span {
        let f = self.file(file);
        if !f.is_loaded() {
            return Span::INVALID;
        }
        Span::new(Loc(f.start()), Loc(f.start() + f.len()))
    }

    /// Splits a *file* location into its buffer and byte offset. Returns
    /// `None` for invalid, unknown and macro locations (map those through
    /// [`spelling_loc`](Self::spelling_loc) or
    /// [`expansion_loc`](Self::expansion_loc) first).
    pub fn offset_of(&self, loc: Loc) -> Option<(FileId, u32)> {
        self.find_file(loc).map(|(id, _, off)| (id, off))
    }

    /// The location of byte `offset` in the file range holding the file
    /// location `anchor`: [`loc`](Self::loc) for the buffer's own range or
    /// the inclusion `anchor` is in (WP-3866). A caller that reads a
    /// buffer's text after [`offset_of`](Self::offset_of) maps an offset
    /// back with this, never with [`loc`](Self::loc), so that the result
    /// stays in `anchor`'s location space: ordered against `anchor`, with
    /// `anchor`'s include stack. `None` for invalid, unknown and macro
    /// locations and for an offset past the end-of-file location.
    pub fn loc_in_range_of(&self, anchor: Loc, offset: u32) -> Option<Loc> {
        let (r, _) = self.find_range(anchor)?;
        (offset <= r.len).then(|| Loc(r.start + offset))
    }

    /// The `(FileId, byte_offset)` of `loc` within its buffer, or `None` when
    /// `loc` is not a file location (e.g. [`Loc::INVALID`] or an unexpanded
    /// macro location; pass [`Self::spelling_loc`] first to resolve macros).
    ///
    /// Scratch and built-in buffers have a [`FileId`] and return `Some`.
    #[must_use]
    pub fn file_and_offset(&self, loc: Loc) -> Option<(FileId, u32)> {
        self.find_range(loc).map(|(r, off)| (r.file, off))
    }

    fn find_file(&self, loc: Loc) -> Option<(FileId, &FileEntry, u32)> {
        let (r, off) = self.find_range(loc)?;
        Some((r.file, self.file(r.file), off))
    }

    /// The file range holding `loc` and the offset of `loc` in it.
    fn find_range(&self, loc: Loc) -> Option<(FileRange, u32)> {
        if !loc.is_file() {
            return None;
        }
        let hint = self.last_file.load(Ordering::Relaxed);
        let in_range = |i: u32| {
            let r = self.ranges.get(i)?;
            let off = loc.0.checked_sub(r.start)?;
            (off <= r.len).then_some((*r, off))
        };
        if let Some(found) = in_range(hint) {
            return Some(found);
        }
        // Lookups alternate between a few buffers (the file being read and
        // the headers its macros were defined in): try the one found
        // before the hint, then binary-search.
        let prev = self.prev_file.load(Ordering::Relaxed);
        let i = if in_range(prev).is_some() {
            prev
        } else {
            self.ranges.partition_point(|r| r.start <= loc.0).checked_sub(1)?
        };
        let found = in_range(i)?;
        self.prev_file.store(hint, Ordering::Relaxed);
        self.last_file.store(i, Ordering::Relaxed);
        Some(found)
    }

    // ----- lines and columns ---------------------------------------------

    /// Physical line and column of `loc`. Macro locations are first mapped
    /// to their [`expansion_loc`](Self::expansion_loc) (where the user sees
    /// them); call [`spelling_loc`](Self::spelling_loc) first for the
    /// spelling position. `None` for invalid or unknown locations.
    ///
    /// Line terminators are `\n`, `\r\n` and a lone `\r`. The terminator
    /// belongs to the line it ends. The end-of-file location of a buffer
    /// ending in a terminator is column 1 of the (empty) line after it.
    pub fn line_col(&self, loc: Loc) -> Option<LineCol> {
        let (file, f, off) = self.find_file(self.expansion_loc(loc))?;
        let wd = self.work_dir();
        if !f.available(wd) {
            return None;
        }
        let (line, col) = line_col_in(f.line_starts(wd), off);
        Some(LineCol { file, line, col })
    }

    /// Number of lines in the buffer, counting the empty line after a
    /// trailing terminator (so an empty buffer has 1 line).
    pub fn line_count(&self, file: FileId) -> u32 {
        self.file(file).line_starts(self.work_dir()).len() as u32
    }

    /// Text of 1-based `line` without its terminator, or `None` if the
    /// line does not exist.
    pub fn line_text(&self, file: FileId, line: u32) -> Option<&str> {
        let f = self.file(file);
        let wd = self.work_dir();
        if !f.available(wd) {
            return None;
        }
        let starts = f.line_starts(wd);
        let i = (line as usize).checked_sub(1)?;
        let start = *starts.get(i)? as usize;
        let text = f.text(wd);
        let end = starts.get(i + 1).map_or(text.len(), |&e| e as usize);
        let s = &text[start..end];
        let s = s.strip_suffix('\n').unwrap_or(s);
        Some(s.strip_suffix('\r').unwrap_or(s))
    }

    /// The source text spelled by `span`: both ends are mapped through
    /// [`spelling_loc`](Self::spelling_loc). `None` if they do not land in
    /// the same buffer in order, or not on character boundaries.
    pub fn span_text(&self, span: Span) -> Option<&str> {
        let (lo_file, f, lo) = self.find_file(self.spelling_loc(span.lo))?;
        let wd = self.work_dir();
        if let Some(d) = self.same_entry_distance(span.lo, span.hi) {
            // Same entry: the spelled range is as long as the span.
            return f.text(wd).get(lo as usize..(lo + d) as usize);
        }
        let (hi_file, _, hi) = self.find_file(self.spelling_loc(span.hi))?;
        if lo_file != hi_file || lo > hi {
            return None;
        }
        f.text(wd).get(lo as usize..hi as usize)
    }

    // ----- macro expansions ----------------------------------------------

    /// Creates an expansion entry covering `len` bytes spelled starting at
    /// `spelling`, and returns its base location: location
    /// `base.with_offset(n)` (for `n <= len`) is spelled at
    /// `spelling.with_offset(n)` and was produced by `expansion`.
    ///
    /// For a macro body, pass the location of the start of the replacement
    /// list as `spelling` and its length as `len`: one entry then serves
    /// every token of that expansion. For a run of argument tokens, pass
    /// the argument run's start and length with [`ExpansionKind::MacroArg`].
    ///
    /// # Panics
    /// If `spelling`, `expansion` or the macro-name span are not locations
    /// already allocated by this manager. (This guarantees that every
    /// walk through expansion entries terminates.) In debug builds, also if
    /// `[spelling, spelling + len]` crosses an entry boundary.
    pub fn add_expansion(
        &self,
        spelling: Loc,
        len: u32,
        expansion: Span,
        kind: ExpansionKind,
    ) -> Result<Loc, LocSpaceExhausted> {
        let file_spelling = self.spelling_loc(spelling);
        let mut alloc = lock(&self.alloc);
        // Allocated space is contiguous from the start of each half, so
        // "allocated" is a comparison with the allocation frontier.
        let allocated = |l: Loc| {
            l.is_valid()
                && u64::from(l.0) < if l.is_macro() { alloc.next_macro } else { alloc.next_file }
        };
        assert!(
            allocated(spelling) && file_spelling.is_valid(),
            "add_expansion: bad spelling {spelling:?}"
        );
        assert!(
            allocated(expansion.lo) && allocated(expansion.hi),
            "add_expansion: bad expansion span {expansion:?}"
        );
        if let ExpansionKind::Macro { name } = kind {
            assert!(
                allocated(name.lo) && allocated(name.hi),
                "add_expansion: bad macro-name span {name:?}"
            );
        }
        debug_assert!(
            spelling.0.checked_add(len).is_some_and(|end| self.same_entry(spelling, Loc(end))),
            "add_expansion: spelled range {spelling:?}+{len} crosses an entry boundary"
        );
        let base = alloc.next_macro;
        let end = base + u64::from(len) + 1;
        if end > MACRO_SPACE_END {
            return Err(LocSpaceExhausted);
        }
        if len >= EMBED_KIND {
            return Err(LocSpaceExhausted);
        }
        let base = Loc(base as u32);
        let len_kind = match kind {
            ExpansionKind::Macro { name } => {
                self.macro_names.push((base, name));
                len | MACRO_KIND
            }
            ExpansionKind::Embed => len | EMBED_KIND,
            ExpansionKind::MacroArg => len,
        };
        self.expansions.push(Entry { base, len_kind, spelling, file_spelling, expansion });
        alloc.next_macro = end;
        Ok(base)
    }

    fn find_expansion(&self, loc: Loc) -> Option<&Entry> {
        if !loc.is_macro() {
            return None;
        }
        let hint = self.last_expansion.load(Ordering::Relaxed);
        if let Some(e) = self.expansions.get(hint)
            && e.contains(loc)
        {
            return Some(e);
        }
        // Most misses land next to the hint or on the newest entry (the
        // expansion being built): try those before the binary search.
        let newest = self.expansions.len().checked_sub(1)?;
        for i in [newest, hint.wrapping_add(1), hint.wrapping_sub(1)] {
            if let Some(e) = self.expansions.get(i)
                && e.contains(loc)
            {
                self.last_expansion.store(i, Ordering::Relaxed);
                return Some(e);
            }
        }
        let i = self.expansions.partition_point(|e| e.base <= loc).checked_sub(1)?;
        let e = self.expansions.get(i)?;
        if !e.contains(loc) {
            return None;
        }
        self.last_expansion.store(i, Ordering::Relaxed);
        Some(e)
    }

    /// The first and last location of the buffer range or expansion entry
    /// containing `loc` (both inclusive: a buffer's range ends at its
    /// end-of-file location). `None` for invalid and unknown locations.
    ///
    /// Two locations with the same bounds are in the same entry, and then
    /// their spellings are exactly as far apart as they are (see
    /// [`same_entry_distance`](Self::same_entry_distance)).
    pub fn entry_bounds(&self, loc: Loc) -> Option<(Loc, Loc)> {
        if loc.is_macro() {
            self.find_expansion(loc).map(|e| (e.base, Loc(e.base.0 + e.len())))
        } else {
            self.find_range(loc).map(|(r, _)| (Loc(r.start), Loc(r.start + r.len)))
        }
    }

    /// `hi - lo` if both are in the same buffer range or expansion entry
    /// and `lo <= hi`, else `None`. O(1) after a cached lookup.
    ///
    /// Every link of a spelling chain maps a whole entry by a constant
    /// offset into a single entry, so for such a pair
    /// `spelling_loc(hi) - spelling_loc(lo) == hi - lo`: this is the
    /// fast path for token lengths and gaps (clang
    /// `isInSameSLocAddrSpace`).
    pub fn same_entry_distance(&self, lo: Loc, hi: Loc) -> Option<u32> {
        let d = hi.0.checked_sub(lo.0)?;
        let (_, last) = self.entry_bounds(lo)?;
        (hi <= last).then_some(d)
    }

    fn same_entry(&self, a: Loc, b: Loc) -> bool {
        a.is_valid() && self.entry_bounds(a).is_some_and(|(lo, hi)| lo <= b && b <= hi)
    }

    /// True if `loc` is a macro-expansion location. O(1).
    pub fn is_macro_loc(&self, loc: Loc) -> bool {
        loc.is_macro()
    }

    /// The expansion entry containing `loc`, or `None` for file, invalid
    /// and unknown locations. Walk outward with
    /// [`immediate_macro_caller_loc`](Self::immediate_macro_caller_loc)
    /// to produce "expanded from macro" notes.
    pub fn expansion_info(&self, loc: Loc) -> Option<ExpansionInfo> {
        let e = self.find_expansion(loc)?;
        let kind = if e.is_macro_kind() {
            let i = self.macro_names.partition_point(|&(b, _)| b <= e.base).checked_sub(1)?;
            let &(b, name) = self.macro_names.get(i)?;
            debug_assert_eq!(b, e.base);
            ExpansionKind::Macro { name }
        } else if e.is_embed_kind() {
            ExpansionKind::Embed
        } else {
            ExpansionKind::MacroArg
        };
        Some(ExpansionInfo {
            base: e.base,
            len: e.len(),
            spelling: e.spelling,
            expansion: e.expansion,
            kind,
        })
    }

    /// The number of expansion entries created so far
    /// ([`Self::expansion_entries`]).
    pub fn expansion_count(&self) -> u32 {
        self.expansions.len()
    }

    /// The expansion entries with index `from` up to the count at the time
    /// of the call, in creation order, which is also `base` order
    /// (spec/source.md "Expansion entries"). Read-only: entries added while
    /// iterating are not listed (start again from the count to read them).
    /// An entry's index, contents and parent never change.
    pub fn expansion_entries(&self, from: u32) -> ExpansionEntries<'_> {
        let end = self.expansions.len();
        let from = from.min(end);
        let name = match self.expansions.get(from) {
            Some(e) => self.macro_names.partition_point(|&(b, _)| b < e.base),
            None => self.macro_names.len(),
        };
        ExpansionEntries { sm: self, next: from, end, name, hint: from.saturating_sub(1) }
    }

    /// The index of the expansion entry containing `loc` (trying `hint`
    /// first); `None` for file, invalid and unknown locations.
    fn expansion_index(&self, loc: Loc, hint: u32) -> Option<u32> {
        if !loc.is_macro() {
            return None;
        }
        if self.expansions.get(hint).is_some_and(|e| e.contains(loc)) {
            return Some(hint);
        }
        let i = self.expansions.partition_point(|e| e.base <= loc).checked_sub(1)?;
        self.expansions.get(i).is_some_and(|e| e.contains(loc)).then_some(i)
    }

    /// One step of spelling resolution: where `loc` is spelled according
    /// to its own entry (may still be a macro location). Identity for file
    /// locations; [`Loc::INVALID`] for unknown macro locations.
    pub fn immediate_spelling_loc(&self, loc: Loc) -> Loc {
        match self.find_expansion(loc) {
            Some(e) => e.spelling.with_offset(loc.0 - e.base.0),
            None if loc.is_macro() => Loc::INVALID,
            None => loc,
        }
    }

    /// Where the characters of `loc` were written: the end of the chain of
    /// [`immediate_spelling_loc`](Self::immediate_spelling_loc) links, a
    /// file location. Identity for file locations; O(1) (the end of each
    /// entry's chain is recorded when the entry is created).
    pub fn spelling_loc(&self, loc: Loc) -> Loc {
        match self.find_expansion(loc) {
            Some(e) => e.file_spelling.with_offset(loc.0 - e.base.0),
            None if loc.is_macro() => Loc::INVALID,
            None => loc,
        }
    }

    /// The file location of the outermost macro invocation that produced
    /// `loc` (start of its expansion range). Identity for file locations.
    pub fn expansion_loc(&self, mut loc: Loc) -> Loc {
        while loc.is_macro() {
            loc = self.find_expansion(loc).map_or(Loc::INVALID, |e| e.expansion.lo);
        }
        loc
    }

    /// The file location of the end of the outermost macro invocation that
    /// produced `loc`. Identity for file locations.
    fn expansion_end_loc(&self, mut loc: Loc) -> Loc {
        while loc.is_macro() {
            loc = self.find_expansion(loc).map_or(Loc::INVALID, |e| e.expansion.hi);
        }
        loc
    }

    /// The file location of the last token of the outermost macro invocation
    /// that produced `loc`: the `)` of a function-like macro's invocation,
    /// the name of an object-like macro (clang
    /// `SourceManager::getExpansionRange(Loc).getEnd()`, the start of that
    /// token). Identity for file locations. As the lexer places a token
    /// after a line splice at the splice, so is a `)` right after one;
    /// `trigraphs` says whether `??/` starts a splice.
    pub fn expansion_last_token_loc(&self, mut loc: Loc, trigraphs: bool) -> Loc {
        while loc.is_macro() {
            let Some(e) = self.expansion_info(loc) else { return Loc::INVALID };
            loc = match e.kind {
                // The entry's end is one past the `)`.
                ExpansionKind::Macro { name } if e.expansion.hi != name.hi => {
                    let paren = Loc(e.expansion.hi.0 - 1);
                    if paren.is_file() { self.before_splices(paren, trigraphs) } else { paren }
                }
                _ => e.expansion.lo,
            };
        }
        loc
    }

    /// `loc` moved back over the line splices (`\\`, or `??/` with
    /// `trigraphs`, then optional blanks and a newline) that end at it.
    pub fn before_splices(&self, loc: Loc, trigraphs: bool) -> Loc {
        let Some((file, offset)) = self.offset_of(loc) else { return loc };
        let Some(mut rest) = self.text(file).as_bytes().get(..offset as usize) else { return loc };
        let mut at = rest.len();
        while let [head @ .., b'\n' | b'\r'] = rest {
            let nl = rest[head.len()];
            let mut line = head;
            if let [h @ .., b'\n' | b'\r'] = line
                && line[h.len()] != nl
            {
                line = h;
            }
            while let [h @ .., b' ' | b'\t' | 0x0B | 0x0C] = line {
                line = h;
            }
            rest = match line {
                [h @ .., b'\\'] => h,
                [h @ .., b'?', b'?', b'/'] if trigraphs => h,
                _ => break,
            };
            at = rest.len();
        }
        // Same inclusion range as `loc`.
        Loc(loc.0 - (offset - u32::try_from(at).unwrap_or(offset)))
    }

    /// The index of `#include`/`#embed` sites, covering every range and
    /// expansion entry recorded so far.
    ///
    /// A new expansion entry costs one test of its kind bits here; only an
    /// `#embed` entry is resolved. Within the write lock the list is sorted
    /// before the cursors move, so no reader sees them out of step.
    fn inclusion_index(&self) -> RwLockReadGuard<'_, InclusionIndex> {
        let index = &self.range_boundaries.inclusions;
        {
            let guard = index.read().unwrap_or_else(PoisonError::into_inner);
            if guard.ranges_scanned == self.ranges.len()
                && guard.expansions_scanned == self.expansions.len()
            {
                return guard;
            }
        }
        {
            let mut guard = index.write().unwrap_or_else(PoisonError::into_inner);
            let idx = &mut *guard;
            let nr = self.ranges.len();
            let ne = self.expansions.len();
            let known = idx.sites.len();
            let includes = (idx.ranges_scanned..nr)
                .filter_map(|i| self.ranges.get(i))
                .map(|r| r.included_from)
                .filter(|from| from.is_valid());
            let embeds = (idx.expansions_scanned..ne)
                .filter_map(|i| self.expansions.get(i))
                .filter(|e| e.is_embed_kind())
                .map(|e| e.expansion.lo);
            for at in includes.chain(embeds) {
                let at = self.expansion_loc(at);
                if at.is_file() {
                    idx.sites.push(at.0);
                }
            }
            if idx.sites.len() != known {
                idx.sites.sort_unstable();
                idx.sites.dedup();
            }
            idx.ranges_scanned = nr;
            idx.expansions_scanned = ne;
        }
        index.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// The index of cross-file macro invocations, covering every expansion
    /// entry recorded so far. Resolves both ends of every macro invocation,
    /// so only [`Self::has_cross_file_macro_in`] asks for it. Locking as in
    /// [`Self::inclusion_index`].
    fn cross_macro_index(&self) -> RwLockReadGuard<'_, CrossMacroIndex> {
        let index = &self.range_boundaries.cross_macros;
        {
            let guard = index.read().unwrap_or_else(PoisonError::into_inner);
            if guard.expansions_scanned == self.expansions.len() {
                return guard;
            }
        }
        {
            let mut guard = index.write().unwrap_or_else(PoisonError::into_inner);
            let idx = &mut *guard;
            let ne = self.expansions.len();
            let known = (idx.starts.len(), idx.ends.len());
            let mut name_i = idx.macro_names_scanned;
            for i in idx.expansions_scanned..ne {
                let Some(e) = self.expansions.get(i) else { break };
                if !e.is_macro_kind() {
                    continue;
                }
                let name_lo = self.macro_names.get(name_i).map(|&(b, n)| {
                    debug_assert_eq!(b, e.base);
                    n.lo
                });
                name_i += 1;
                let file_lo = self.expansion_loc(e.expansion.lo);
                let file_hi = self.expansion_end_loc(e.expansion.hi);
                let mut is_cross = self.same_entry_distance(file_lo, file_hi).is_none();
                let eff_lo = if let Some(nlo) = name_lo {
                    let fnlo = self.expansion_loc(nlo);
                    if fnlo != file_lo && self.same_entry_distance(fnlo, file_hi).is_none() {
                        is_cross = true;
                        fnlo
                    } else {
                        file_lo
                    }
                } else {
                    file_lo
                };
                if is_cross {
                    if eff_lo.is_file() {
                        idx.starts.push(eff_lo.0);
                    }
                    if file_lo.is_file() && file_lo != eff_lo {
                        idx.starts.push(file_lo.0);
                    }
                    if file_hi.is_file() {
                        idx.ends.push(file_hi.0);
                    }
                }
            }
            if idx.starts.len() != known.0 {
                idx.starts.sort_unstable();
                idx.starts.dedup();
            }
            if idx.ends.len() != known.1 {
                idx.ends.sort_unstable();
                idx.ends.dedup();
            }
            idx.expansions_scanned = ne;
            idx.macro_names_scanned = name_i;
        }
        index.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// True if any `#include` (or `#include_next` / `#import`) or `#embed`
    /// directive occurs inside the half-open file-location interval `[lo, hi)`
    /// (where `lo` and `hi` lie in one buffer or inclusion range).
    pub fn has_inclusion_or_embed_in(&self, lo: Loc, hi: Loc) -> bool {
        if !lo.is_file() || !hi.is_file() || lo >= hi {
            return false;
        }
        let idx = self.inclusion_index();
        let i = idx.sites.partition_point(|&x| x < lo.0);
        idx.sites.get(i).is_some_and(|&x| x < hi.0)
    }

    /// True if any cross-file macro invocation (one whose outermost invocation
    /// start and end do not lie in the same file range entry with
    /// `start <= end`) starts in `[lo, hi)` or ends in `(lo, hi]`.
    pub fn has_cross_file_macro_in(&self, lo: Loc, hi: Loc) -> bool {
        if !lo.is_file() || !hi.is_file() || lo >= hi {
            return false;
        }
        let idx = self.cross_macro_index();
        let i = idx.starts.partition_point(|&x| x < lo.0);
        if idx.starts.get(i).is_some_and(|&x| x < hi.0) {
            return true;
        }
        let i = idx.ends.partition_point(|&x| x <= lo.0);
        idx.ends.get(i).is_some_and(|&x| x <= hi.0)
    }

    /// The file range of the outermost macro invocation that produced
    /// `loc`: the start walks expansion starts, the end walks expansion
    /// ends. `Span::empty(loc)` for file locations; [`Span::INVALID`] for
    /// unknown macro locations.
    pub fn expansion_span(&self, loc: Loc) -> Span {
        let Some(e) = self.find_expansion(loc) else {
            return if loc.is_macro() { Span::INVALID } else { Span::empty(loc) };
        };
        let lo = self.expansion_loc(e.expansion.lo);
        let mut hi = e.expansion.hi;
        while hi.is_macro() {
            hi = self.find_expansion(hi).map_or(Loc::INVALID, |e| e.expansion.hi);
        }
        Span::new(lo, hi)
    }

    /// One step outward toward the code that caused `loc` (clang's
    /// `getImmediateMacroCallerLoc`): for a macro-argument location, where
    /// the argument was written; for other macro locations, the start of
    /// the invocation. Identity for file locations.
    pub fn immediate_macro_caller_loc(&self, loc: Loc) -> Loc {
        match self.find_expansion(loc) {
            Some(e) if e.is_arg_kind() => e.spelling.with_offset(loc.0 - e.base.0),
            Some(e) => e.expansion.lo,
            None if loc.is_macro() => Loc::INVALID,
            None => loc,
        }
    }

    // ----- presumed locations ([cpp.line]) -------------------------------

    /// Records a `#line` directive ([cpp.line]) in `file`: the line
    /// starting at byte `at_offset` (the first byte *after* the directive's
    /// newline) has presumed line number `new_line`, and following lines
    /// count up from it. `new_file_name` replaces the presumed file name;
    /// `None` keeps the name in effect at `at_offset`.
    ///
    /// Directives may be added in any order. Adding one at an offset that
    /// already has a directive replaces it (a file without include guards
    /// entered twice re-adds its directives).
    ///
    /// # Panics
    /// If `at_offset > text(file).len()`.
    pub fn add_line_directive(
        &self,
        file: FileId,
        at_offset: u32,
        new_line: u32,
        new_file_name: Option<&str>,
    ) {
        let f = self.file(file);
        assert!(at_offset <= f.len(), "line directive offset {at_offset} past end of {file:?}");
        let (phys_line, _) = line_col_in(f.line_starts(self.work_dir()), at_offset);
        let name = new_file_name.map(|n| {
            let _alloc = lock(&self.alloc);
            self.presumed_names.push(n.into())
        });
        let mut dirs = f.line_directives.write().unwrap_or_else(PoisonError::into_inner);
        let pos = dirs.partition_point(|d| d.offset < at_offset);
        let name = name.or_else(|| pos.checked_sub(1).and_then(|p| dirs[p].name));
        let d = LineDirective { offset: at_offset, phys_line, new_line, name };
        if dirs.get(pos).is_some_and(|old| old.offset == at_offset) {
            dirs[pos] = d;
        } else {
            dirs.insert(pos, d);
        }
    }

    /// The presumed position of `loc`: like [`line_col`](Self::line_col)
    /// (macro locations use their expansion location), with the line
    /// number and file name adjusted by the last `#line` directive at or
    /// before it. A line number that would exceed `u32::MAX` saturates.
    pub fn presumed_line_col(&self, loc: Loc) -> Option<PresumedLoc<'_>> {
        self.presumed_line_col_in(loc, false)
    }

    /// The presumed position read by file-name macros and source-location
    /// builtins. A header unit can preserve the producer's file spelling
    /// even when the current inclusion was reached under a different name.
    pub fn builtin_presumed_line_col(&self, loc: Loc) -> Option<PresumedLoc<'_>> {
        self.presumed_line_col_in(loc, true)
    }

    fn presumed_line_col_in(&self, loc: Loc, recorded: bool) -> Option<PresumedLoc<'_>> {
        let (range, off) = self.find_range(self.expansion_loc(loc))?;
        let file = range.file;
        let f = self.file(file);
        let name = self.range_file_name(range, recorded);
        let wd = self.work_dir();
        if !f.available(wd) {
            return None;
        }
        let (line, col) = line_col_in(f.line_starts(wd), off);
        let directive = {
            let dirs = f.line_directives.read().unwrap_or_else(PoisonError::into_inner);
            dirs.partition_point(|d| d.offset <= off).checked_sub(1).map(|i| dirs[i])
        };
        let Some(d) = directive else {
            return Some(PresumedLoc { file, file_name: name, line, col });
        };
        let file_name = d.name.and_then(|n| self.presumed_names.get(n)).map_or(name, |n| &**n);
        Some(PresumedLoc {
            file,
            file_name,
            // `phys_line` is the physical line of the directive: set here,
            // or checked when a lazy buffer is read (`check_directives`).
            line: d.new_line.saturating_add(line.saturating_sub(d.phys_line)),
            col,
        })
    }

    /// Records a builtin's observation at its actual location, including
    /// the caller's location when a source-location default is used.
    pub fn note_source_path_use(&self, loc: Loc, use_: SourcePathUse) {
        let Some((r, _)) = self.find_range(self.expansion_loc(loc)) else { return };
        if self
            .builtin_presumed_line_col(loc)
            .is_some_and(|p| p.file_name == self.range_file_name(r, true))
        {
            *lock(&self.source_path_uses).entry(r.file).or_default() |= 1 << (use_ as u8);
        }
    }

    /// The builtins that observed the physical spelling of `file` in this run.
    pub fn source_path_uses(&self, file: FileId) -> impl Iterator<Item = SourcePathUse> {
        use SourcePathUse::{
            FileBuiltin, FileMacro, FileNameBuiltin, FileNameMacro, SourceLocation,
        };
        let bits = lock(&self.source_path_uses).get(&file).copied().unwrap_or(0);
        [FileMacro, FileNameMacro, FileBuiltin, FileNameBuiltin, SourceLocation]
            .into_iter()
            .filter(move |&use_| bits & (1 << (use_ as u8)) != 0)
    }

    fn range_file_name(&self, range: FileRange, recorded: bool) -> &str {
        if recorded && let Some(name) = range.spelling.and_then(|id| self.presumed_names.get(id)) {
            return name;
        }
        self.file_name(range.file)
    }
}

/// 1-based (line, column) of `off` given line start offsets.
fn line_col_in(starts: &[u32], off: u32) -> (u32, u32) {
    // starts[0] == 0 <= off, so the partition point is at least 1.
    let i = starts.partition_point(|&s| s <= off) - 1;
    (i as u32 + 1, off - starts[i] + 1)
}

/// Offsets of the first byte of each line. Terminators: `\n`, `\r\n`,
/// lone `\r`.
fn compute_line_starts(text: &str) -> Box<[u32]> {
    let b = text.as_bytes();
    let mut starts = Vec::with_capacity(b.len() / 32 + 1);
    starts.push(0u32);
    let mut i = 0;
    while i < b.len() {
        // Skip eight bytes at a time while none of them is `\n` or `\r`.
        if let Some(w) = b.get(i..i + 8) {
            let mut word = [0u8; 8];
            word.copy_from_slice(w);
            if !has_line_end(u64::from_le_bytes(word)) {
                i += 8;
                continue;
            }
        }
        match b[i] {
            b'\n' => starts.push(i as u32 + 1),
            b'\r' => {
                if b.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                starts.push(i as u32 + 1);
            }
            _ => {}
        }
        i += 1;
    }
    starts.into_boxed_slice()
}

/// Whether any byte of `w` is `\n` or `\r` (SWAR zero-byte test; exact,
/// since a byte only tests as zero if it is zero or a borrow came from a
/// lower zero byte).
fn has_line_end(w: u64) -> bool {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGHS: u64 = 0x8080_8080_8080_8080;
    let zero = |x: u64| x.wrapping_sub(ONES) & !x & HIGHS;
    zero(w ^ (ONES * u64::from(b'\n'))) | zero(w ^ (ONES * u64::from(b'\r'))) != 0
}

/// Decodes `bytes` as UTF-8, replacing each maximal invalid subsequence
/// with U+FFFD.
fn decode_utf8(bytes: Vec<u8>) -> (String, LoadReport) {
    let bytes = match String::from_utf8(bytes) {
        Ok(s) => return (s, LoadReport::default()),
        Err(e) => e.into_bytes(),
    };
    let (text, report) = decode_utf8_invalid(&bytes);
    (text, report)
}

/// [`decode_utf8`] from a borrowed slice (avoids copying into a `Vec` first).
fn decode_utf8_slice(bytes: &[u8]) -> (Box<str>, LoadReport) {
    if let Ok(s) = std::str::from_utf8(bytes) {
        (s.into(), LoadReport::default())
    } else {
        let (text, report) = decode_utf8_invalid(bytes);
        (text.into_boxed_str(), report)
    }
}

fn decode_utf8_invalid(bytes: &[u8]) -> (String, LoadReport) {
    let mut text = String::with_capacity(bytes.len() + 16);
    let mut replacements = Vec::new();
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        if !chunk.invalid().is_empty() {
            replacements
                .push(Replacement { offset: text.len() as u32, bytes: chunk.invalid().into() });
            text.push(char::REPLACEMENT_CHARACTER);
        }
    }
    (text, LoadReport { replacements })
}

const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<SourceManager>();
};

// Expansion entries dominate the manager's memory in deep expansions
// (one per macro-argument run per substitution): keep them at 24 bytes.
const _: () = assert!(size_of::<Entry>() == 24);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_original_bytes_is_lazy_on_disk_and_shared_on_overlay() {
        let dir = std::env::temp_dir().join(format!("kiln-sm-shared-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let disk_path = dir.join("disk.h");
        let ov_path = dir.join("ov.h");
        fs::write(&disk_path, b"int disk_x;\n").unwrap();
        fs::write(&ov_path, b"int old_ov;\n").unwrap();

        let ov_arc: Arc<[u8]> = Arc::from(b"int new_ov;\n".as_slice());
        let mut ov = Overlay::new();
        ov.replace(&ov_path, Arc::clone(&ov_arc)).unwrap();

        let sm = SourceManager::new();
        sm.set_overlay(Arc::new(ov));

        let df = sm.load_regular_file(&disk_path).unwrap();
        // Default path: no shared buffer allocated on load or original_bytes().
        assert!(sm.file(df).body_if_loaded(sm.work_dir()).unwrap().original.get().is_none());
        assert_eq!(sm.original_bytes(df).as_deref(), Some(&b"int disk_x;\n"[..]));
        assert!(sm.file(df).body_if_loaded(sm.work_dir()).unwrap().original.get().is_none());
        // Opt-in path: allocated once and shared across callers.
        let b1 = sm.shared_original_bytes(df).unwrap();
        let b2 = sm.shared_original_bytes(df).unwrap();
        assert_eq!(&*b1, b"int disk_x;\n");
        assert!(Arc::ptr_eq(&b1, &b2));

        // Overlaid file: keeps the overlay's own Arc without copying.
        let of = sm.load_regular_file(&ov_path).unwrap();
        let ob = sm.shared_original_bytes(of).unwrap();
        assert!(Arc::ptr_eq(&ob, &ov_arc));

        // read_open_file_shared: single unique Arc<[u8]> directly from the file.
        let mut f = fs::File::open(&disk_path).unwrap();
        let meta = f.metadata().unwrap();
        let shared = read_open_file_shared(&mut f, &meta).unwrap();
        assert_eq!(&*shared, b"int disk_x;\n");
        assert_eq!(Arc::strong_count(&shared), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_original_and_shared_bytes_are_byte_identical() {
        let dir = std::env::temp_dir().join(format!("kiln-sm-disk-bytes-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let all_binary: Vec<u8> = (0x80u8..=0xFF).collect();
        let cases: [(&str, &[u8]); 6] = [
            ("crlf", b"int a = 1;\r\nint b = 2;\r\n"),
            ("lone_cr", b"int a = 1;\rint b = 2;\n"),
            ("embedded_nul", b"int a;\0// nul\0end\n"),
            ("fffd_next_to_invalid", b"a\xEF\xBF\xBD\xFFb\xFF\xEF\xBF\xBDc\n"),
            ("all_binary", &all_binary),
            ("bom_crlf", b"\xEF\xBB\xBFint bom = 1;\r\nint next = 2;\r\n"),
        ];

        let sm = SourceManager::new();
        for (name, expected) in cases {
            let path = dir.join(format!("{name}.bin"));
            fs::write(&path, expected).unwrap();
            let id = sm.load_file(&path).unwrap();
            assert_eq!(sm.file_origin(id), FileOrigin::Disk, "{name}");
            // Before caching: exercises original_bytes' direct / rebuilt path.
            assert!(
                sm.file(id).body_if_loaded(sm.work_dir()).unwrap().original.get().is_none(),
                "{name}"
            );
            assert_eq!(
                sm.original_bytes(id).as_deref(),
                Some(expected),
                "{name}: original_bytes before cache"
            );
            // Opt-in shared buffer: exercises OnceLock rebuild path.
            let shared = sm.shared_original_bytes(id).unwrap();
            assert_eq!(&*shared, expected, "{name}: shared_original_bytes");
            let shared2 = sm.shared_original_bytes(id).unwrap();
            assert!(Arc::ptr_eq(&shared, &shared2), "{name}: shared pointer identity");
            // After caching: original_bytes borrows the same bytes.
            assert_eq!(
                sm.original_bytes(id).as_deref(),
                Some(expected),
                "{name}: original_bytes after cache"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn range_boundary_queries_cover_inclusions_embeds_and_cross_file_macros() {
        let sm = SourceManager::new();
        let main = sm.add_virtual("main.cpp", "0123456789abcdefghij".to_owned()).unwrap();
        let hdr = sm.add_virtual("hdr.h", "hello world".to_owned()).unwrap();
        let scratch = sm.add_virtual(SCRATCH, "1, 2\n".to_owned()).unwrap();
        let m = |off| sm.loc(main, off);
        let h = |off| sm.loc(hdr, off);

        // Before any inclusions/expansions.
        assert!(!sm.has_inclusion_or_embed_in(m(0), m(20)));
        assert!(!sm.has_cross_file_macro_in(m(0), m(20)));

        // Inclusion at main offset 5 (incremental refresh after prior query).
        let _inc = sm.add_inclusion(hdr, m(5)).unwrap();
        assert!(sm.has_inclusion_or_embed_in(m(0), m(10)));
        assert!(sm.has_inclusion_or_embed_in(m(5), m(6)));
        assert!(!sm.has_inclusion_or_embed_in(m(0), m(5)), "hi is exclusive");
        assert!(!sm.has_inclusion_or_embed_in(m(6), m(20)));

        // Embed at main offset 12.
        let _emb = sm
            .add_expansion(sm.loc(scratch, 0), 4, Span::new(m(12), m(13)), ExpansionKind::Embed)
            .unwrap();
        assert!(sm.has_inclusion_or_embed_in(m(10), m(15)));
        assert!(!sm.has_inclusion_or_embed_in(m(6), m(12)));
        assert!(!sm.has_inclusion_or_embed_in(m(13), m(20)));

        // Normal same-file macro [2, 4) does NOT trigger cross-file check.
        let _ok = sm
            .add_expansion(
                h(0),
                5,
                Span::new(m(2), m(4)),
                ExpansionKind::Macro { name: Span::new(m(2), m(3)) },
            )
            .unwrap();
        assert!(!sm.has_cross_file_macro_in(m(0), m(20)));

        // Cross-file macro opening in main (offset 7) and closing in hdr (offset 3).
        let _open_main = sm
            .add_expansion(
                h(0),
                5,
                Span::new(m(7), h(3)),
                ExpansionKind::Macro { name: Span::new(m(7), m(8)) },
            )
            .unwrap();
        assert!(sm.has_cross_file_macro_in(m(6), m(10)));
        assert!(sm.has_cross_file_macro_in(m(7), m(8)));
        assert!(!sm.has_cross_file_macro_in(m(0), m(7)), "hi is exclusive for start");
        assert!(!sm.has_cross_file_macro_in(m(8), m(20)));

        // Cross-file macro opening in hdr (offset 1) and closing in main (offset 16).
        let _close_main = sm
            .add_expansion(
                h(0),
                5,
                Span::new(h(1), m(16)),
                ExpansionKind::Macro { name: Span::new(h(1), h(2)) },
            )
            .unwrap();
        assert!(sm.has_cross_file_macro_in(m(14), m(18)));
        assert!(sm.has_cross_file_macro_in(m(15), m(16)), "hi is inclusive for end");
        assert!(!sm.has_cross_file_macro_in(m(16), m(20)), "lo is exclusive for end");
        assert!(!sm.has_cross_file_macro_in(m(8), m(15)));
    }

    /// `main` (100 bytes) and `hdr` (100 bytes) for the lazy-index tests.
    fn boundary_buffers(sm: &SourceManager) -> (FileId, FileId) {
        let main = sm.add_virtual("main.cpp", "m".repeat(100)).unwrap();
        let hdr = sm.add_virtual("hdr.h", "h".repeat(100)).unwrap();
        (main, hdr)
    }

    /// An invocation opened at `main + at` and closed in `hdr`.
    fn add_cross_macro(sm: &SourceManager, main: FileId, hdr: FileId, at: u32) {
        let (lo, hi) = (sm.loc(main, at), sm.loc(hdr, 3));
        let name = Span::new(lo, sm.loc(main, at + 1));
        sm.add_expansion(sm.loc(hdr, 0), 5, Span::new(lo, hi), ExpansionKind::Macro { name })
            .unwrap();
    }

    fn add_embed(sm: &SourceManager, main: FileId, hdr: FileId, at: u32) {
        let site = Span::new(sm.loc(main, at), sm.loc(main, at + 1));
        sm.add_expansion(sm.loc(hdr, 0), 4, site, ExpansionKind::Embed).unwrap();
    }

    /// WP-5627: an inclusion query leaves the cross-file macro half alone,
    /// and that half, asked late or again after more expansions, answers as
    /// an index that never lagged behind.
    #[test]
    fn cross_file_macros_are_indexed_only_when_asked() {
        let (sm, eager) = (SourceManager::new(), SourceManager::new());
        let (main, hdr) = boundary_buffers(&sm);
        assert_eq!((main, hdr), boundary_buffers(&eager));
        let scanned = || sm.range_boundaries.cross_macros_scanned();
        // `eager` is asked after every entry, `sm` only by `agree`.
        let add = |f: &dyn Fn(&SourceManager)| {
            f(&sm);
            f(&eager);
            let _ = eager.has_cross_file_macro_in(eager.loc(main, 0), eager.loc(main, 100));
        };
        let agree = || {
            let mut hits = 0;
            for lo in 0..100 {
                for hi in lo..=100 {
                    let (l, h) = (sm.loc(main, lo), sm.loc(main, hi));
                    let macros = sm.has_cross_file_macro_in(l, h);
                    assert_eq!(macros, eager.has_cross_file_macro_in(l, h), "[{lo}, {hi})");
                    let sites = sm.has_inclusion_or_embed_in(l, h);
                    assert_eq!(sites, eager.has_inclusion_or_embed_in(l, h), "[{lo}, {hi})");
                    hits += u32::from(macros);
                }
            }
            hits
        };

        add(&|sm| add_cross_macro(sm, main, hdr, 70));
        add(&|sm| add_embed(sm, main, hdr, 50));
        add(&|sm| {
            sm.add_inclusion(hdr, sm.loc(main, 20)).unwrap();
        });
        assert!(sm.has_inclusion_or_embed_in(sm.loc(main, 50), sm.loc(main, 51)));
        assert!(sm.has_inclusion_or_embed_in(sm.loc(main, 20), sm.loc(main, 21)));
        assert!(!sm.has_inclusion_or_embed_in(sm.loc(main, 70), sm.loc(main, 71)));
        assert_eq!(scanned(), 0, "an inclusion query filled the cross-file macro lists");

        let first = agree();
        assert!(first > 0);
        assert_eq!(scanned(), 2);

        // Entries before and after the known ones; the inclusion half runs
        // ahead of the other one again.
        add(&|sm| add_cross_macro(sm, main, hdr, 80));
        add(&|sm| add_embed(sm, main, hdr, 10));
        assert!(sm.has_inclusion_or_embed_in(sm.loc(main, 10), sm.loc(main, 11)));
        add(&|sm| add_cross_macro(sm, main, hdr, 30));
        add(&|sm| {
            // Opened in `hdr`, closed in `main`.
            let at = Span::new(sm.loc(hdr, 1), sm.loc(main, 5));
            let name = Span::new(sm.loc(hdr, 1), sm.loc(hdr, 2));
            sm.add_expansion(sm.loc(hdr, 0), 5, at, ExpansionKind::Macro { name }).unwrap();
        });
        assert!(!sm.has_inclusion_or_embed_in(sm.loc(main, 30), sm.loc(main, 31)));
        assert_eq!(scanned(), 2, "an inclusion query filled the cross-file macro lists");
        assert!(agree() > first);
        assert_eq!(scanned(), 6);

        // A restored manager starts with both halves empty.
        let restored: SourceManager =
            kiln_snap::from_bytes(&kiln_snap::to_bytes(&sm)).expect("round trip");
        let at = |sm: &SourceManager, off| sm.loc(main, off);
        assert!(restored.has_inclusion_or_embed_in(at(&restored, 10), at(&restored, 11)));
        assert_eq!(restored.range_boundaries.cross_macros_scanned(), 0);
        for off in 0..100 {
            assert_eq!(
                restored.has_cross_file_macro_in(at(&restored, off), at(&restored, off + 1)),
                eager.has_cross_file_macro_in(at(&eager, off), at(&eager, off + 1)),
                "[{off}, {})",
                off + 1
            );
        }
    }

    /// WP-5627: readers on other threads see every entry added before they
    /// ask, in a sorted list. After each entry all of them ask at once, so
    /// one refreshes a half while the others test its cursors, and further
    /// entries are added meanwhile.
    #[test]
    fn boundary_halves_agree_across_threads() {
        const ROUNDS: u32 = 1000;
        const READERS: usize = 4;
        let sm = SourceManager::new();
        let main = sm.add_virtual("main.cpp", "m".repeat(8 * ROUNDS as usize)).unwrap();
        let hdr = sm.add_virtual("hdr.h", "hello".to_owned()).unwrap();
        // Round `i` sits at an offset that jumps back and forth.
        let at = |i: u32| (i * 7919 % ROUNDS) * 8;
        let together = std::sync::Barrier::new(READERS + 1);
        // A reader reports a panic too: unwinding would leave the others
        // waiting at the barrier.
        let wrong = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..READERS {
                s.spawn(|| {
                    for i in 0..ROUNDS {
                        together.wait();
                        // The macro is at `at(i)`, the `#embed` 2 further.
                        let ask = |i: u32, off: u32| {
                            let (lo, hi) = (at(i) + off, at(i) + off + 1);
                            let (lo, hi) = (sm.loc(main, lo), sm.loc(main, hi));
                            (
                                sm.has_cross_file_macro_in(lo, hi),
                                sm.has_inclusion_or_embed_in(lo, hi),
                            )
                        };
                        let hits = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            [i, i / 2].map(|i| (ask(i, 0), ask(i, 2)))
                        }));
                        if !hits.as_ref().is_ok_and(|h| *h == [((true, false), (false, true)); 2]) {
                            lock(&wrong).push((i, hits.ok()));
                        }
                        together.wait();
                    }
                });
            }
            for i in 0..ROUNDS {
                add_cross_macro(&sm, main, hdr, at(i));
                add_embed(&sm, main, hdr, at(i) + 2);
                together.wait();
                if i % 2 == 1 {
                    add_cross_macro(&sm, main, hdr, at(i) + 4);
                    add_embed(&sm, main, hdr, at(i) + 6);
                }
                together.wait();
            }
        });
        let wrong = wrong.into_inner().unwrap();
        assert!(wrong.is_empty(), "(round, answers): {:?}", wrong.first());
    }

    #[test]
    fn regular_load_checks_expected_text_and_keeps_recorded_locations() {
        let root =
            std::env::temp_dir().join(format!("kiln-sm-live-after-replay-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let disk = root.join("h.h");
        let old = "constexpr int n = 7;\n";
        let live = "constexpr int n = 8;\n";
        for text in [old, live] {
            fs::write(&disk, text).unwrap();
            let sm = SourceManager::new();
            sm.set_work_dir(WorkDir::at(&root).unwrap());
            let (recorded, back) =
                sm.load_regular_file_expecting(Path::new("h.h"), old.to_owned()).unwrap();
            assert!(back.is_none());
            let old_loc = sm.loc(recorded, 0);
            let loaded = sm.load_regular_file(Path::new("h.h")).unwrap();
            assert_eq!(recorded == loaded, old == text);
            assert_eq!(sm.original_file_id(loaded), recorded);
            assert_eq!(sm.text(loaded), text);
            assert_eq!(sm.text(recorded), old);
            assert_eq!(sm.offset_of(old_loc), Some((recorded, 0)));
            assert_eq!(sm.file_matches_disk(recorded), old == text);
            assert_eq!(sm.load_regular_file(Path::new("h.h")).unwrap(), loaded);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn file_matches_disk_enforces_path_identity_against_work_dir() {
        let root = std::env::temp_dir().join(format!("kiln-sm-path-id-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dir_a = root.join("a");
        let dir_b = root.join("b");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();

        let text_p = "int ok = 1;\n";
        let text_h = "int hh = 2;\n";
        let a_p = dir_a.join("p.cppm");
        let a_h = dir_a.join("h.h");
        fs::write(&a_p, text_p).unwrap();
        fs::write(&a_h, text_h).unwrap();
        // Byte-identical copies in `b/` have distinct inodes / canonical paths.
        fs::write(dir_b.join("p.cppm"), text_p).unwrap();
        fs::write(dir_b.join("h.h"), text_h).unwrap();

        // Importer in `b/` naming buffers by exporter-relative names fails closed.
        let sm_b = SourceManager::new();
        sm_b.set_work_dir(WorkDir::at(&dir_b).unwrap());
        let (p_b, back) =
            sm_b.load_regular_file_expecting_as("p.cppm", &a_p, text_p.to_owned()).unwrap();
        assert!(back.is_none());
        let LazyFile::Added(h_b) = sm_b.add_lazy_file(
            "./h.h",
            &a_h,
            text_h.len() as u32,
            content_hash(text_h.as_bytes()),
            None,
        ) else {
            panic!("expected LazyFile::Added");
        };
        assert_eq!(sm_b.text(h_b), text_h, "the recorded path has the expected bytes");
        assert!(!sm_b.file_loc_has_current_text(sm_b.loc(h_b, 0)));
        assert!(!sm_b.file_matches_disk(p_b), "ExpectedDisk with relative name in dir b");
        assert!(!sm_b.file_matches_disk(h_b), "Lazy with relative name in dir b");

        // Importer in `b/` naming buffers by absolute path succeeds.
        let (p_abs, _) = sm_b
            .load_regular_file_expecting_as(a_p.to_str().unwrap(), &a_p, text_p.to_owned())
            .unwrap();
        // `a_p` was already in `by_path` under `p_b`, so test a fresh manager.
        let _ = p_abs;
        let sm_b2 = SourceManager::new();
        sm_b2.set_work_dir(WorkDir::at(&dir_b).unwrap());
        let (p_abs2, _) = sm_b2
            .load_regular_file_expecting_as(a_p.to_str().unwrap(), &a_p, text_p.to_owned())
            .unwrap();
        let LazyFile::Added(h_abs2) = sm_b2.add_lazy_file(
            a_h.to_str().unwrap(),
            &a_h,
            text_h.len() as u32,
            content_hash(text_h.as_bytes()),
            None,
        ) else {
            panic!("expected LazyFile::Added");
        };
        assert!(sm_b2.file_loc_has_current_text(sm_b2.loc(h_abs2, 0)));
        assert!(sm_b2.file_matches_disk(p_abs2), "ExpectedDisk with absolute name");
        assert!(sm_b2.file_matches_disk(h_abs2), "Lazy with absolute name");

        // Importer in `a/` with relative names succeeds.
        let sm_a = SourceManager::new();
        sm_a.set_work_dir(WorkDir::at(&dir_a).unwrap());
        let (p_a, _) =
            sm_a.load_regular_file_expecting_as("p.cppm", &a_p, text_p.to_owned()).unwrap();
        let LazyFile::Added(h_a) = sm_a.add_lazy_file(
            "./h.h",
            &a_h,
            text_h.len() as u32,
            content_hash(text_h.as_bytes()),
            None,
        ) else {
            panic!("expected LazyFile::Added");
        };
        assert!(sm_a.file_matches_disk(p_a), "ExpectedDisk in exporter dir a");
        assert!(sm_a.file_matches_disk(h_a), "Lazy in exporter dir a");

        let _ = fs::remove_dir_all(&root);
    }

    /// WP-3941: a PCH snapshot restores an `Origin::Disk` buffer loaded by
    /// relative path as `Origin::Lazy { relative path }`. Resolving that lazy
    /// buffer must join the path against `SourceManager::work_dir`, matching
    /// `same_disk_file` — never against the process's current directory.
    #[test]
    fn snapshot_lazy_relative_path_resolves_against_work_dir() {
        let root = std::env::temp_dir().join(format!("kiln-sm-snap-wd-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dir_a = root.join("a");
        let dir_b = root.join("b");
        fs::create_dir_all(dir_a.join("sub")).unwrap();
        fs::create_dir_all(dir_b.join("sub")).unwrap();

        // 1. A relative path that does not exist in the process cwd: resolves
        // against `work_dir` in `a/`, and rejects mismatched contents in `b/`.
        let rel = Path::new("sub/header.h");
        let text_a = "int from_dir_a = 1;\n";
        let text_b = "int from_dir_b = 2;\n";
        fs::write(dir_a.join(rel), text_a).unwrap();
        fs::write(dir_b.join(rel), text_b).unwrap();

        let sm_build = SourceManager::new();
        sm_build.set_work_dir(WorkDir::at(&dir_a).unwrap());
        let id = sm_build.load_regular_file(rel).unwrap();

        let bytes = kiln_snap::to_bytes(&sm_build);

        // Restore with matching `work_dir` (`dir_a`): reads `dir_a/sub/header.h`
        // even though the process cwd has no `sub/header.h`.
        let sm_a: SourceManager = kiln_snap::from_bytes(&bytes).unwrap();
        sm_a.set_work_dir(WorkDir::at(&dir_a).unwrap());
        assert!(sm_a.file_matches_disk(id), "lazy relative path resolves under work_dir a");
        assert_eq!(sm_a.text(id), text_a);
        assert_eq!(sm_a.loaded_file(rel), Some(id), "by_path rebuilt for work_dir a");

        // Restore with a different `work_dir` (`dir_b`, different content):
        // must not match disk and must remain unavailable.
        let sm_b: SourceManager = kiln_snap::from_bytes(&bytes).unwrap();
        sm_b.set_work_dir(WorkDir::at(&dir_b).unwrap());
        assert!(!sm_b.file_matches_disk(id), "different content in work_dir b");
        assert!(sm_b.line_col(sm_b.loc(id, 0)).is_none(), "unavailable in work_dir b");

        // 2. A relative path that DOES exist in the process cwd with the exact
        // same bytes as `dir_a`, while `dir_b` holds different bytes: before
        // WP-3941, `resolve_lazy` opened the process-cwd copy (matching the
        // hash) while `same_disk_file` compared `dir_b/Cargo.toml` with itself,
        // producing a false `true` from `file_matches_disk` and returning the
        // process-cwd bytes for `dir_b`.
        let cwd_rel = Path::new("Cargo.toml");
        if let Ok(cwd_bytes) = fs::read(cwd_rel) {
            fs::write(dir_a.join(cwd_rel), &cwd_bytes).unwrap();
            fs::write(dir_b.join(cwd_rel), b"# different content in dir_b\n").unwrap();

            let sm_cwd_build = SourceManager::new();
            sm_cwd_build.set_work_dir(WorkDir::at(&dir_a).unwrap());
            let cid = sm_cwd_build.load_regular_file(cwd_rel).unwrap();

            let cbytes = kiln_snap::to_bytes(&sm_cwd_build);

            let sm_cwd_b: SourceManager = kiln_snap::from_bytes(&cbytes).unwrap();
            sm_cwd_b.set_work_dir(WorkDir::at(&dir_b).unwrap());
            assert!(
                !sm_cwd_b.file_matches_disk(cid),
                "must not validate against process cwd when work_dir b differs"
            );
            assert!(
                sm_cwd_b.line_col(sm_cwd_b.loc(cid, 0)).is_none(),
                "must be unavailable under work_dir b, not resolved from process cwd"
            );

            let sm_cwd_a: SourceManager = kiln_snap::from_bytes(&cbytes).unwrap();
            sm_cwd_a.set_work_dir(WorkDir::at(&dir_a).unwrap());
            assert!(sm_cwd_a.file_matches_disk(cid), "resolves against work_dir a");
            assert_eq!(sm_cwd_a.text(cid).as_bytes(), cwd_bytes.as_slice());
        }

        let _ = fs::remove_dir_all(&root);
    }

    /// WP-3941: `set_work_dir` skips the `by_path` rebuild when it is a no-op
    /// (`WorkDir::process()` or a manager with no relative disk paths), and
    /// still rebuilds when installing a fixed directory on a manager holding
    /// a relative disk path.
    #[test]
    fn set_work_dir_skips_noop_by_path_rebuild() {
        let root = std::env::temp_dir().join(format!("kiln-sm-wd-noop-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let dir_a = root.join("a");
        let dir_b = root.join("b");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();

        let sentinel = FileKey::Canonical(Arc::from(Path::new("__kiln_sentinel__")));
        let sentinel_id = FileId(u32::MAX);

        // 1. Restored manager with only an absolute disk path + virtual buffer:
        //    both `WorkDir::process()` and a fixed `WorkDir::at(&dir_b)` are
        //    no-ops for `by_path`.
        let abs_path = dir_a.join("abs.h");
        fs::write(&abs_path, "int abs_v = 1;\n").unwrap();
        let sm_abs_build = SourceManager::new();
        let abs_id = sm_abs_build.load_regular_file(&abs_path).unwrap();
        let _ = sm_abs_build.add_virtual("<built-in>", "int v = 0;\n".to_owned()).unwrap();
        let abs_bytes = kiln_snap::to_bytes(&sm_abs_build);

        let sm_proc: SourceManager = kiln_snap::from_bytes(&abs_bytes).unwrap();
        lock(&sm_proc.by_path).insert(&FileIdentity::single(sentinel.clone()), sentinel_id);
        sm_proc.set_work_dir(WorkDir::process());
        assert!(
            lock(&sm_proc.by_path).aliases.keys.contains_key(&sentinel),
            "WorkDir::process() must not rebuild by_path"
        );
        assert_eq!(sm_proc.loaded_file(&abs_path), Some(abs_id));

        let sm_fixed_abs: SourceManager = kiln_snap::from_bytes(&abs_bytes).unwrap();
        lock(&sm_fixed_abs.by_path).insert(&FileIdentity::single(sentinel.clone()), sentinel_id);
        sm_fixed_abs.set_work_dir(WorkDir::at(&dir_b).unwrap());
        assert!(
            lock(&sm_fixed_abs.by_path).aliases.keys.contains_key(&sentinel),
            "fixed WorkDir with only absolute/virtual entries must not rebuild by_path"
        );
        assert_eq!(sm_fixed_abs.loaded_file(&abs_path), Some(abs_id));

        // 2. Restored manager with a relative disk path:
        //    - `WorkDir::process()` is a no-op and still locks `work_dir` so a
        //      subsequent `set_work_dir` has no effect.
        //    - `WorkDir::at(&dir_a)` rebuilds `by_path` against `dir_a`.
        let rel = Path::new("rel.h");
        fs::write(dir_a.join(rel), "int rel_v = 2;\n").unwrap();
        let sm_rel_build = SourceManager::new();
        sm_rel_build.set_work_dir(WorkDir::at(&dir_a).unwrap());
        let rel_id = sm_rel_build.load_regular_file(rel).unwrap();
        let rel_bytes = kiln_snap::to_bytes(&sm_rel_build);

        let sm_rel_proc: SourceManager = kiln_snap::from_bytes(&rel_bytes).unwrap();
        lock(&sm_rel_proc.by_path).insert(&FileIdentity::single(sentinel.clone()), sentinel_id);
        sm_rel_proc.set_work_dir(WorkDir::process());
        assert!(
            lock(&sm_rel_proc.by_path).aliases.keys.contains_key(&sentinel),
            "WorkDir::process() must not rebuild by_path even with relative paths"
        );
        // Second call must have no effect (first call locked `work_dir`).
        sm_rel_proc.set_work_dir(WorkDir::at(&dir_a).unwrap());
        assert!(
            lock(&sm_rel_proc.by_path).aliases.keys.contains_key(&sentinel),
            "second set_work_dir call must be ignored"
        );
        assert_eq!(sm_rel_proc.work_dir(), &WorkDir::process());

        let sm_rel_fixed: SourceManager = kiln_snap::from_bytes(&rel_bytes).unwrap();
        lock(&sm_rel_fixed.by_path).insert(&FileIdentity::single(sentinel.clone()), sentinel_id);
        sm_rel_fixed.set_work_dir(WorkDir::at(&dir_a).unwrap());
        assert!(
            !lock(&sm_rel_fixed.by_path).aliases.keys.contains_key(&sentinel),
            "fixed WorkDir with a relative path must rebuild by_path"
        );
        assert_eq!(sm_rel_fixed.loaded_file(rel), Some(rel_id));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn identify_regular_file_uses_zero_loc_space_and_promotes_in_place() {
        let dir = std::env::temp_dir().join(format!("kiln-sm-identify-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();

        let a_path = dir.join("a.h");
        let a_alt = dir.join("sub").join("..").join("a.h");
        let b_path = dir.join("b.h");
        let bin_path = dir.join("bin.dat");
        let ov_replaced = dir.join("ov_rep.h");
        let ov_created = dir.join("ov_new.h");
        let ov_deleted = dir.join("ov_rem.h");
        fs::write(&a_path, "int a = 1;\n").unwrap();
        fs::write(&b_path, "int b = 2;\n").unwrap();
        fs::write(&bin_path, vec![0xFFu8; 4096]).unwrap();
        fs::write(&ov_replaced, "int disk;\n").unwrap();
        fs::write(&ov_deleted, "int gone;\n").unwrap();

        let loader_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c1 = Arc::clone(&loader_calls);
        let c2 = Arc::clone(&loader_calls);
        let mut ov = Overlay::new();
        ov.replace_with(
            &ov_replaced,
            Box::new(move || {
                c1.fetch_add(1, Ordering::SeqCst);
                Ok(Arc::from(b"int replaced;\n".as_slice()))
            }),
        )
        .unwrap();
        ov.create_with(
            &ov_created,
            Box::new(move || {
                c2.fetch_add(1, Ordering::SeqCst);
                Ok(Arc::from(b"int created;\n".as_slice()))
            }),
        )
        .unwrap();
        ov.remove(&ov_deleted).unwrap();

        let sm = SourceManager::new();
        sm.set_overlay(Arc::new(ov));

        // 1. Identify-only uses 0 loc space, does not read, and does not invoke overlay loaders.
        assert_eq!(sm.file_loc_space_used(), 0);
        let bin_id = sm.identify_regular_file(&bin_path).unwrap();
        assert_eq!(sm.file_loc_space_used(), 0);
        assert_eq!(sm.file_origin(bin_id), FileOrigin::Identified);
        assert!(!sm.is_loaded(bin_id));
        assert_eq!(sm.loaded_file(&bin_path), None);
        assert_eq!(sm.original_bytes(bin_id), None);
        assert_eq!(sm.shared_original_bytes(bin_id), None);
        assert_eq!(sm.file_span(bin_id), Span::INVALID);
        // Repeat identify returns the exact same FileId.
        assert_eq!(sm.identify_regular_file(&bin_path).unwrap(), bin_id);

        // 2. Identify via alternate spelling, load another file, then promote via canonical spelling:
        //    shares exact FileId AND adopts live load's name!
        let a_id = sm.identify_regular_file(&a_alt).unwrap();
        assert_eq!(sm.file_loc_space_used(), 0);
        assert_eq!(sm.file_name(a_id), a_alt.to_string_lossy());
        let b_id = sm.load_regular_file(&b_path).unwrap();
        assert_ne!(a_id, b_id);
        let loc_after_b = sm.file_loc_space_used();
        assert!(loc_after_b > 0);
        let a_loaded = sm.load_regular_file(&a_path).unwrap();
        assert_eq!(a_loaded, a_id);
        assert!(sm.is_loaded(a_id));
        assert_eq!(sm.file_origin(a_id), FileOrigin::Disk);
        assert_eq!(sm.file_name(a_id), a_path.to_string_lossy());
        assert_eq!(sm.text(a_id), "int a = 1;\n");
        assert_eq!(sm.loaded_file(&a_path), Some(a_id));
        // Reverse order: identify after load returns the same FileId with zero loc space change.
        let loc_after_a = sm.file_loc_space_used();
        assert_eq!(sm.identify_regular_file(&b_path).unwrap(), b_id);
        assert_eq!(sm.file_loc_space_used(), loc_after_a);

        // 3. Overlay: identify does not invoke lazy loaders, removed returns NotFound,
        //    later load promotes the exact same FileId to FileOrigin::Overlay!
        let rep_id = sm.identify_regular_file(&ov_replaced).unwrap();
        let new_id = sm.identify_regular_file(&ov_created).unwrap();
        assert!(sm.identify_regular_file(&ov_deleted).is_err());
        assert_eq!(loader_calls.load(Ordering::SeqCst), 0);
        assert_eq!(sm.file_loc_space_used(), loc_after_a);

        assert_eq!(sm.load_regular_file(&ov_replaced).unwrap(), rep_id);
        assert_eq!(sm.load_regular_file(&ov_created).unwrap(), new_id);
        assert_eq!(loader_calls.load(Ordering::SeqCst), 2);
        assert_eq!(sm.file_origin(rep_id), FileOrigin::Overlay);
        assert_eq!(sm.file_origin(new_id), FileOrigin::Overlay);
        assert_eq!(sm.text(rep_id), "int replaced;\n");
        assert_eq!(sm.text(new_id), "int created;\n");

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn inode_drift_preserves_file_identity_across_loads_and_restore() {
        let dir = std::env::temp_dir().join(format!("kiln-sm-inode-drift-{}", std::process::id()));
        fs::create_dir_all(dir.join("sub")).unwrap();
        let path = dir.join("header.h");
        let other_spelling = dir.join("sub/../header.h");
        let symlink = dir.join("link.h");
        let text = "int header;\n";
        fs::write(&path, text).unwrap();
        std::os::unix::fs::symlink("header.h", &symlink).unwrap();
        // Every call gets real filesystem metadata with a fresh inode
        // value, simulating inode drift through a virtiofs mount.
        INODE_PROBE.set(Some(1));
        let sm = SourceManager::new();
        let identified = sm.identify_regular_file(&other_spelling).unwrap();
        let first = sm.load_regular_file(&path).unwrap();
        let first_inode = lock(&sm.by_path).canonical.files[path.as_os_str()].inode;
        let again = sm.load_regular_file(&path).unwrap();
        let next_inode = lock(&sm.by_path).canonical.files[path.as_os_str()].inode;
        let via_link = sm.load_regular_file(&symlink).unwrap();
        let found = sm.loaded_file(&other_spelling);
        let snapshot = kiln_snap::to_bytes(&sm);
        let restored: SourceManager = kiln_snap::from_bytes(&snapshot).unwrap();
        let restored_file = restored.load_regular_file(&symlink).unwrap();
        let matches_disk = restored.file_matches_disk(first);
        let expected = SourceManager::new();
        let (expected_file, returned) = expected
            .load_regular_file_expecting_as(symlink.to_str().unwrap(), &path, text.to_owned())
            .unwrap();
        let expected_matches_disk = expected.file_matches_disk(expected_file);
        let probes = INODE_PROBE.replace(None).unwrap();
        fs::remove_dir_all(&dir).unwrap();

        assert!(probes > 6, "the seam must inject multiple inode values");
        assert_ne!(first_inode, next_inode, "the cached spelling observes the drift");
        assert_eq!(first, identified, "a load must promote the identified file");
        assert_eq!(again, first, "repeat loads must reuse the existing file");
        assert_eq!(via_link, first, "a symlink names the same canonical file");
        assert_eq!(found, Some(first));
        assert_eq!(restored_file, first, "a restored file keeps its identity");
        assert!(matches_disk, "disk verification must accept the same file");
        assert!(returned.is_none());
        assert!(expected_matches_disk, "verification can use a different spelling");
        assert_eq!(sm.file_name(first), path.to_string_lossy(), "keep the first load spelling");
        assert_eq!(sm.file_ids().count(), 1);
        assert_eq!(restored.file_ids().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn replacing_a_stale_lazy_file_updates_registered_hard_links() {
        let dir = std::env::temp_dir().join(format!("kiln-sm-lazy-alias-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("header.h");
        let alias = dir.join("hard-link.h");
        let old_text = "int a;\n";
        let new_text = "int b;\n";
        fs::write(&path, new_text).unwrap();
        fs::hard_link(&path, &alias).unwrap();

        let sm = SourceManager::new();
        let LazyFile::Added(lazy) = sm.add_lazy_file(
            path.to_str().unwrap(),
            &path,
            old_text.len() as u32,
            content_hash(old_text.as_bytes()),
            Some(Box::new(move || Some(old_text.to_owned()))),
        ) else {
            panic!("expected lazy buffer");
        };
        assert_eq!(sm.loaded_file(&alias), Some(lazy));
        assert_eq!(sm.text(lazy), old_text);
        assert!(!sm.file_matches_disk(lazy));

        let current = sm.load_regular_file(&path).unwrap();
        // The alias already joined the physical file's group. A new
        // inode observation must not revive its stale buffer.
        INODE_PROBE.set(Some(1));
        let via_alias = sm.load_regular_file(&alias).unwrap();
        INODE_PROBE.set(None);
        fs::remove_dir_all(&dir).unwrap();

        assert_ne!(current, lazy);
        assert_eq!(via_alias, current);
        assert_eq!(sm.text(lazy), old_text);
        assert_eq!(sm.text(current), new_text);
        assert_eq!(sm.file_ids().count(), 2);
    }

    #[test]
    fn conflicting_inode_stops_serving_as_an_alias() {
        let mut index = FileIndex::default();
        let identity = |path: &str, ino| FileIdentity {
            primary: FileKey::Canonical(Path::new(path).into()),
            alias: Some(FileKey::Unique(1, ino)),
        };
        let a = FileId(0);
        let b = FileId(1);
        index.insert(&identity("/a.h", 101), a);
        index.insert(&identity("/b.h", 102), b);

        // The files were independently known when b's metadata began
        // reporting the inode already assigned to a.
        assert_eq!(index.get(&identity("/b.h", 101)), Some(b));
        assert_eq!(index.get(&identity("/alias-of-a.h", 101)), None);
        assert_eq!(index.get(&identity("/a.h", 101)), Some(a));
        assert_eq!(index.get(&identity("/b.h", 101)), Some(b));
        assert_eq!(index.get(&identity("/alias-of-b.h", 102)), Some(b));
        index.insert(&identity("/c.h", 101), FileId(2));
        assert_eq!(index.get(&identity("/still-unknown.h", 101)), None);
    }

    #[cfg(unix)]
    #[test]
    fn overlay_resolution_survives_inode_drift() {
        use crate::EntryState::{Created, Removed, Replaced};

        let root =
            std::env::temp_dir().join(format!("kiln-sm-overlay-drift-{}", std::process::id()));
        let real = root.join("real");
        let through = root.join("through");
        fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink("real", &through).unwrap();
        let replaced = real.join("replace.h");
        let removed = real.join("remove.h");
        fs::write(&replaced, "original\n").unwrap();
        fs::write(&removed, "removed\n").unwrap();

        let mut overlay = Overlay::new();
        INODE_PROBE.set(Some(1));
        overlay.replace(&replaced, Arc::from(b"replacement\n".as_slice())).unwrap();
        overlay.remove(&removed).unwrap();
        overlay.create(&real.join("new/created.h"), Arc::from(b"created\n".as_slice())).unwrap();
        let replaced_alias = through.join("replace.h");
        let removed_alias = through.join("remove.h");
        let created_alias = through.join("new/created.h");
        let report = [
            overlay.state(&replaced_alias),
            overlay.state(&removed_alias),
            overlay.state(&created_alias),
        ];
        let mut dirs = DirCache::default();
        let created_dirs = overlay.created_in(&through, &mut dirs);
        let visible = overlay.bytes_of(&replaced_alias, &fs::metadata(&replaced_alias).unwrap());
        let sm = SourceManager::new();
        sm.set_overlay(Arc::new(overlay.clone()));
        let id = sm.identify_regular_file(&replaced_alias);
        let loaded = sm.load_regular_file(&replaced);
        let absent = sm.load_regular_file(&removed_alias);
        let new = sm.load_regular_file(&created_alias);
        INODE_PROBE.set(None);
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(report, [Some(Replaced), Some(Removed), Some(Created)]);
        assert_eq!(created_dirs, [std::ffi::OsStr::new("new")]);
        assert_eq!(visible.unwrap().unwrap().as_ref(), b"replacement\n");
        let id = id.unwrap();
        assert_eq!(loaded.unwrap(), id);
        assert_eq!(sm.text(id), "replacement\n");
        assert_eq!(sm.file_origin(id), FileOrigin::Overlay);
        assert!(absent.is_err());
        assert_eq!(sm.text(new.unwrap()), "created\n");
    }

    #[cfg(unix)]
    #[test]
    fn directory_symlink_retarget_refreshes_existing_and_new_headers() {
        let root = std::env::temp_dir().join(format!("kiln-sm-retarget-{}", std::process::id()));
        let old = root.join("old");
        let new = root.join("new");
        let alias = root.join("include");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir(&new).unwrap();
        fs::write(old.join("x.h"), "old x\n").unwrap();
        fs::write(new.join("x.h"), "new x\n").unwrap();
        fs::write(old.join("y.h"), "old y\n").unwrap();
        fs::write(new.join("y.h"), "new y\n").unwrap();
        std::os::unix::fs::symlink("old", &alias).unwrap();

        let mut overlay = Overlay::new();
        overlay.replace(&old.join("y.h"), Arc::from(b"old overlay\n".as_slice())).unwrap();
        overlay.replace(&new.join("y.h"), Arc::from(b"new overlay\n".as_slice())).unwrap();
        let sm = SourceManager::new();
        sm.set_overlay(Arc::new(overlay));
        let first = sm.load_regular_file(&alias.join("x.h")).unwrap();
        std::os::unix::fs::symlink("new", root.join("replacement")).unwrap();
        fs::rename(root.join("replacement"), &alias).unwrap();
        let loaded_x = sm.load_regular_file(&alias.join("x.h")).unwrap();
        let identified_y = sm.identify_regular_file(&alias.join("y.h")).unwrap();
        let loaded_y = sm.load_regular_file(&alias.join("y.h")).unwrap();
        let direct_x = sm.loaded_file(&new.join("x.h"));
        let direct_y = sm.loaded_file(&new.join("y.h"));
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(sm.text(first), "old x\n");
        assert_eq!(sm.text(loaded_x), "new x\n");
        assert_eq!(Some(loaded_x), direct_x);
        assert_eq!(loaded_y, identified_y);
        assert_eq!(sm.text(loaded_y), "new overlay\n");
        assert_eq!(Some(loaded_y), direct_y);
    }

    #[test]
    fn canonical_case_aliases_require_one_actual_entry() {
        let root =
            std::env::temp_dir().join(format!("kiln-sm-case-entries-{}", std::process::id()));
        let lower = root.join("headers");
        let upper = root.join("HEADERS");
        fs::create_dir_all(&lower).unwrap();
        fs::write(lower.join("file.h"), "lower\n").unwrap();
        let is_alias = upper.exists();
        if !is_alias {
            fs::create_dir(&upper).unwrap();
            fs::write(upper.join("FILE.H"), "upper\n").unwrap();
        }
        let lower_file = lower.join("file.h");
        let upper_file = upper.join("FILE.H");
        let sm = SourceManager::new();
        let first = sm.load_regular_file(&lower_file).unwrap();
        let second = sm.load_regular_file(&upper_file).unwrap();
        let mut overlay = Overlay::new();
        overlay.replace(&lower_file, Arc::from(b"replaced\n".as_slice())).unwrap();
        overlay.create(&lower.join("created.h"), Arc::from(b"created\n".as_slice())).unwrap();
        assert_eq!(first == second, is_alias);
        assert_eq!(overlay.contains(&upper_file), is_alias);
        assert_eq!(overlay.contains(&upper.join("created.h")), is_alias);
        fs::remove_dir_all(&root).unwrap();
    }
}
