//! Compiled bytes (WP-5535, `spec/pp.md` "Compiled bytes"): which bytes of a
//! source file this translation unit compiled ([`PpRecord::compiled`] and
//! [`PpRecord::compiled_in`]).
//!
//! Safety guarantees:
//! - **K1 (no wrong `Yes`).** A `Yes` rests on positive evidence written while
//!   preprocessing (delivered runs, executed directive rows, live expansion
//!   rows), never on the absence of a row alone.
//! - **K2 (`No` is closed).** `No` is returned only when the record shows
//!   every copy and every consumer of the text and none counts.
//! - **K3 (bytes of no token).** White space, comments, line splices, and line
//!   terminators follow the attribution table in `spec/pp.md`.
//! - **K4 (`-E`).** A preprocess-only run answers `Yes` only where the full
//!   front end answers `Yes`; when text-mode preprocessing leaves a non-header
//!   module or import directive as text, `has_text_module_directive()` makes
//!   the record answer whole-unit `Unknown { Record }`.

use std::fmt::Write as _;
use std::ops::{ControlFlow, Range};
use std::sync::{Arc, PoisonError};

use kiln_lex::Punct;
use kiln_source::{FileId, FileOrigin, Loc, SourceManager};

use super::carried::Carried;
use super::fates::{
    Ctx, DIR, DirLineKind, Fate, FateIndex, GNU_COMMA, IN_VA_OPT, MOD_DIR_HAS_ATTRS, OPERATOR,
    PRAGMA_OP_DISP_SHIFT, PRAGMA_OP_UNUSED_TEXT, PragmaDisposition, TOP, WalkSink, decode_dir_info,
    for_each_body_class,
};
use super::{
    CondIx, CondKind, CondOutcome, DefIx, DefSource, EntryKind, ExpFlags, ExpIx, IX_MASK,
    IncContext, IncIx, IncOutcome, MadeKind, ParamUse, PpRecord, RecordFlags,
};
use crate::Builtin;
use crate::macros::MacroDef;

/// Maximum number of walk/liveness steps per token evaluation before failing
/// closed with [`NotKnown::Unrecorded`].
const STEP_BUDGET: u32 = 4096;

/// Maximum recursion depth for nested invocation liveness checks.
const MAX_LIVENESS_DEPTH: usize = 32;

#[cfg(test)]
thread_local! {
    /// Boundary steps taken by [`PpRecord::compiled`] / [`PpRecord::compiled_in`]
    /// on this thread (for cost / scaling tests).
    static COMPILED_BOUNDARY_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Walk / liveness steps taken during compiled-bytes evaluation on this thread.
    static COMPILED_EVAL_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether a translation unit compiled a byte range of a source file
/// ([`PpRecord::compiled`], [`PpRecord::compiled_in`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Compiled {
    /// Every byte of the range is compiled.
    Yes,
    /// At least one byte of the range is provably not compiled; `at` is the
    /// first byte in the range whose answer is not `Yes`.
    No {
        /// Byte offset in the file's text of the first non-`Yes` byte.
        at: u32,
        /// Why that byte is not compiled.
        why: NotCompiled,
    },
    /// The record cannot establish that every byte of the range is compiled;
    /// `at` is the first byte in the range whose answer is not `Yes`.
    Unknown {
        /// Byte offset in the file's text of the first non-`Yes` byte.
        at: u32,
        /// Why that byte's status is unknown.
        why: NotKnown,
    },
}

/// One entered instance of a source file ([`PpRecord::compiled_in`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Instance {
    /// The translation unit's main file.
    Main,
    /// An inclusion whose outcome is [`IncOutcome::Entered`].
    Inclusion(IncIx),
}

/// Why a byte is provably not compiled (closed enum; `spec/pp.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NotCompiled {
    /// The unit has no entered instance of the file.
    NotEntered,
    /// The byte is in a conditional group that was not taken.
    Skipped,
    /// The byte is in the operand of an `#elif`, `#elifdef`, or `#elifndef`
    /// whose condition was never evaluated.
    NotEvaluated,
    /// The byte is in the replacement list of a `#define` that was never
    /// expanded.
    NotExpanded,
    /// Every copy of the token was dropped.
    Dropped,
    /// The preprocessor itself discarded the text (`#else`/`#endif` trailing
    /// tokens, or a pragma recognized and discarded by the preprocessor).
    Ignored,
}

impl NotCompiled {
    /// Stable variant spelling for dumps.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotEntered => "NotEntered",
            Self::Skipped => "Skipped",
            Self::NotEvaluated => "NotEvaluated",
            Self::NotExpanded => "NotExpanded",
            Self::Dropped => "Dropped",
            Self::Ignored => "Ignored",
        }
    }
}

/// Why a byte's compiled status is unknown (closed enum; `spec/pp.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NotKnown {
    /// The record cannot answer for any range (`Structure` scope, `TRUNCATED`,
    /// `LOC_SPACE_EXHAUSTED`, preprocessing error, early stop, client
    /// discarded delivered tokens without a bounded range, or text-mode
    /// preprocessing recognized a module/import directive left as text).
    Record,
    /// The range cannot be asked (not a source file buffer, unclean load
    /// report, out-of-bounds range, or unentered instance).
    Buffer,
    /// The text belonged to a restored prefix (PCH) or an imported module.
    Prefix,
    /// Running text of a file entered by `-imacros` (or included from one).
    Discarded,
    /// An open fate list (`Fate::Unrecorded`), step budget exceeded, or an
    /// unverified directive head on a non-`Yes` directive line.
    Unrecorded,
    /// Operand of a pragma (or `#ident`/`#sccs`) passed on to the client.
    PassedOn,
    /// Directive operand that was parsed and may not have been used, or a
    /// builtin pragma handler that reported no effect.
    Operand,
    /// Byte lies in a bounded file byte range recorded in
    /// [`PpRecord::client_skipped`] where the parser skipped delivered tokens
    /// unparsed on valid code (e.g. unknown or ignored attribute arguments).
    ClientSkipped,
    /// No recorded token can answer for the position (empty argument expansion
    /// result, empty argument of a used parameter, or a replacement-list
    /// parameter position whose first substituted token does not count).
    NoToken,
}

impl NotKnown {
    /// Stable variant spelling for dumps.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Record => "Record",
            Self::Buffer => "Buffer",
            Self::Prefix => "Prefix",
            Self::Discarded => "Discarded",
            Self::Unrecorded => "Unrecorded",
            Self::PassedOn => "PassedOn",
            Self::Operand => "Operand",
            Self::ClientSkipped => "ClientSkipped",
            Self::NoToken => "NoToken",
        }
    }
}

/// Single-byte answer before attaching an offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ByteAns {
    Yes,
    No(NotCompiled),
    Unknown(NotKnown),
}

impl ByteAns {
    fn to_compiled(self, at: u32) -> Compiled {
        match self {
            Self::Yes => Compiled::Yes,
            Self::No(why) => Compiled::No { at, why },
            Self::Unknown(why) => Compiled::Unknown { at, why },
        }
    }

    fn to_fate_outcome(self) -> FateOutcome {
        match self {
            Self::Yes => FateOutcome::Counts,
            Self::No(_) => FateOutcome::NotCounts,
            Self::Unknown(why) => FateOutcome::Open(why),
        }
    }
}

/// Three-valued outcome of following fates or checking liveness (2.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FateOutcome {
    Counts,
    NotCounts,
    Open(NotKnown),
}

impl FateOutcome {
    fn to_byte_ans(self) -> ByteAns {
        match self {
            Self::Counts => ByteAns::Yes,
            Self::NotCounts => ByteAns::No(NotCompiled::Dropped),
            Self::Open(why) => ByteAns::Unknown(why),
        }
    }
}

/// Classification of an entered instance (2.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InstKind {
    Normal,
    Prefix,
    Discarded,
}

/// An invocation span in a file (`TOP` or `DIR` stream) that can contain
/// non-`Yes` argument tokens or a `_Pragma` operand.
#[derive(Clone, Copy, Debug)]
struct InvSpan {
    lo: Loc,
    hi: Loc,
    exp: u32,
    /// Slice in `CompiledIndex::inv_puncts`: file punctuation `(`, `,`..., `)`
    /// of this invocation in ascending location order.
    punct_lo: u32,
    punct_hi: u32,
}

/// Lazy index built on the first [`PpRecord::compiled`] / [`PpRecord::compiled_in`]
/// query so `fates`-only callers pay zero time and zero memory.
#[derive(Debug, Default)]
pub(super) struct CompiledIndex {
    key: [usize; 15],
    /// Entered instances sorted by `(FileId, rank)` where `Main` precedes every
    /// `Inclusion(i)` in inclusion order.
    file_instances: Vec<(FileId, Instance)>,
    /// Per `IncIx`: `Prefix`, `Discarded`, or `Normal`.
    inc_kind: Vec<InstKind>,
    /// Sorted `(hash, end, dir_info)` for `#`-directive lines.
    dir_facts: Vec<(Loc, Loc, u8)>,
    /// Sorted `(lo, end, flags)` for module/import directives not in `runs`.
    mod_dirs: Vec<(Loc, Loc, u8)>,
    /// Sorted, merged, non-overlapping `(lo, end)` bounded valid-code parser skips.
    client_skipped: Vec<(Loc, Loc)>,
    /// Sorted `(exp, packed_u32)` for `_Pragma` dispositions and unused-text bits.
    pragma_op_info: Vec<(u32, u32)>,
    /// CSR of non-`InvalidPaste` made entry bases per expansion:
    /// `exp_mades[exp_made_off[e]..exp_made_off[e + 1]]`.
    exp_made_off: Vec<u32>,
    exp_mades: Vec<Loc>,
    /// Sorted `(hash, CondIx)` for O(log n) conditional lookup on `#`-directive lines.
    cond_by_hash: Vec<(Loc, u32)>,
    /// Sorted, merged, non-overlapping skipped-group spans `(lo_after_term, hi_hash)`.
    skipped_groups: Vec<(Loc, Loc)>,
    /// Sorted `(hash, DefIx)` for file `#define` directives.
    def_by_hash: Vec<(Loc, u32)>,
    /// Disjoint outermost `TOP` function-like / `_Pragma` invocations with file tokens.
    top_invocations: Vec<InvSpan>,
    /// Disjoint outermost `DIR` function-like / `_Pragma` invocations with file tokens.
    dir_invocations: Vec<InvSpan>,
    /// Flat storage of file punctuation locations for `top_invocations` and `dir_invocations`.
    inv_puncts: Vec<Loc>,
    /// Sorted `(punct_loc, exp)` for every `(` or `,` (NOT `)`) of every
    /// function-like or `_Pragma` invocation, used for nested A14/A16 inside arguments.
    open_puncts: Vec<(Loc, u32)>,
}

impl CompiledIndex {
    pub(super) fn bytes(&self) -> usize {
        use std::mem::size_of;
        size_of::<Self>()
            + self.file_instances.capacity() * size_of::<(FileId, Instance)>()
            + self.inc_kind.capacity() * size_of::<InstKind>()
            + self.dir_facts.capacity() * size_of::<(Loc, Loc, u8)>()
            + self.mod_dirs.capacity() * size_of::<(Loc, Loc, u8)>()
            + self.client_skipped.capacity() * size_of::<(Loc, Loc)>()
            + self.pragma_op_info.capacity() * size_of::<(u32, u32)>()
            + self.exp_made_off.capacity() * size_of::<u32>()
            + self.exp_mades.capacity() * size_of::<Loc>()
            + self.cond_by_hash.capacity() * size_of::<(Loc, u32)>()
            + self.skipped_groups.capacity() * size_of::<(Loc, Loc)>()
            + self.def_by_hash.capacity() * size_of::<(Loc, u32)>()
            + (self.top_invocations.capacity() + self.dir_invocations.capacity())
                * size_of::<InvSpan>()
            + self.inv_puncts.capacity() * size_of::<Loc>()
            + self.open_puncts.capacity() * size_of::<(Loc, u32)>()
    }

    fn instances_for(&self, file: FileId) -> &[(FileId, Instance)] {
        let lo = self.file_instances.partition_point(|&(f, _)| f < file);
        let hi = lo + self.file_instances[lo..].iter().take_while(|&&(f, _)| f == file).count();
        &self.file_instances[lo..hi]
    }

    fn inst_kind(&self, inst: Instance) -> InstKind {
        match inst {
            Instance::Main => InstKind::Normal,
            Instance::Inclusion(i) => {
                self.inc_kind.get(i.index()).copied().unwrap_or(InstKind::Normal)
            }
        }
    }

    fn dir_at(&self, l: Loc) -> Option<(Loc, Loc, u8)> {
        let i = self.dir_facts.partition_point(|&(h, _, _)| h <= l);
        let &(h, end, info) = self.dir_facts.get(i.checked_sub(1)?)?;
        (l <= end).then_some((h, end, info))
    }

    fn mod_dir_at(&self, l: Loc) -> Option<(Loc, Loc, u8)> {
        let i = self.mod_dirs.partition_point(|&(lo, _, _)| lo <= l);
        let &(lo, end, flags) = self.mod_dirs.get(i.checked_sub(1)?)?;
        (l < end).then_some((lo, end, flags))
    }

    /// If file location `l` falls inside a merged `client_skipped` range,
    /// returns that range's exclusive end location.
    fn client_skipped_end(&self, sm: &SourceManager, l: Loc) -> Option<Loc> {
        if self.client_skipped.is_empty() || !l.is_file() {
            return None;
        }
        let i = self.client_skipped.partition_point(|&(lo, _)| lo <= l);
        let &(lo, hi) = self.client_skipped.get(i.checked_sub(1)?)?;
        (l < hi && sm.same_entry_distance(lo, l).is_some()).then_some(hi)
    }

    fn is_client_skipped(&self, sm: &SourceManager, l: Loc) -> bool {
        self.client_skipped_end(sm, l).is_some()
    }

    /// Next `client_skipped` start in the same entry strictly after `loc` and
    /// before `limit_loc`, if any.
    fn next_client_skipped_lo(
        &self,
        sm: &SourceManager,
        base: Loc,
        loc: Loc,
        limit_loc: Loc,
    ) -> Option<Loc> {
        if self.client_skipped.is_empty() {
            return None;
        }
        let i = self.client_skipped.partition_point(|&(lo, _)| lo <= loc);
        let &(lo, _) = self.client_skipped.get(i)?;
        (lo < limit_loc && sm.same_entry_distance(base, lo).is_some()).then_some(lo)
    }

    fn cond_by_hash(&self, hash: Loc) -> Option<CondIx> {
        let i = self.cond_by_hash.binary_search_by_key(&hash, |&(h, _)| h).ok()?;
        Some(CondIx(self.cond_by_hash[i].1))
    }

    fn def_by_hash(&self, hash: Loc) -> Option<DefIx> {
        let i = self.def_by_hash.binary_search_by_key(&hash, |&(h, _)| h).ok()?;
        Some(DefIx(self.def_by_hash[i].1))
    }

    fn pragma_op_packed(&self, e: u32) -> Option<u32> {
        let i = self.pragma_op_info.binary_search_by_key(&e, |&(x, _)| x).ok()?;
        Some(self.pragma_op_info[i].1)
    }

    fn mades_of(&self, e: u32) -> &[Loc] {
        let e = e as usize;
        match (self.exp_made_off.get(e), self.exp_made_off.get(e + 1)) {
            (Some(&lo), Some(&hi)) => &self.exp_mades[lo as usize..hi as usize],
            _ => &[],
        }
    }

    fn inv_puncts_of(&self, inv: &InvSpan) -> &[Loc] {
        &self.inv_puncts[inv.punct_lo as usize..inv.punct_hi as usize]
    }
}

/// Shared evaluation state for one token evaluation (fixed stack scratch,
/// zero heap allocation).
struct EvalState {
    steps: u32,
    exhausted: bool,
    active_exps: [u32; MAX_LIVENESS_DEPTH],
    active_len: usize,
}

impl EvalState {
    fn new() -> Self {
        Self { steps: 0, exhausted: false, active_exps: [0; MAX_LIVENESS_DEPTH], active_len: 0 }
    }

    #[inline]
    fn take_step(&mut self) -> bool {
        #[cfg(test)]
        COMPILED_EVAL_STEPS.with(|n| n.set(n.get() + 1));
        if self.steps >= STEP_BUDGET {
            self.exhausted = true;
            return false;
        }
        self.steps += 1;
        true
    }

    fn push_exp(&mut self, e: u32) -> bool {
        if self.active_len >= MAX_LIVENESS_DEPTH || self.active_exps[..self.active_len].contains(&e)
        {
            return false;
        }
        self.active_exps[self.active_len] = e;
        self.active_len += 1;
        true
    }

    fn pop_exp(&mut self) {
        self.active_len -= 1;
    }
}

/// Length of the line terminator starting at byte offset `off` in `bytes`:
/// 2 for `\r\n`, 1 for `\n` or `\r`, 0 at EOF or any other byte.
#[inline]
fn term_len(bytes: &[u8], off: u32) -> u32 {
    let i = off as usize;
    match bytes.get(i) {
        Some(b'\n') => 1,
        Some(b'\r') => {
            if bytes.get(i + 1) == Some(&b'\n') {
                2
            } else {
                1
            }
        }
        _ => 0,
    }
}

/// Expected raw ASCII keyword for directive kinds whose head end can be
/// verified directly against `# [space/tab]* <name>`.
const fn simple_dir_keyword(kind: DirLineKind) -> Option<&'static [u8]> {
    match kind {
        DirLineKind::Pragma => Some(b"pragma"),
        DirLineKind::Include => Some(b"include"),
        DirLineKind::IncludeNext => Some(b"include_next"),
        DirLineKind::Import => Some(b"import"),
        DirLineKind::Embed => Some(b"embed"),
        DirLineKind::Undef => Some(b"undef"),
        DirLineKind::Line => Some(b"line"),
        DirLineKind::Error => Some(b"error"),
        DirLineKind::Warning => Some(b"warning"),
        DirLineKind::Ident => Some(b"ident"),
        DirLineKind::Sccs => Some(b"sccs"),
        _ => None,
    }
}

/// Verifies (without lexing) that `bytes[hash_off..end_off]` starts with `#`,
/// zero or more ASCII spaces/tabs, and the exact ASCII directive name `name`
/// not immediately followed by an identifier byte. Returns the byte offset
/// immediately after `name` on an exact match.
fn verify_simple_head(bytes: &[u8], hash_off: u32, end_off: u32, name: &[u8]) -> Option<u32> {
    let mut i = hash_off as usize;
    let end = (end_off as usize).min(bytes.len());
    if i >= end || bytes[i] != b'#' {
        return None;
    }
    i += 1;
    while i < end && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    if i + name.len() > end || &bytes[i..i + name.len()] != name {
        return None;
    }
    let after = i + name.len();
    if after < end && (bytes[after].is_ascii_alphanumeric() || bytes[after] == b'_') {
        return None;
    }
    u32::try_from(after).ok()
}

/// True if `file` is a source file buffer (not an identify-only entry and not
/// a synthetic virtual buffer such as `<built-in>`, `<command line>`, or
/// `<scratch space>`).
fn is_source_file_buffer(sm: &SourceManager, file: FileId) -> bool {
    if sm.file_len(file).is_none() {
        return false;
    }
    match sm.file_origin(file) {
        FileOrigin::Identified => false,
        FileOrigin::Virtual => {
            !matches!(sm.file_name(file), "<built-in>" | "<command line>" | "<scratch space>")
        }
        FileOrigin::Disk | FileOrigin::Overlay | FileOrigin::Lazy => true,
    }
}

/// Whether a pragma with disposition `disp` and `unused_text` is compiled (2.7).
fn pragma_rest_ans(disp: PragmaDisposition, unused_text: bool) -> ByteAns {
    match disp {
        PragmaDisposition::Executed if !unused_text => ByteAns::Yes,
        PragmaDisposition::Executed | PragmaDisposition::None => {
            ByteAns::Unknown(NotKnown::Operand)
        }
        PragmaDisposition::Discarded => ByteAns::No(NotCompiled::Ignored),
        PragmaDisposition::PassedOn => ByteAns::Unknown(NotKnown::PassedOn),
    }
}

impl PpRecord {
    /// Builds (or returns cached) [`CompiledIndex`]. Only called from
    /// [`Self::compiled`], [`Self::compiled_in`], and [`Self::dump_compiled`].
    fn compiled_index(&self, sm: &SourceManager, ix: &FateIndex) -> Arc<CompiledIndex> {
        let log = &self.fates;
        let key = [
            self.exps.len(),
            self.arg_toks.len(),
            self.entries.len(),
            self.defs.len(),
            self.incs.len(),
            self.conds.len(),
            self.prefix_main_files.len(),
            self.main_file.map_or(usize::MAX, FileId::index),
            log.dirs_raw().len(),
            log.mod_dirs_raw().len(),
            log.pragma_ops_raw().len(),
            log.puncts_len_for_compiled(),
            self.carried_inclusions(),
            self.client_skipped().len(),
            sm.expansion_count() as usize,
        ];
        let mut slot = ix.compiled_slot().lock().unwrap_or_else(PoisonError::into_inner);
        if slot.as_ref().is_none_or(|c| c.key != key) {
            *slot = Some(Arc::new(self.build_compiled_index(sm, ix, key)));
        }
        Arc::clone(slot.as_ref().expect("built above"))
    }

    #[allow(clippy::too_many_lines)]
    fn build_compiled_index(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        key: [usize; 15],
    ) -> CompiledIndex {
        let log = &self.fates;
        let mut cix = CompiledIndex { key, ..CompiledIndex::default() };

        // 1. Directive facts sorted by hash.
        let dirs = log.dirs_raw();
        let dir_info = log.dir_info_raw();
        let dn = dirs.len().min(dir_info.len());
        cix.dir_facts.reserve_exact(dn);
        for i in 0..dn {
            cix.dir_facts.push((dirs[i].0, dirs[i].1, dir_info[i]));
        }
        cix.dir_facts.sort_unstable_by_key(|x| x.0);

        // 2. Module directives sorted by lo.
        cix.mod_dirs.extend_from_slice(log.mod_dirs_raw());
        cix.mod_dirs.sort_unstable_by_key(|x| x.0);

        // 2b. Merged non-overlapping `client_skipped` ranges.
        let mut raw_cs = self.client_skipped().to_vec();
        raw_cs.sort_unstable();
        for (lo, hi) in raw_cs {
            if !lo.is_file() || !hi.is_file() || lo >= hi {
                continue;
            }
            if let Some(last) = cix.client_skipped.last_mut()
                && sm.same_entry_distance(last.0, lo).is_some()
                && lo <= last.1
            {
                if hi > last.1 {
                    last.1 = hi;
                }
            } else {
                cix.client_skipped.push((lo, hi));
            }
        }

        // 3. `_Pragma` packed info by ExpIx.
        cix.pragma_op_info.reserve_exact(log.pragma_ops_raw().len());
        for &(_, packed) in log.pragma_ops_raw() {
            cix.pragma_op_info.push((packed & IX_MASK, packed));
        }
        cix.pragma_op_info.sort_unstable_by_key(|x| x.0);
        cix.pragma_op_info.dedup_by_key(|x| x.0);

        // 4. Per-inclusion InstKind (Prefix / Discarded / Normal) & per-file instances.
        let carried_incs = self.carried_inclusions();
        cix.inc_kind = vec![InstKind::Normal; self.incs.len()];
        if let Some(main) = self.main_file {
            cix.file_instances.push((main, Instance::Main));
        }
        for (i, inc) in self.incs.iter().enumerate() {
            let kind = if i < carried_incs {
                InstKind::Prefix
            } else {
                let is_imacros_dir = cix.dir_at(inc.hash).is_some_and(|(h, _, b)| {
                    h == inc.hash
                        && decode_dir_info(b).is_some_and(|d| d.0 == DirLineKind::IncludeMacros)
                });
                let parent_discarded =
                    inc.parent().is_some_and(|p| cix.inc_kind[p.index()] == InstKind::Discarded);
                if is_imacros_dir || parent_discarded {
                    InstKind::Discarded
                } else {
                    InstKind::Normal
                }
            };
            cix.inc_kind[i] = kind;
            if let IncOutcome::Entered { .. } = inc.outcome
                && let Some(file) = inc.file
            {
                cix.file_instances.push((file, Instance::Inclusion(IncIx(i as u32))));
            }
        }
        cix.file_instances.sort_by_key(|&(f, inst)| {
            let rank = match inst {
                Instance::Main => 0u64,
                Instance::Inclusion(i) => (i.index() as u64) + 1,
            };
            (f, rank)
        });

        // 5. CSR of non-InvalidPaste made entries per expansion.
        let mut made_counts = vec![0u32; self.exps.len() + 1];
        for &(_, v) in &self.entries {
            let kind = EntryKind::from_bits(v >> 28);
            let e = v & IX_MASK;
            if kind.made().is_some()
                && kind != EntryKind::InvalidPaste
                && (e as usize) < self.exps.len()
            {
                made_counts[e as usize] += 1;
            }
        }
        cix.exp_made_off.reserve_exact(made_counts.len());
        let mut acc = 0u32;
        for &cnt in &made_counts {
            cix.exp_made_off.push(acc);
            acc += cnt;
        }
        let mut fill = cix.exp_made_off.clone();
        cix.exp_mades = vec![Loc::INVALID; acc as usize];
        for &(base, v) in &self.entries {
            let kind = EntryKind::from_bits(v >> 28);
            let e = v & IX_MASK;
            if kind.made().is_some()
                && kind != EntryKind::InvalidPaste
                && (e as usize) < self.exps.len()
            {
                let slot = &mut fill[e as usize];
                cix.exp_mades[*slot as usize] = base;
                *slot += 1;
            }
        }

        // 6. Conditionals by hash and merged non-overlapping skipped groups.
        cix.cond_by_hash.reserve_exact(self.conds.len());
        let mut raw_skipped: Vec<(Loc, Loc)> = Vec::new();
        for (i, cond) in self.conds.iter().enumerate() {
            if cond.hash.is_valid() {
                cix.cond_by_hash.push((cond.hash, i as u32));
            }
            if cond.kind() != CondKind::Endif
                && cond.opener().is_some()
                && cond.outcome() != CondOutcome::Taken
                && let Some(span) = self.group(sm, CondIx(i as u32))
                && let Some((f, end_off)) = sm.offset_of(span.lo)
            {
                let bytes = sm.text(f).as_bytes();
                let lo = span.lo.with_offset(term_len(bytes, end_off));
                if lo < span.hi && sm.same_entry_distance(lo, span.hi).is_some() {
                    raw_skipped.push((lo, span.hi));
                }
            }
        }
        cix.cond_by_hash.sort_unstable_by_key(|x| x.0);
        raw_skipped.sort_unstable();
        for (lo, hi) in raw_skipped {
            if let Some(last) = cix.skipped_groups.last_mut()
                && sm.same_entry_distance(last.0, lo).is_some()
                && lo <= last.1
            {
                if hi > last.1 {
                    last.1 = hi;
                }
            } else {
                cix.skipped_groups.push((lo, hi));
            }
        }

        // 7. File `#define` rows by hash.
        for (d, row) in self.defs.iter().enumerate() {
            if row.source != DefSource::Builtin && row.hash.is_valid() && row.hash.is_file() {
                cix.def_by_hash.push((row.hash, d as u32));
            }
        }
        cix.def_by_hash.sort_unstable_by_key(|x| x.0);

        // 8. Open puncts (`(` and `,`, NOT `)`) for nested A14/A16 inside arguments,
        //    and per-expansion file punct lists for `TOP` / `DIR` function-like & `_Pragma` invocations.
        let mut puncts_by_exp: Vec<(u32, Loc)> = Vec::new();
        for &(loc, e) in &ix.puncts {
            if !loc.is_file() {
                continue;
            }
            let x = &self.exps[e as usize];
            if loc != x.end {
                cix.open_puncts.push((loc, e));
            }
            let ctx = ix.ctx_of(e);
            if ctx == TOP || ctx == DIR {
                puncts_by_exp.push((e, loc));
            }
        }
        cix.open_puncts.sort_unstable();
        puncts_by_exp.sort_unstable();
        puncts_by_exp.dedup();

        // 9. Build `top_invocations` and `dir_invocations`: every `TOP` or `DIR`
        //    function-like macro or `_Pragma` invocation that has file tokens.
        let mut raw_top: Vec<InvSpan> = Vec::new();
        let mut raw_dir: Vec<InvSpan> = Vec::new();
        let mut p_cursor = 0usize;
        for (i, x) in self.exps.iter().enumerate() {
            let e = i as u32;
            while p_cursor < puncts_by_exp.len() && puncts_by_exp[p_cursor].0 < e {
                p_cursor += 1;
            }
            let p_start = p_cursor;
            while p_cursor < puncts_by_exp.len() && puncts_by_exp[p_cursor].0 == e {
                p_cursor += 1;
            }
            let exp_file_puncts = &puncts_by_exp[p_start..p_cursor];

            let ctx = ix.ctx_of(e);
            if ctx != TOP && ctx != DIR {
                continue;
            }
            let def = &self.defs[x.def.index()].def;
            let is_pragma = def.builtin == Some(Builtin::Pragma);
            if !def.function_like && !is_pragma {
                continue;
            }
            // Find the file entry holding this invocation's file tokens (if any).
            let mut anchor = Loc::INVALID;
            if x.name.is_file() {
                anchor = x.name;
            } else if let Some(&(_, pl)) = exp_file_puncts.first() {
                anchor = pl;
            } else if x.end.is_file() {
                anchor = x.end;
            } else {
                for a in self.args(ExpIx(e)) {
                    if let Some(&t) = a.toks.iter().find(|t| t.is_file()) {
                        anchor = t;
                        break;
                    }
                }
            }
            if !anchor.is_valid() {
                continue;
            }
            let Some((entry_lo, entry_hi)) = sm.entry_bounds(anchor) else { continue };
            let in_entry = |l: Loc| l.is_file() && entry_lo <= l && l < entry_hi;

            let mut lo = Loc::from_raw(u32::MAX);
            let mut hi = Loc::from_raw(0);
            let mut update_lo = |l: Loc| {
                if l < lo {
                    lo = l;
                }
            };
            let mut update_hi = |l: Loc| {
                if l > hi {
                    hi = l;
                }
            };

            if in_entry(x.name) {
                update_lo(x.name);
                update_hi(x.name.with_offset(1));
            }
            let punct_lo = cix.inv_puncts.len() as u32;
            for &(_, pl) in exp_file_puncts {
                if in_entry(pl) {
                    cix.inv_puncts.push(pl);
                    update_lo(pl);
                    update_hi(pl.with_offset(1));
                }
            }
            let punct_hi = cix.inv_puncts.len() as u32;

            for a in self.args(ExpIx(e)) {
                for &t in a.toks {
                    if in_entry(t) {
                        update_lo(t);
                        update_hi(t.with_offset(1));
                    }
                }
            }
            if is_pragma {
                // Include `_Pragma` operand if it is a file token in this entry.
                let pi = ix.pragma_ops.partition_point(|&(l, _)| l < entry_lo);
                for &(op, pe) in &ix.pragma_ops[pi..] {
                    if op >= entry_hi {
                        break;
                    }
                    if pe == e {
                        update_lo(op);
                        update_hi(op.with_offset(1));
                        break;
                    }
                }
            }
            if in_entry(x.end) {
                update_lo(x.end);
                update_hi(x.end.with_offset(1));
            } else if x.end.is_macro() {
                let end_site = sm.expansion_loc(x.end);
                if in_entry(end_site) && end_site > hi {
                    // Closing `)` came from a macro (e.g. `#define CLOSE )`):
                    // the last argument token runs up to `CLOSE` (A15).
                    hi = end_site;
                }
            }
            if lo.to_raw() >= hi.to_raw() {
                continue;
            }
            let span = InvSpan { lo, hi, exp: e, punct_lo, punct_hi };
            if ctx == TOP {
                raw_top.push(span);
            } else {
                raw_dir.push(span);
            }
        }
        cix.top_invocations = keep_outermost_invs(sm, raw_top);
        cix.dir_invocations = keep_outermost_invs(sm, raw_dir);

        cix
    }

    // ---- evaluation helpers (zero heap allocation) ----

    fn is_bad_record(&self) -> bool {
        let g = self.gaps();
        !self.is_full()
            || g.contains(RecordFlags::TRUNCATED)
            || g.contains(RecordFlags::LOC_SPACE_EXHAUSTED)
            || self.has_preprocessing_error()
            || self.stopped_early()
            || self.client_discarded()
            || self.has_text_module_directive()
    }

    /// Evaluates whether the record and `file`/`range` pass section 2.3.
    /// Returns `Ok(file_len)` when valid, or `Err(Compiled::Unknown { .. })`.
    fn check_record_and_file(
        &self,
        sm: &SourceManager,
        file: FileId,
        range: Range<u32>,
    ) -> Result<u32, Compiled> {
        if self.is_bad_record() {
            return Err(Compiled::Unknown { at: range.start, why: NotKnown::Record });
        }
        if !is_source_file_buffer(sm, file) {
            return Err(Compiled::Unknown { at: range.start, why: NotKnown::Buffer });
        }
        let Some(len) = sm.file_len(file) else {
            return Err(Compiled::Unknown { at: range.start, why: NotKnown::Buffer });
        };
        if !sm.load_report(file).is_clean() || range.start > range.end || range.end > len {
            return Err(Compiled::Unknown { at: range.start, why: NotKnown::Buffer });
        }
        Ok(len)
    }

    /// Resolves `instance` to `(file, base)` (failing with `Buffer` if unentered).
    fn resolve_instance(&self, sm: &SourceManager, instance: Instance) -> Option<(FileId, Loc)> {
        match instance {
            Instance::Main => {
                let file = self.main_file?;
                if !is_source_file_buffer(sm, file) {
                    return None;
                }
                Some((file, sm.loc(file, 0)))
            }
            Instance::Inclusion(i) => {
                let inc = self.incs.get(i.index())?;
                match (inc.file, inc.outcome) {
                    (Some(file), IncOutcome::Entered { base }) => Some((file, base)),
                    _ => None,
                }
            }
        }
    }

    /// Next uniform run `(ans, run_end)` starting at `pos` inside `pos..limit`
    /// for a single entered instance `(file, base, inst_kind)`.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn instance_run(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        cix: &CompiledIndex,
        file: FileId,
        base: Loc,
        inst_kind: InstKind,
        pos: u32,
        limit: u32,
    ) -> (ByteAns, u32) {
        #[cfg(test)]
        COMPILED_BOUNDARY_STEPS.with(|n| n.set(n.get() + 1));

        debug_assert!(pos < limit);
        if inst_kind == InstKind::Prefix {
            return (ByteAns::Unknown(NotKnown::Prefix), limit);
        }

        let loc = base.with_offset(pos);
        let limit_loc = base.with_offset(limit);
        let bytes = sm.text(file).as_bytes();

        // Step 1: Skipped group (pre-merged non-overlapping `[sg_lo, sg_hi)`).
        let sg_idx = cix.skipped_groups.partition_point(|&(lo, _)| lo <= loc);
        if sg_idx > 0 {
            let (sg_lo, sg_hi) = cix.skipped_groups[sg_idx - 1];
            if loc < sg_hi && sm.same_entry_distance(sg_lo, loc).is_some() {
                let end = (sg_hi.to_raw() - base.to_raw()).min(limit);
                return (ByteAns::No(NotCompiled::Skipped), end);
            }
        }
        let mut next_step12 = limit;
        if let Some(&(sg_lo, _)) = cix.skipped_groups.get(sg_idx)
            && sg_lo < limit_loc
            && sm.same_entry_distance(base, sg_lo).is_some()
        {
            next_step12 = next_step12.min(sg_lo.to_raw() - base.to_raw());
        }

        // Step 2a: `#`-directive line `[hash, term_end)`.
        let d_idx = cix.dir_facts.partition_point(|&(h, _, _)| h <= loc);
        if d_idx > 0 {
            let (h, end, info) = cix.dir_facts[d_idx - 1];
            if sm.same_entry_distance(base, h).is_some() {
                let hash_off = h.to_raw() - base.to_raw();
                let end_off = end.to_raw() - base.to_raw();
                let term_end = end_off + term_len(bytes, end_off);
                if pos < term_end {
                    let (ans, run_end) = self.directive_line_run(
                        sm, ix, cix, bytes, base, hash_off, end_off, term_end, info, pos,
                    );
                    return (ans, run_end.min(next_step12).min(term_end).min(limit));
                }
            }
        }
        if let Some(&(h, _, _)) = cix.dir_facts.get(d_idx)
            && h < limit_loc
            && sm.same_entry_distance(base, h).is_some()
        {
            next_step12 = next_step12.min(h.to_raw() - base.to_raw());
        }

        // Step 2b: Module / import directive `[lo, end)`.
        let m_idx = cix.mod_dirs.partition_point(|&(lo, _, _)| lo <= loc);
        if m_idx > 0 {
            let (mlo, mend, flags) = cix.mod_dirs[m_idx - 1];
            if loc < mend && sm.same_entry_distance(base, mlo).is_some() {
                let end_off = (mend.to_raw() - base.to_raw()).min(next_step12).min(limit);
                if flags & MOD_DIR_HAS_ATTRS != 0 {
                    return (ByteAns::Unknown(NotKnown::Operand), end_off);
                }
                if flags != 0 {
                    return (ByteAns::Unknown(NotKnown::Unrecorded), end_off);
                }
                // `mod_dir` part answers `Yes`; invocations on it still answer by 2.6.
                return self.dir_yes_part_run(sm, ix, cix, base, pos, end_off);
            }
        }
        if let Some(&(mlo, _, _)) = cix.mod_dirs.get(m_idx)
            && mlo < limit_loc
            && sm.same_entry_distance(base, mlo).is_some()
        {
            next_step12 = next_step12.min(mlo.to_raw() - base.to_raw());
        }

        // Discarded (`-imacros`) running text (2.4): everything outside steps 1-2.
        if inst_kind == InstKind::Discarded {
            return (ByteAns::Unknown(NotKnown::Discarded), next_step12);
        }

        // Step 3: Top-level invocation `[inv.lo, inv.hi)`.
        let inv_idx = cix.top_invocations.partition_point(|inv| inv.lo <= loc);
        if inv_idx > 0 {
            let inv = &cix.top_invocations[inv_idx - 1];
            if loc < inv.hi && sm.same_entry_distance(base, inv.lo).is_some() {
                let (ans, run_end) = self.invocation_run(sm, ix, cix, base, inv, TOP, pos);
                return (ans, run_end.min(next_step12).min(limit));
            }
        }
        let mut next_boundary = next_step12;
        if let Some(inv) = cix.top_invocations.get(inv_idx)
            && inv.lo < limit_loc
            && sm.same_entry_distance(base, inv.lo).is_some()
        {
            next_boundary = next_boundary.min(inv.lo.to_raw() - base.to_raw());
        }

        // Step 4: Top level (invariant T) — check bounded `client_skipped`
        // ranges before jumping to the next boundary in O(1).
        if let Some(cs_hi) = cix.client_skipped_end(sm, loc) {
            let end = (cs_hi.to_raw() - base.to_raw()).min(next_boundary);
            return (ByteAns::Unknown(NotKnown::ClientSkipped), end);
        }
        if let Some(cs_lo) =
            cix.next_client_skipped_lo(sm, base, loc, base.with_offset(next_boundary))
        {
            next_boundary = next_boundary.min(cs_lo.to_raw() - base.to_raw());
        }
        (ByteAns::Yes, next_boundary)
    }

    /// Evaluates one uniform run starting at `pos` inside `#`-directive line
    /// `[hash_off, term_end)` (`hash_off <= pos < term_end`).
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn directive_line_run(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        cix: &CompiledIndex,
        bytes: &[u8],
        base: Loc,
        hash_off: u32,
        end_off: u32,
        term_end: u32,
        info: u8,
        pos: u32,
    ) -> (ByteAns, u32) {
        // Terminator is always `Yes` outside skipped groups (A9).
        if pos >= end_off {
            return (ByteAns::Yes, term_end);
        }
        let Some((kind, unused_text, unevaluated, pragma)) = decode_dir_info(info) else {
            return if pos == hash_off {
                (ByteAns::Yes, (hash_off + 1).min(end_off))
            } else {
                (ByteAns::Unknown(NotKnown::Unrecorded), end_off)
            };
        };

        // `#define` (2.7 & 2.8): head + name + params + space up to `def_start` is `Yes` (A11).
        if kind == DirLineKind::Define {
            let hash = base.with_offset(hash_off);
            let Some(def_ix) = cix.def_by_hash(hash) else {
                return if pos == hash_off {
                    (ByteAns::Yes, (hash_off + 1).min(end_off))
                } else {
                    (ByteAns::Unknown(NotKnown::Unrecorded), end_off)
                };
            };
            let def = &self.defs[def_ix.index()].def;
            if def.body.is_empty() {
                return (ByteAns::Yes, term_end);
            }
            if !def.def_start.is_valid() || sm.same_entry_distance(base, def.def_start).is_none() {
                return if pos == hash_off {
                    (ByteAns::Yes, (hash_off + 1).min(end_off))
                } else {
                    (ByteAns::Unknown(NotKnown::Unrecorded), end_off)
                };
            }
            let body_start = def.def_start.to_raw() - base.to_raw();
            if pos < body_start {
                return (ByteAns::Yes, body_start.min(end_off));
            }
            return self.replacement_list_run(sm, ix, cix, def_ix, body_start, end_off, pos);
        }

        // Compute the `rest` answer from 2.7.
        let rest_ans = self.directive_rest_ans(
            cix,
            base.with_offset(hash_off),
            kind,
            unused_text,
            unevaluated,
            pragma,
        );

        // If `rest` is `Yes`, both `head` and `rest` are `Yes`, except invocations
        // written in the `rest` answer by 2.6.
        if rest_ans == ByteAns::Yes {
            return self.dir_yes_part_run(sm, ix, cix, base, pos, end_off);
        }

        // `rest` is `No` or `Unknown`: determine `head_end` by verifying without lexing.
        let is_cond = matches!(
            kind,
            DirLineKind::If
                | DirLineKind::Ifdef
                | DirLineKind::Ifndef
                | DirLineKind::Elif
                | DirLineKind::Elifdef
                | DirLineKind::Elifndef
                | DirLineKind::Else
                | DirLineKind::Endif
        );
        let verified_head_end = if is_cond {
            cix.cond_by_hash(base.with_offset(hash_off)).and_then(|ci| {
                let cond_loc = self.conds[ci.index()].cond;
                sm.same_entry_distance(base, cond_loc).map(|off| off.clamp(hash_off, end_off))
            })
        } else {
            simple_dir_keyword(kind).and_then(|kw| verify_simple_head(bytes, hash_off, end_off, kw))
        };

        if let Some(head_end) = verified_head_end {
            if pos < head_end { (ByteAns::Yes, head_end) } else { (rest_ans, end_off) }
        } else {
            // Unverified head (digraph, comment/splice in head, LineMarker, Null, etc.):
            // head is the single byte at `hash`, and `[hash+1, end)` never answers `No` (K2).
            let one = (hash_off + 1).min(end_off);
            if pos < one {
                (ByteAns::Yes, one)
            } else {
                let safe_ans = match rest_ans {
                    ByteAns::Unknown(why) => ByteAns::Unknown(why),
                    ByteAns::No(_) | ByteAns::Yes => ByteAns::Unknown(NotKnown::Unrecorded),
                };
                (safe_ans, end_off)
            }
        }
    }

    /// Answer for the `rest` of a non-`#define` `#`-directive line (2.7).
    fn directive_rest_ans(
        &self,
        cix: &CompiledIndex,
        hash: Loc,
        kind: DirLineKind,
        unused_text: bool,
        unevaluated: bool,
        pragma: PragmaDisposition,
    ) -> ByteAns {
        match kind {
            DirLineKind::If | DirLineKind::Elif => {
                let Some(ci) = cix.cond_by_hash(hash) else {
                    return ByteAns::Unknown(NotKnown::Unrecorded);
                };
                match self.conds[ci.index()].outcome() {
                    CondOutcome::Taken | CondOutcome::NotTaken => {
                        if unevaluated || unused_text {
                            ByteAns::Unknown(NotKnown::Operand)
                        } else {
                            ByteAns::Yes
                        }
                    }
                    CondOutcome::NotEvaluated => ByteAns::No(NotCompiled::NotEvaluated),
                    CondOutcome::Dead | CondOutcome::Closes => {
                        ByteAns::Unknown(NotKnown::Unrecorded)
                    }
                }
            }
            DirLineKind::Ifdef
            | DirLineKind::Ifndef
            | DirLineKind::Elifdef
            | DirLineKind::Elifndef => {
                let Some(ci) = cix.cond_by_hash(hash) else {
                    return ByteAns::Unknown(NotKnown::Unrecorded);
                };
                match self.conds[ci.index()].outcome() {
                    CondOutcome::Taken | CondOutcome::NotTaken => {
                        if unused_text {
                            ByteAns::Unknown(NotKnown::Operand)
                        } else {
                            ByteAns::Yes
                        }
                    }
                    CondOutcome::NotEvaluated => ByteAns::No(NotCompiled::NotEvaluated),
                    CondOutcome::Dead | CondOutcome::Closes => {
                        ByteAns::Unknown(NotKnown::Unrecorded)
                    }
                }
            }
            DirLineKind::Else | DirLineKind::Endif => {
                if unused_text {
                    ByteAns::No(NotCompiled::Ignored)
                } else {
                    ByteAns::Yes
                }
            }
            DirLineKind::Embed => {
                if unevaluated || unused_text {
                    ByteAns::Unknown(NotKnown::Operand)
                } else {
                    ByteAns::Yes
                }
            }
            DirLineKind::Undef
            | DirLineKind::Include
            | DirLineKind::IncludeNext
            | DirLineKind::Import
            | DirLineKind::Line
            | DirLineKind::Error
            | DirLineKind::Warning
            | DirLineKind::Null
            | DirLineKind::LineMarker => {
                if unused_text {
                    ByteAns::Unknown(NotKnown::Operand)
                } else {
                    ByteAns::Yes
                }
            }
            DirLineKind::Pragma => pragma_rest_ans(pragma, unused_text),
            DirLineKind::Ident | DirLineKind::Sccs => ByteAns::Unknown(NotKnown::PassedOn),
            DirLineKind::Define | DirLineKind::IncludeMacros | DirLineKind::Invalid => {
                ByteAns::Unknown(NotKnown::Unrecorded)
            }
        }
    }

    /// Evaluates `pos` inside a `Yes`-answering directive part (`pos..end_off`):
    /// invocations written on the line answer by 2.6 + A13-A17;
    /// every other byte answers `Yes`.
    fn dir_yes_part_run(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        cix: &CompiledIndex,
        base: Loc,
        pos: u32,
        end_off: u32,
    ) -> (ByteAns, u32) {
        let loc = base.with_offset(pos);
        let end_loc = base.with_offset(end_off);
        let inv_idx = cix.dir_invocations.partition_point(|inv| inv.lo <= loc);
        if inv_idx > 0 {
            let inv = &cix.dir_invocations[inv_idx - 1];
            if loc < inv.hi && sm.same_entry_distance(base, inv.lo).is_some() {
                let (ans, run_end) = self.invocation_run(sm, ix, cix, base, inv, DIR, pos);
                return (ans, run_end.min(end_off));
            }
        }
        let mut next = end_off;
        if let Some(inv) = cix.dir_invocations.get(inv_idx)
            && inv.lo < end_loc
            && sm.same_entry_distance(base, inv.lo).is_some()
        {
            next = next.min(inv.lo.to_raw() - base.to_raw());
        }
        (ByteAns::Yes, next)
    }

    /// Evaluates one uniform run starting at `pos` inside a `#define`'s
    /// replacement list (`body_start..end_off`, section 2.8).
    #[allow(clippy::too_many_arguments)]
    fn replacement_list_run(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        cix: &CompiledIndex,
        def_ix: DefIx,
        body_start: u32,
        end_off: u32,
        pos: u32,
    ) -> (ByteAns, u32) {
        let exps = ix.exps_of(def_ix.0);
        if exps.is_empty() {
            return (ByteAns::No(NotCompiled::NotExpanded), end_off);
        }
        let def = &self.defs[def_ix.index()].def;
        let rel_pos = pos - body_start;
        // Find the body token `b` covering `rel_pos` (A12: bytes after token `b`
        // up to token `b + 1` carry `b`'s answer).
        let b = def.rel.partition_point(|&(lo, _)| lo <= rel_pos).saturating_sub(1);
        let next_off =
            def.rel.get(b + 1).map_or(end_off, |&(lo, _)| (body_start + lo).min(end_off));
        let ans = self.body_token_ans(sm, ix, cix, def_ix, def, b, exps);
        (ans, next_off.max(pos + 1).min(end_off))
    }

    /// Evaluates replacement-list token `b` of expanded definition `def_ix` (2.8).
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn body_token_ans(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        cix: &CompiledIndex,
        def_ix: DefIx,
        def: &MacroDef,
        b: usize,
        exps: &[u32],
    ) -> ByteAns {
        // Compute class bits for `b` (and `b - 1` for `, ## __VA_ARGS__`) with 0 allocations.
        let mut class_b = 0u8;
        let mut class_prev = 0u8;
        for_each_body_class(def, self.va_opt, |i, bits| {
            if i == b {
                class_b = bits;
            }
            if b > 0 && i == b - 1 {
                class_prev = bits;
            }
        });

        let tok = &def.body[b];

        // 1. Plain token (including plain paste operand): `class_b & OPERATOR == 0`.
        if class_b & OPERATOR == 0 {
            let at = def.def_start.with_offset(def.rel[b].0);
            let restored = self.defs[def_ix.index()].source == DefSource::Restored;
            let mut first_open: Option<NotKnown> = None;
            for &e in exps {
                if restored {
                    first_open.get_or_insert(NotKnown::Unrecorded);
                    continue;
                }
                let x = &self.exps[e as usize];
                if class_b & IN_VA_OPT != 0 {
                    match ix.va_taken(e) {
                        Some(true) => {}
                        Some(false) => continue,
                        None => {
                            first_open.get_or_insert(NotKnown::Unrecorded);
                            continue;
                        }
                    }
                }
                if class_b & GNU_COMMA != 0 && self.flags(ExpIx(e)).contains(ExpFlags::VA_ELIDED) {
                    continue;
                }
                if !x.entry.is_valid() {
                    first_open.get_or_insert(NotKnown::Unrecorded);
                    continue;
                }
                let inst = match self.row(x.entry) {
                    Some((EntryKind::Single, _)) => x.entry,
                    _ => x.entry.with_offset(def.rel[b].0),
                };
                if sm.spelling_loc(inst) != at {
                    first_open.get_or_insert(NotKnown::Unrecorded);
                    continue;
                }
                let mut state = EvalState::new();
                match self.eval_token(sm, ix, cix, inst, ix.ctx_of(e), &mut state) {
                    FateOutcome::Counts => return ByteAns::Yes,
                    FateOutcome::NotCounts => {}
                    FateOutcome::Open(why) => {
                        first_open.get_or_insert(why);
                    }
                }
            }
            return match first_open {
                Some(why) => ByteAns::Unknown(why),
                None => ByteAns::No(NotCompiled::Dropped),
            };
        }

        // 2. Parameter use (plain, `#x`'s `x`, paste operand, inside `__VA_OPT__`).
        if def.function_like
            && let Some(param_idx) = tok.ident().and_then(|s| def.param_index(s))
        {
            // Find `ParamUse` kind without allocating.
            let mut param_kind = ParamUse::Plain;
            crate::expand::for_each_param_use(def, self.va_opt, |p, u| {
                if p as usize == param_idx && u.tok as usize == b {
                    param_kind = u.kind;
                }
            });
            let mut any_active = false;
            let mut first_open: Option<NotKnown> = None;
            for &e in exps {
                if class_b & IN_VA_OPT != 0 {
                    match ix.va_taken(e) {
                        Some(true) => {}
                        Some(false) => continue,
                        None => {
                            any_active = true;
                            first_open.get_or_insert(NotKnown::Unrecorded);
                            continue;
                        }
                    }
                }
                any_active = true;
                let carried = self.param_carried_no_alloc(
                    sm,
                    ix,
                    ExpIx(e),
                    def,
                    b as u32,
                    param_idx as u32,
                    param_kind,
                    class_b,
                );
                let mut state = EvalState::new();
                match self.eval_carried_param(sm, ix, cix, carried, ExpIx(e), &mut state) {
                    FateOutcome::Counts => return ByteAns::Yes,
                    // Never derive `No` for a parameter position from `carried_at`
                    // (a multi-token argument like `__VA_ARGS__` in `VFWD(v, 1)`
                    // can have its first token dropped and a later token delivered).
                    FateOutcome::NotCounts => {
                        first_open.get_or_insert(NotKnown::NoToken);
                    }
                    FateOutcome::Open(why) => {
                        first_open.get_or_insert(why);
                    }
                }
            }
            if !any_active {
                return ByteAns::No(NotCompiled::Dropped);
            }
            return ByteAns::Unknown(first_open.unwrap_or(NotKnown::NoToken));
        }

        // 3. `#` stringize operator.
        if def.function_like && tok.is_punct(Punct::Hash) {
            let next_is_va_opt =
                def.variadic && def.body.get(b + 1).is_some_and(|t| t.ident() == Some(self.va_opt));
            let mut first_open: Option<NotKnown> = None;
            for &e in exps {
                if class_b & IN_VA_OPT != 0 {
                    match ix.va_taken(e) {
                        Some(true) => {}
                        Some(false) => continue,
                        None => {
                            first_open.get_or_insert(NotKnown::Unrecorded);
                            continue;
                        }
                    }
                }
                let made = if next_is_va_opt {
                    cix.mades_of(e).iter().copied().find(|&m| {
                        self.made(sm, m).is_some_and(|row| {
                            row.kind == MadeKind::Stringize
                                && row.va_opt
                                && row.body.is_some_and(|(lo, hi)| lo <= b as u32 && b as u32 <= hi)
                        })
                    })
                } else {
                    ix.stringized(e, (b + 1) as u32)
                };
                let Some(made_loc) = made else {
                    first_open.get_or_insert(NotKnown::NoToken);
                    continue;
                };
                let mut state = EvalState::new();
                match self.eval_token(sm, ix, cix, made_loc, ix.ctx_of(e), &mut state) {
                    FateOutcome::Counts => return ByteAns::Yes,
                    FateOutcome::NotCounts => {}
                    FateOutcome::Open(why) => {
                        first_open.get_or_insert(why);
                    }
                }
            }
            return match first_open {
                Some(why) => ByteAns::Unknown(why),
                None => ByteAns::No(NotCompiled::Dropped),
            };
        }

        // 4. `##` paste operator.
        if tok.is_paste_op() {
            // `, ## __VA_ARGS__`: `##` has the answer of that `,` (2.8).
            if b > 0 && class_prev & GNU_COMMA != 0 {
                return self.body_token_ans(sm, ix, cix, def_ix, def, b - 1, exps);
            }
            let mut first_open: Option<NotKnown> = None;
            for &e in exps {
                if class_b & IN_VA_OPT != 0 {
                    match ix.va_taken(e) {
                        Some(true) => {}
                        Some(false) => continue,
                        None => {
                            first_open.get_or_insert(NotKnown::Unrecorded);
                            continue;
                        }
                    }
                }
                let mut made_any = false;
                for &m in cix.mades_of(e) {
                    let Some(row) = self.made(sm, m) else { continue };
                    if row.kind != MadeKind::Paste {
                        continue;
                    }
                    let covers = row.body.is_some_and(|(lo, hi)| lo <= b as u32 && b as u32 <= hi);
                    if !covers {
                        continue;
                    }
                    made_any = true;
                    let mut state = EvalState::new();
                    match self.eval_token(sm, ix, cix, m, ix.ctx_of(e), &mut state) {
                        FateOutcome::Counts => return ByteAns::Yes,
                        FateOutcome::NotCounts => {}
                        FateOutcome::Open(why) => {
                            first_open.get_or_insert(why);
                        }
                    }
                }
                if !made_any {
                    // Stricter `##` rule: an active expansion that joined nothing
                    // leaves the operator `Unknown { NoToken }` (never `No`).
                    first_open.get_or_insert(NotKnown::NoToken);
                }
            }
            return match first_open {
                Some(why) => ByteAns::Unknown(why),
                None => ByteAns::No(NotCompiled::Dropped),
            };
        }

        // 5. `__VA_OPT__`, its `(`, and its matching `)`: `Yes` when some `e`
        //    tested it and `e` is live; never `No`; otherwise `Unknown { NoToken }`.
        for &e in exps {
            if ix.va_taken(e).is_some() {
                let mut state = EvalState::new();
                if self.invocation_status(sm, ix, cix, e, &mut state) == FateOutcome::Counts {
                    return ByteAns::Yes;
                }
            }
        }
        ByteAns::Unknown(NotKnown::NoToken)
    }

    /// Evaluates a [`Carried`] answer for a parameter token of `def` at expansion `e` (2.8).
    fn eval_carried_param(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        cix: &CompiledIndex,
        carried: Carried,
        e: ExpIx,
        state: &mut EvalState,
    ) -> FateOutcome {
        match carried {
            Carried::Delivered { first, .. } => {
                // Delivered in a non-prefix, non-discarded, non-client-skipped run counts.
                let site = sm.expansion_loc(first);
                if cix.is_client_skipped(sm, site) {
                    FateOutcome::Open(NotKnown::ClientSkipped)
                } else {
                    match self.inst_kind_of_loc(sm, cix, site) {
                        InstKind::Normal => FateOutcome::Counts,
                        InstKind::Prefix => FateOutcome::Open(NotKnown::Prefix),
                        InstKind::Discarded => FateOutcome::Open(NotKnown::Discarded),
                    }
                }
            }
            Carried::Stringized { made } | Carried::Pasted { made } => {
                self.eval_token(sm, ix, cix, made, ix.ctx_of(e.0), state)
            }
            Carried::Forwarded { first: Some(loc), .. } => {
                self.eval_token(sm, ix, cix, loc, ix.ctx_of(e.0), state)
            }
            Carried::Forwarded { first: None, .. } | Carried::Empty | Carried::Dropped { .. } => {
                FateOutcome::Open(NotKnown::NoToken)
            }
            Carried::Invoked { exp } => self.invocation_status(sm, ix, cix, exp.0, state),
            Carried::Directive { exp } => {
                let def = &self.defs[self.exps[exp.index()].def.index()].def;
                if def.builtin == Some(Builtin::Pragma) {
                    Self::pragma_op_outcome(cix, exp.0)
                } else {
                    let site = sm.expansion_loc(self.exps[exp.index()].name);
                    self.dir_outcome_at(sm, cix, site)
                }
            }
            Carried::Unrecorded => FateOutcome::Open(NotKnown::Unrecorded),
        }
    }

    /// Evaluates one uniform run starting at `pos` inside an outermost `TOP` or
    /// `DIR` invocation `inv` (`inv.lo <= base + pos < inv.hi`).
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn invocation_run(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        cix: &CompiledIndex,
        base: Loc,
        inv: &InvSpan,
        ctx: Ctx,
        pos: u32,
    ) -> (ByteAns, u32) {
        let e = inv.exp;
        let x = &self.exps[e as usize];
        let def = &self.defs[x.def.index()].def;
        let inv_hi = inv.hi.to_raw() - base.to_raw();
        let puncts = cix.inv_puncts_of(inv);

        // Helper: a `Yes` span at `TOP` yields `Unknown { ClientSkipped }`
        // wherever it overlaps a bounded parser-skip range.
        let top_yes = |end: u32| -> (ByteAns, u32) {
            if ctx != TOP {
                return (ByteAns::Yes, end);
            }
            let cur = base.with_offset(pos);
            if let Some(cs_hi) = cix.client_skipped_end(sm, cur) {
                return (
                    ByteAns::Unknown(NotKnown::ClientSkipped),
                    (cs_hi.to_raw() - base.to_raw()).min(end),
                );
            }
            if let Some(cs_lo) = cix.next_client_skipped_lo(sm, base, cur, base.with_offset(end)) {
                return (ByteAns::Yes, (cs_lo.to_raw() - base.to_raw()).min(end));
            }
            (ByteAns::Yes, end)
        };

        // `_Pragma(...)` at TOP or on a `Yes`-part DIR line.
        if def.builtin == Some(Builtin::Pragma) {
            let lparen = puncts.first().map(|l| l.to_raw() - base.to_raw());
            let rparen = puncts
                .last()
                .filter(|&&l| Some(l) != puncts.first().copied())
                .map(|l| l.to_raw() - base.to_raw());
            if let Some(lp) = lparen
                && pos <= lp
            {
                return top_yes((lp + 1).min(inv_hi));
            }
            if let Some(rp) = rparen {
                if pos < rp {
                    let ans = Self::pragma_op_ans(cix, e);
                    return (ans, rp.min(inv_hi));
                }
                if pos == rp {
                    return top_yes((rp + 1).min(inv_hi));
                }
            }
            return (Self::pragma_op_ans(cix, e), inv_hi);
        }

        // Function-like macro invocation:
        // `inv.lo..lparen + 1` (name + A13 + `(`) answers `Yes` (live TOP/DIR invocation),
        // unless `TOP` and inside `client_skipped`.
        let has_file_lparen =
            puncts.first().is_some_and(|&p| p != x.end && (!x.name.is_file() || p > x.name));
        if has_file_lparen {
            let lp = puncts[0].to_raw() - base.to_raw();
            if pos <= lp {
                return top_yes((lp + 1).min(inv_hi));
            }
        }

        // Punctuation `,` or `)` (always 1 byte) answers `Yes` (unless `TOP` client-skipped).
        let loc = base.with_offset(pos);
        if puncts.binary_search(&loc).is_ok() {
            return top_yes((pos + 1).min(inv_hi));
        }

        // Inside an argument between two file puncts (or `inv.lo`..first punct / last punct..`inv_hi`).
        let p_after = puncts.partition_point(|&p| p < loc);
        let seg_lo = if p_after > 0 {
            (puncts[p_after - 1].to_raw() - base.to_raw()) + 1
        } else {
            inv.lo.to_raw() - base.to_raw()
        };
        let seg_hi = if let Some(&p) = puncts.get(p_after) {
            (p.to_raw() - base.to_raw()).min(inv_hi)
        } else {
            inv_hi
        };
        if seg_lo >= seg_hi {
            return top_yes(inv_hi);
        }

        // 0-parameter function-like macro (`#define F() 1` called `F( /* c */ )`):
        // no argument exists; whitespace between two compiled tokens `(` and `)` is `Yes`.
        if def.params.is_empty() {
            return top_yes(seg_hi);
        }

        // Locate which argument index `arg_idx` corresponds to `[seg_lo, seg_hi)`.
        let arg_idx = self.find_arg_for_segment(e, base, puncts, p_after, seg_lo, seg_hi);

        // Scan file tokens of `arg_idx` lying in `[seg_lo, seg_hi)` without allocating.
        let mut first_tok: Option<(u32, Loc)> = None;
        let mut prev_tok: Option<(u32, Loc)> = None;
        let mut next_tok: Option<(u32, Loc)> = None;
        if let Some(a_idx) = arg_idx
            && let Some(arg) = self.args(ExpIx(e)).nth(a_idx)
        {
            for &t in arg.toks {
                if !t.is_file() || sm.same_entry_distance(base, t).is_none() {
                    continue;
                }
                let off = t.to_raw() - base.to_raw();
                if off < seg_lo || off >= seg_hi {
                    continue;
                }
                if first_tok.is_none_or(|(fo, _)| off < fo) {
                    first_tok = Some((off, t));
                }
                if off <= pos && prev_tok.is_none_or(|(po, _)| off > po) {
                    prev_tok = Some((off, t));
                }
                if off > pos && next_tok.is_none_or(|(no, _)| off < no) {
                    next_tok = Some((off, t));
                }
            }
        }

        // Empty argument (no file tokens in `[seg_lo, seg_hi)`): A16.
        let Some((first_off, first_loc)) = first_tok else {
            let ans = match arg_idx {
                Some(a_idx) => self.empty_arg_ans(ix, e, a_idx),
                None => ByteAns::Unknown(NotKnown::Unrecorded),
            };
            return (ans, seg_hi);
        };

        // Before the argument's first token: A14 (answer of the first token).
        if pos < first_off {
            let mut state = EvalState::new();
            let ans = self.eval_token(sm, ix, cix, first_loc, ctx, &mut state).to_byte_ans();
            return (ans, first_off);
        }

        let (tok_off, tok_loc) = prev_tok.expect("pos >= first_off implies prev_tok exists");
        let run_end = next_tok.map_or(seg_hi, |(no, _)| no);

        // Check if `tok_loc` is `(` or `,` of a nested function-like / `_Pragma` invocation
        // so that bytes in `tok_off + 1 .. run_end` follow A14 / A16 for the inner argument.
        if let Some(inner) = Self::inner_open_punct(cix, tok_loc, e) {
            if pos == tok_off {
                let mut state = EvalState::new();
                let ans = self.eval_token(sm, ix, cix, tok_loc, ctx, &mut state).to_byte_ans();
                return (ans, (tok_off + 1).min(run_end));
            }
            // `pos` is strictly after `inner`'s `(` or `,` and before `next_tok` (or `seg_hi`).
            if let Some((_, nloc)) = next_tok {
                if self.is_close_punct_of(ix, nloc, inner) {
                    // Empty argument of nested invocation `inner` (A16).
                    let inner_def = &self.defs[self.exps[inner as usize].def.index()].def;
                    let ans = if inner_def.builtin == Some(Builtin::Pragma) {
                        ByteAns::Unknown(NotKnown::Unrecorded)
                    } else if inner_def.params.is_empty() {
                        let mut state = EvalState::new();
                        self.invocation_status(sm, ix, cix, inner, &mut state).to_byte_ans()
                    } else if let Some(inner_arg) = self.inner_arg_index(ix, inner, tok_loc) {
                        self.empty_arg_ans(ix, inner, inner_arg)
                    } else {
                        ByteAns::Unknown(NotKnown::Unrecorded)
                    };
                    return (ans, run_end);
                }
                // Leading trivia before `inner`'s argument's first token `nloc` (A14).
                let mut state = EvalState::new();
                let ans = self.eval_token(sm, ix, cix, nloc, ctx, &mut state).to_byte_ans();
                return (ans, run_end);
            }
        }

        // Ordinary token, nested invocation name, or nested `)` (A13 / A15).
        let mut state = EvalState::new();
        let ans = self.eval_token(sm, ix, cix, tok_loc, ctx, &mut state).to_byte_ans();
        (ans, run_end)
    }

    /// Finds the argument index of expansion `e` corresponding to file byte
    /// segment `[seg_lo, seg_hi)`.
    fn find_arg_for_segment(
        &self,
        e: u32,
        base: Loc,
        puncts: &[Loc],
        p_after: usize,
        seg_lo: u32,
        seg_hi: u32,
    ) -> Option<usize> {
        let n_args = self.args(ExpIx(e)).len();
        if n_args == 0 {
            return None;
        }
        // Fast path: all separators (`(`, `,`..., `)`) are in the file (`puncts.len() == n_args + 1`).
        if puncts.len() == n_args + 1 && p_after >= 1 && p_after - 1 < n_args {
            return Some(p_after - 1);
        }
        // General path (e.g. `(` or `,` came from a macro): match by token or closing punct `hi`.
        let seg_lo_loc = base.with_offset(seg_lo);
        let seg_hi_loc = base.with_offset(seg_hi);
        for (j, a) in self.args(ExpIx(e)).enumerate() {
            if a.toks.iter().any(|&t| t.is_file() && seg_lo_loc <= t && t < seg_hi_loc) {
                return Some(j);
            }
            if a.toks.is_empty() && a.span.hi == seg_hi_loc {
                return Some(j);
            }
        }
        // Fallback for `OPEN v)` with 1 argument when `(` came from a macro.
        (n_args == 1).then_some(0)
    }

    /// Returns `Some(inner)` when `loc` is `(` or `,` (not `)`) of a nested
    /// invocation `inner != outer`.
    fn inner_open_punct(cix: &CompiledIndex, loc: Loc, outer: u32) -> Option<u32> {
        let i = cix.open_puncts.partition_point(|&(l, _)| l < loc);
        cix.open_puncts[i..]
            .iter()
            .take_while(|&&(l, _)| l == loc)
            .find_map(|&(_, e)| (e != outer).then_some(e))
    }

    /// True if `loc` is `,` or `)` of invocation `exp`.
    fn is_close_punct_of(&self, ix: &FateIndex, loc: Loc, exp: u32) -> bool {
        if self.exps[exp as usize].end == loc {
            return true;
        }
        FateIndex::find(&ix.puncts, loc, |e| e == exp).is_some()
    }

    /// Argument index opened by `open_loc` (`(` -> 0, k-th `,` -> k) of `exp`.
    fn inner_arg_index(&self, ix: &FateIndex, exp: u32, open_loc: Loc) -> Option<usize> {
        let mut idx = 0usize;
        let x = &self.exps[exp as usize];
        let mut found = false;
        // Count how many puncts of `exp` precede `open_loc` (all puncts of `exp`
        // except `)` are `(` and separating `,`s).
        for &(l, e) in &ix.puncts {
            if e != exp || l == x.end {
                continue;
            }
            if l < open_loc {
                idx += 1;
            } else if l == open_loc {
                found = true;
            }
        }
        found.then_some(idx)
    }

    /// A16: answer for an empty argument `arg_idx` of expansion `e`.
    fn empty_arg_ans(&self, ix: &FateIndex, e: u32, arg_idx: usize) -> ByteAns {
        if self.flags(ExpIx(e)).contains(ExpFlags::REGROUPED) {
            return ByteAns::Unknown(NotKnown::Unrecorded);
        }
        let def = &self.defs[self.exps[e as usize].def.index()].def;
        let taken = ix.va_taken(e);
        // If this is the variadic parameter and `__VA_OPT__` was tested, the
        // emptiness of this argument decided `__VA_OPT__` -> parameter IS used.
        if def.variadic && arg_idx + 1 == def.params.len() && taken.is_some() {
            return ByteAns::Unknown(NotKnown::NoToken);
        }
        let mut used = false;
        let mut unknown = false;
        crate::expand::for_each_param_use(def, self.va_opt, |p, u| {
            if p as usize != arg_idx {
                return;
            }
            if u.in_va_opt {
                match taken {
                    Some(true) => used = true,
                    Some(false) => {}
                    None => unknown = true,
                }
            } else {
                used = true;
            }
        });
        if used {
            ByteAns::Unknown(NotKnown::NoToken)
        } else if unknown {
            ByteAns::Unknown(NotKnown::Unrecorded)
        } else {
            ByteAns::No(NotCompiled::Dropped)
        }
    }

    /// Evaluates token `l` in stream `ctx` using the sink walk, following
    /// `Stringized` / `Pasted` made tokens and `Invoked` liveness under `state`.
    fn eval_token(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        cix: &CompiledIndex,
        l: Loc,
        ctx: Ctx,
        state: &mut EvalState,
    ) -> FateOutcome {
        struct CompiledSink<'a> {
            r: &'a PpRecord,
            sm: &'a SourceManager,
            ix: &'a FateIndex,
            cix: &'a CompiledIndex,
            state: &'a mut EvalState,
            counts: bool,
            first_open: Option<NotKnown>,
        }

        impl WalkSink for CompiledSink<'_> {
            fn step(&mut self) -> bool {
                self.state.take_step()
            }

            fn emit(&mut self, fate: Fate, at: Loc, pragma_exp: Option<ExpIx>) -> ControlFlow<()> {
                let out = match fate {
                    Fate::Delivered { at: del } => {
                        let site = self.sm.expansion_loc(del);
                        if self.cix.is_client_skipped(self.sm, site) {
                            FateOutcome::Open(NotKnown::ClientSkipped)
                        } else {
                            match self.r.inst_kind_of_loc(self.sm, self.cix, site) {
                                InstKind::Normal => FateOutcome::Counts,
                                InstKind::Prefix => FateOutcome::Open(NotKnown::Prefix),
                                InstKind::Discarded => FateOutcome::Open(NotKnown::Discarded),
                            }
                        }
                    }
                    Fate::Stringized { made } | Fate::Pasted { made } => {
                        if let Some(m) = self.r.made(self.sm, made) {
                            let mctx = m.exp.map_or(DIR, |e| self.ix.ctx_of(e.0));
                            self.r.eval_token(self.sm, self.ix, self.cix, made, mctx, self.state)
                        } else {
                            FateOutcome::Open(NotKnown::Unrecorded)
                        }
                    }
                    Fate::Invoked { exp } => {
                        self.r.invocation_status(self.sm, self.ix, self.cix, exp.0, self.state)
                    }
                    Fate::Directive { .. } => {
                        if let Some(pe) = pragma_exp {
                            PpRecord::pragma_op_outcome(self.cix, pe.0)
                        } else {
                            let site = self.sm.expansion_loc(at);
                            self.r.dir_outcome_at(self.sm, self.cix, site)
                        }
                    }
                    Fate::Dropped { .. } => FateOutcome::NotCounts,
                    Fate::Unrecorded => FateOutcome::Open(NotKnown::Unrecorded),
                };
                match out {
                    FateOutcome::Counts => {
                        self.counts = true;
                        ControlFlow::Break(())
                    }
                    FateOutcome::NotCounts => ControlFlow::Continue(()),
                    FateOutcome::Open(why) => {
                        self.first_open.get_or_insert(why);
                        if self.state.exhausted {
                            ControlFlow::Break(())
                        } else {
                            ControlFlow::Continue(())
                        }
                    }
                }
            }
        }

        let mut sink =
            CompiledSink { r: self, sm, ix, cix, state, counts: false, first_open: None };
        self.walk_with_sink(sm, ix, l, ctx, &mut sink);
        if sink.counts {
            FateOutcome::Counts
        } else if sink.state.exhausted {
            FateOutcome::Open(NotKnown::Unrecorded)
        } else if let Some(why) = sink.first_open {
            FateOutcome::Open(why)
        } else {
            FateOutcome::NotCounts
        }
    }

    /// Decides whether invocation `exp` is live (2.6) under shared `state`.
    #[allow(clippy::too_many_lines)]
    fn invocation_status(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        cix: &CompiledIndex,
        exp: u32,
        state: &mut EvalState,
    ) -> FateOutcome {
        if !state.take_step() {
            return FateOutcome::Open(NotKnown::Unrecorded);
        }
        let Some(x) = self.exps.get(exp as usize) else {
            return FateOutcome::Open(NotKnown::Unrecorded);
        };
        let ctx = ix.ctx_of(exp);
        match ctx {
            TOP => {
                let site = sm.expansion_loc(x.name);
                if cix.is_client_skipped(sm, site) {
                    return FateOutcome::Open(NotKnown::ClientSkipped);
                }
                match self.inclusion_of(sm, site) {
                    IncContext::Main => FateOutcome::Counts,
                    IncContext::Inclusion(i) => match cix.inst_kind(Instance::Inclusion(i)) {
                        InstKind::Normal => FateOutcome::Counts,
                        InstKind::Prefix => FateOutcome::Open(NotKnown::Prefix),
                        InstKind::Discarded => FateOutcome::Open(NotKnown::Discarded),
                    },
                    IncContext::Imported { .. } => FateOutcome::Open(NotKnown::Prefix),
                    IncContext::Builtin | IncContext::Unknown => {
                        FateOutcome::Open(NotKnown::Unrecorded)
                    }
                }
            }
            DIR => {
                let site = sm.expansion_loc(x.name);
                self.dir_outcome_at(sm, cix, site)
            }
            Ctx(parent, arg) => {
                if !state.push_exp(exp) {
                    return FateOutcome::Open(NotKnown::Unrecorded);
                }
                let res =
                    self.eval_arg_invocation_result(sm, ix, cix, exp, Ctx(parent, arg), state);
                state.pop_exp();
                res
            }
        }
    }

    /// Evaluates whether any token of invocation `exp`'s result (in argument
    /// pre-expansion stream `ctx`) counts (2.6 bullet 3).
    #[allow(clippy::too_many_lines)]
    fn eval_arg_invocation_result(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        cix: &CompiledIndex,
        exp: u32,
        ctx: Ctx,
        state: &mut EvalState,
    ) -> FateOutcome {
        let x = &self.exps[exp as usize];
        let def = &self.defs[x.def.index()].def;
        let mades = cix.mades_of(exp);

        // Empty result (no entry and no mades, e.g. `EMPTY`, `QUIET(...)`, `_Pragma(...)`).
        if !x.entry.is_valid() && mades.is_empty() {
            return FateOutcome::Open(NotKnown::NoToken);
        }

        // Non-`_Pragma` builtin or trivial single-token expansion.
        if def.builtin == Some(Builtin::Pragma) {
            return FateOutcome::Open(NotKnown::NoToken);
        }
        if def.builtin.is_some() || matches!(self.row(x.entry), Some((EntryKind::Single, _))) {
            return if x.entry.is_valid() {
                self.eval_token(sm, ix, cix, x.entry, ctx, state)
            } else {
                FateOutcome::Open(NotKnown::NoToken)
            };
        }

        // General `Body` expansion.
        if self.flags(ExpIx(exp)).contains(ExpFlags::REGROUPED)
            || !matches!(self.row(x.entry), Some((EntryKind::Body, _)))
        {
            return FateOutcome::Open(NotKnown::Unrecorded);
        }

        let mut any_tok = false;
        let mut first_open: Option<NotKnown> = None;
        let elided = self.flags(ExpIx(exp)).contains(ExpFlags::VA_ELIDED);
        let taken = ix.va_taken(exp);

        // (i) Active plain body tokens.
        let mut stop = false;
        for_each_body_class(def, self.va_opt, |b, class| {
            if stop || class & OPERATOR != 0 {
                return;
            }
            if class & IN_VA_OPT != 0 {
                match taken {
                    Some(true) => {}
                    Some(false) => return,
                    None => {
                        any_tok = true;
                        first_open.get_or_insert(NotKnown::Unrecorded);
                        return;
                    }
                }
            }
            if class & GNU_COMMA != 0 && elided {
                return;
            }
            let Some(&(off, _)) = def.rel.get(b) else {
                any_tok = true;
                first_open.get_or_insert(NotKnown::Unrecorded);
                return;
            };
            any_tok = true;
            let inst = x.entry.with_offset(off);
            match self.eval_token(sm, ix, cix, inst, ctx, state) {
                FateOutcome::Counts => stop = true,
                FateOutcome::NotCounts => {}
                FateOutcome::Open(why) => {
                    first_open.get_or_insert(why);
                    if state.exhausted {
                        stop = true;
                    }
                }
            }
        });
        if stop {
            return if state.exhausted {
                FateOutcome::Open(NotKnown::Unrecorded)
            } else {
                FateOutcome::Counts
            };
        }

        // (ii) Non-`InvalidPaste` made tokens (`#`, `##`).
        for &m in mades {
            any_tok = true;
            match self.eval_token(sm, ix, cix, m, ctx, state) {
                FateOutcome::Counts => return FateOutcome::Counts,
                FateOutcome::NotCounts => {}
                FateOutcome::Open(why) => {
                    first_open.get_or_insert(why);
                    if state.exhausted {
                        return FateOutcome::Open(NotKnown::Unrecorded);
                    }
                }
            }
        }

        // (iii) Active non-`#x` parameter uses: check every `MacroArg` entry `(base, len)`.
        crate::expand::for_each_param_use(def, self.va_opt, |_, u| {
            if stop {
                return;
            }
            if u.in_va_opt {
                match taken {
                    Some(true) => {}
                    Some(false) => return,
                    None => {
                        any_tok = true;
                        first_open.get_or_insert(NotKnown::Unrecorded);
                        return;
                    }
                }
            }
            let hashed = u.tok > 0
                && def.body.get(u.tok as usize - 1).is_some_and(|t| t.is_punct(Punct::Hash));
            if u.kind == ParamUse::Stringized && hashed {
                return; // covered by (ii) `mades`
            }
            let Some(&(off, _)) = def.rel.get(u.tok as usize) else {
                any_tok = true;
                first_open.get_or_insert(NotKnown::Unrecorded);
                return;
            };
            let param_loc = x.entry.with_offset(off);
            for &(_, _, base, len) in ix.copies_slice(param_loc) {
                any_tok = true;
                match self.eval_macro_arg_entry(sm, ix, cix, base, len, ctx, state) {
                    FateOutcome::Counts => {
                        stop = true;
                        return;
                    }
                    FateOutcome::NotCounts => {}
                    FateOutcome::Open(why) => {
                        first_open.get_or_insert(why);
                        if state.exhausted {
                            stop = true;
                            return;
                        }
                    }
                }
            }
        });
        if stop {
            return if state.exhausted {
                FateOutcome::Open(NotKnown::Unrecorded)
            } else {
                FateOutcome::Counts
            };
        }

        if !any_tok {
            FateOutcome::Open(NotKnown::NoToken)
        } else if let Some(why) = first_open {
            FateOutcome::Open(why)
        } else {
            FateOutcome::NotCounts
        }
    }

    /// Evaluates whether any real token inside `MacroArg` entry `[base, base+len)`
    /// read in stream `ctx` counts, without walking phantom offsets between
    /// coalesced tokens.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn eval_macro_arg_entry(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        cix: &CompiledIndex,
        base: Loc,
        len: u32,
        ctx: Ctx,
        state: &mut EvalState,
    ) -> FateOutcome {
        if !state.take_step() {
            return FateOutcome::Open(NotKnown::Unrecorded);
        }
        let hi = base.with_offset(len.max(1));

        match ctx {
            TOP => {
                let site = sm.expansion_loc(base);
                if cix.is_client_skipped(sm, site) {
                    return FateOutcome::Open(NotKnown::ClientSkipped);
                }
                match self.inst_kind_of_loc(sm, cix, site) {
                    InstKind::Prefix => return FateOutcome::Open(NotKnown::Prefix),
                    InstKind::Discarded => return FateOutcome::Open(NotKnown::Discarded),
                    InstKind::Normal => {}
                }
                if ix.delivered_in(base, hi) > 0 {
                    return FateOutcome::Counts;
                }
            }
            DIR => {
                if ix.delivered_in(base, hi) > 0 {
                    return FateOutcome::Counts;
                }
            }
            Ctx(..) => {}
        }

        let mut base_accounted = false;
        let mut first_open: Option<NotKnown> = None;

        // 1. Collected argument tokens in `[base, hi)` in stream `ctx`.
        let i = ix.arg_of.partition_point(|&(t, _, _)| t < base);
        for &(t, e, _) in &ix.arg_of[i..] {
            if t >= hi {
                break;
            }
            if ix.ctx_of(e) != ctx {
                continue;
            }
            if t == base {
                base_accounted = true;
            }
            match self.eval_token(sm, ix, cix, t, ctx, state) {
                FateOutcome::Counts => return FateOutcome::Counts,
                FateOutcome::NotCounts => {}
                FateOutcome::Open(why) => {
                    first_open.get_or_insert(why);
                    if state.exhausted {
                        return FateOutcome::Open(NotKnown::Unrecorded);
                    }
                }
            }
        }

        // 2. Paste / stringize operands in `[base, hi)`.
        let i = ix.ops.partition_point(|&(t, _, _)| t < base);
        for &(t, _, _) in &ix.ops[i..] {
            if t >= hi {
                break;
            }
            if t == base {
                base_accounted = true;
            }
            match self.eval_token(sm, ix, cix, t, ctx, state) {
                FateOutcome::Counts => return FateOutcome::Counts,
                FateOutcome::NotCounts => {}
                FateOutcome::Open(why) => {
                    first_open.get_or_insert(why);
                    if state.exhausted {
                        return FateOutcome::Open(NotKnown::Unrecorded);
                    }
                }
            }
        }

        // 3. Invocation names and punctuation in `[base, hi)` in stream `ctx`.
        let i = ix.names.partition_point(|&(t, _)| t < base);
        for &(t, e) in &ix.names[i..] {
            if t >= hi {
                break;
            }
            if ix.ctx_of(e) != ctx {
                continue;
            }
            if t == base {
                base_accounted = true;
            }
            match self.invocation_status(sm, ix, cix, e, state) {
                FateOutcome::Counts => return FateOutcome::Counts,
                FateOutcome::NotCounts => {}
                FateOutcome::Open(why) => {
                    first_open.get_or_insert(why);
                    if state.exhausted {
                        return FateOutcome::Open(NotKnown::Unrecorded);
                    }
                }
            }
        }
        let i = ix.puncts.partition_point(|&(t, _)| t < base);
        for &(t, e) in &ix.puncts[i..] {
            if t >= hi {
                break;
            }
            if ix.ctx_of(e) != ctx {
                continue;
            }
            if t == base {
                base_accounted = true;
            }
            match self.invocation_status(sm, ix, cix, e, state) {
                FateOutcome::Counts => return FateOutcome::Counts,
                FateOutcome::NotCounts => {}
                FateOutcome::Open(why) => {
                    first_open.get_or_insert(why);
                    if state.exhausted {
                        return FateOutcome::Open(NotKnown::Unrecorded);
                    }
                }
            }
        }

        // 4. `_Pragma` operands in `[base, hi)` in stream `ctx`.
        let i = ix.pragma_ops.partition_point(|&(t, _)| t < base);
        for &(t, e) in &ix.pragma_ops[i..] {
            if t >= hi {
                break;
            }
            if ix.ctx_of(e) != ctx {
                continue;
            }
            if t == base {
                base_accounted = true;
            }
            match Self::pragma_op_outcome(cix, e) {
                FateOutcome::Counts => return FateOutcome::Counts,
                FateOutcome::NotCounts => {}
                FateOutcome::Open(why) => {
                    first_open.get_or_insert(why);
                }
            }
        }

        // 5. Builtin operands covering `base`.
        if let Some(e) = ix.builtin(sm, base, ctx) {
            base_accounted = true;
            match self.invocation_status(sm, ix, cix, e, state) {
                FateOutcome::Counts => return FateOutcome::Counts,
                FateOutcome::NotCounts => {}
                FateOutcome::Open(why) => {
                    first_open.get_or_insert(why);
                    if state.exhausted {
                        return FateOutcome::Open(NotKnown::Unrecorded);
                    }
                }
            }
        }

        // 6. Tokens leaving `ctx`:
        match ctx {
            TOP => {}
            DIR => {
                let dir_out = self.dir_outcome_at(sm, cix, sm.expansion_loc(base));
                if !base_accounted {
                    base_accounted = true;
                    match dir_out {
                        FateOutcome::Counts => return FateOutcome::Counts,
                        FateOutcome::NotCounts => {}
                        FateOutcome::Open(why) => {
                            first_open.get_or_insert(why);
                        }
                    }
                } else if dir_out != FateOutcome::NotCounts && len > 1 {
                    // A later token in the coalesced entry may have reached the
                    // directive directly without appearing in `runs`.
                    first_open.get_or_insert(NotKnown::NoToken);
                }
            }
            Ctx(p2, a2) => {
                if self.flags(ExpIx(p2)).contains(ExpFlags::REGROUPED) {
                    first_open.get_or_insert(NotKnown::Unrecorded);
                } else {
                    let def2 = &self.defs[self.exps[p2 as usize].def.index()].def;
                    let taken2 = ix.va_taken(p2);
                    let mut has_plain = false;
                    let mut unknown_va = false;
                    crate::expand::for_each_param_use(def2, self.va_opt, |p, u| {
                        if p != a2 {
                            return;
                        }
                        if u.in_va_opt {
                            match taken2 {
                                Some(true) => {}
                                Some(false) => return,
                                None => {
                                    unknown_va = true;
                                    return;
                                }
                            }
                        }
                        let hashed = u.tok > 0
                            && def2
                                .body
                                .get(u.tok as usize - 1)
                                .is_some_and(|t| t.is_punct(Punct::Hash));
                        if u.kind != ParamUse::PasteOperand
                            && !(u.kind == ParamUse::Stringized && hashed)
                        {
                            has_plain = true;
                        }
                    });
                    if unknown_va {
                        first_open.get_or_insert(NotKnown::Unrecorded);
                    } else if !has_plain {
                        // Every unconsumed token in `[base, hi)` is dropped by `p2`.
                        base_accounted = true;
                    } else {
                        let parent_ctx = ix.ctx_of(p2);
                        for (cb, clen) in ix.spelled_in_range(base, hi) {
                            if sm.immediate_spelling_loc(cb) == base {
                                base_accounted = true;
                            }
                            match self
                                .eval_macro_arg_entry(sm, ix, cix, cb, clen, parent_ctx, state)
                            {
                                FateOutcome::Counts => return FateOutcome::Counts,
                                FateOutcome::NotCounts => {}
                                FateOutcome::Open(why) => {
                                    first_open.get_or_insert(why);
                                    if state.exhausted {
                                        return FateOutcome::Open(NotKnown::Unrecorded);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if !base_accounted {
            first_open.get_or_insert(NotKnown::Unrecorded);
        }
        match first_open {
            Some(why) => FateOutcome::Open(why),
            None => FateOutcome::NotCounts,
        }
    }

    /// Instance kind of file location `site`.
    fn inst_kind_of_loc(&self, sm: &SourceManager, cix: &CompiledIndex, site: Loc) -> InstKind {
        match self.inclusion_of(sm, site) {
            IncContext::Inclusion(i) => cix.inst_kind(Instance::Inclusion(i)),
            IncContext::Imported { .. } => InstKind::Prefix,
            IncContext::Main | IncContext::Builtin | IncContext::Unknown => InstKind::Normal,
        }
    }

    /// Answer of `_Pragma` invocation `e`'s operand from `pragma_op_info`.
    fn pragma_op_ans(cix: &CompiledIndex, e: u32) -> ByteAns {
        let Some(packed) = cix.pragma_op_packed(e) else {
            return ByteAns::Unknown(NotKnown::Unrecorded);
        };
        let unused = packed & PRAGMA_OP_UNUSED_TEXT != 0;
        let disp = PragmaDisposition::from_u8((packed >> PRAGMA_OP_DISP_SHIFT) as u8)
            .unwrap_or(PragmaDisposition::None);
        pragma_rest_ans(disp, unused)
    }

    fn pragma_op_outcome(cix: &CompiledIndex, e: u32) -> FateOutcome {
        Self::pragma_op_ans(cix, e).to_fate_outcome()
    }

    /// Outcome of the directive line (`dirs` or `mod_dirs`) containing file
    /// location `site`.
    fn dir_outcome_at(&self, sm: &SourceManager, cix: &CompiledIndex, site: Loc) -> FateOutcome {
        match self.inclusion_of(sm, site) {
            IncContext::Inclusion(i)
                if cix.inst_kind(Instance::Inclusion(i)) == InstKind::Prefix =>
            {
                return FateOutcome::Open(NotKnown::Prefix);
            }
            IncContext::Imported { .. } => return FateOutcome::Open(NotKnown::Prefix),
            _ => {}
        }
        if let Some((h, _, info)) = cix.dir_at(site) {
            let Some((kind, unused, uneval, pragma)) = decode_dir_info(info) else {
                return FateOutcome::Open(NotKnown::Unrecorded);
            };
            return self.directive_rest_ans(cix, h, kind, unused, uneval, pragma).to_fate_outcome();
        }
        if let Some((_, _, flags)) = cix.mod_dir_at(site) {
            return if flags & MOD_DIR_HAS_ATTRS != 0 {
                FateOutcome::Open(NotKnown::Operand)
            } else if flags != 0 {
                FateOutcome::Open(NotKnown::Unrecorded)
            } else {
                FateOutcome::Counts
            };
        }
        FateOutcome::Open(NotKnown::Unrecorded)
    }

    /// Combined per-byte run across all entered instances of `file` starting at
    /// `pos` within `pos..limit` (zero heap allocation).
    #[allow(clippy::too_many_arguments)]
    fn file_run(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        cix: &CompiledIndex,
        file: FileId,
        instances: &[(FileId, Instance)],
        pos: u32,
        limit: u32,
    ) -> (ByteAns, u32) {
        if instances.is_empty() {
            let g = self.gaps();
            let ans = if g.contains(RecordFlags::RESTORED)
                || g.contains(RecordFlags::IMPORTED)
                || self.image_of_file(file).is_some()
                || self.prefix_main_files.contains(&file)
            {
                ByteAns::Unknown(NotKnown::Prefix)
            } else {
                ByteAns::No(NotCompiled::NotEntered)
            };
            return (ans, limit);
        }
        if instances.len() == 1 {
            let inst = instances[0].1;
            let Some((_, base)) = self.resolve_instance(sm, inst) else {
                return (ByteAns::Unknown(NotKnown::Buffer), limit);
            };
            return self.instance_run(sm, ix, cix, file, base, cix.inst_kind(inst), pos, limit);
        }

        // Multiple instances (2.4): `Yes` wins if some instance answers `Yes` on
        // `[pos, hi)`; else first `Unknown`, else first `No`, over the minimum
        // uniform span across all instances.
        let mut min_end = limit;
        let mut any_yes = false;
        let mut yes_end = 0u32;
        let mut first_unknown: Option<NotKnown> = None;
        let mut first_no: Option<NotCompiled> = None;

        for &(_, inst) in instances {
            let Some((_, base)) = self.resolve_instance(sm, inst) else { continue };
            let (ans, end) =
                self.instance_run(sm, ix, cix, file, base, cix.inst_kind(inst), pos, limit);
            min_end = min_end.min(end);
            match ans {
                ByteAns::Yes => {
                    any_yes = true;
                    yes_end = yes_end.max(end);
                }
                ByteAns::Unknown(why) => {
                    first_unknown.get_or_insert(why);
                }
                ByteAns::No(why) => {
                    first_no.get_or_insert(why);
                }
            }
        }

        if any_yes {
            (ByteAns::Yes, yes_end.min(limit))
        } else if let Some(why) = first_unknown {
            (ByteAns::Unknown(why), min_end)
        } else if let Some(why) = first_no {
            (ByteAns::No(why), min_end)
        } else {
            (ByteAns::Unknown(NotKnown::Buffer), min_end)
        }
    }
}

/// Keeps only outermost non-overlapping spans, sorted by `lo`.
fn keep_outermost_invs(sm: &SourceManager, mut spans: Vec<InvSpan>) -> Vec<InvSpan> {
    spans.sort_by(|a, b| a.lo.cmp(&b.lo).then_with(|| b.hi.cmp(&a.hi)));
    let mut out: Vec<InvSpan> = Vec::with_capacity(spans.len());
    for s in spans {
        if let Some(last) = out.last()
            && sm.same_entry_distance(last.lo, s.lo).is_some()
            && s.lo < last.hi
        {
            continue;
        }
        out.push(s);
    }
    out
}

record_methods! {
    /// Whether this translation unit compiled every byte of `range` in `file`
    /// (`spec/pp.md` "Compiled bytes", WP-5535).
    ///
    /// Returns [`Compiled::Yes`] when every byte of `range` is compiled in some
    /// entered instance of `file`, or the answer of the first non-`Yes` byte
    /// (`at`). Empty ranges answer [`Compiled::Yes`] after the record and
    /// buffer checks.
    pub fn compiled(&self, sm: &SourceManager, file: FileId, range: Range<u32>) -> Compiled {
        if let Err(c) = self.check_record_and_file(sm, file, range.clone()) {
            return c;
        }
        if range.is_empty() {
            return Compiled::Yes;
        }
        let ix = self.fate_index(sm);
        let cix = self.compiled_index(sm, &ix);
        let instances = cix.instances_for(file);
        let mut pos = range.start;
        while pos < range.end {
            let (ans, end) = self.file_run(sm, &ix, &cix, file, instances, pos, range.end);
            if ans != ByteAns::Yes {
                return ans.to_compiled(pos);
            }
            debug_assert!(end > pos);
            pos = end.max(pos + 1);
        }
        Compiled::Yes
    }

    /// Whether one entered `instance` of a file compiled every byte of `range`
    /// (`spec/pp.md` "Compiled bytes", WP-5535).
    ///
    /// For an instance that was not entered (`Instance::Main` with no main
    /// file, or `Instance::Inclusion` whose outcome is not
    /// [`IncOutcome::Entered`]) this answers [`Compiled::Unknown`] with
    /// [`NotKnown::Buffer`] (after the record check).
    pub fn compiled_in(
        &self,
        sm: &SourceManager,
        instance: Instance,
        range: Range<u32>,
    ) -> Compiled {
        if self.is_bad_record() {
            return Compiled::Unknown { at: range.start, why: NotKnown::Record };
        }
        let Some((file, base)) = self.resolve_instance(sm, instance) else {
            return Compiled::Unknown { at: range.start, why: NotKnown::Buffer };
        };
        if let Err(c) = self.check_record_and_file(sm, file, range.clone()) {
            return c;
        }
        if range.is_empty() {
            return Compiled::Yes;
        }
        let ix = self.fate_index(sm);
        let cix = self.compiled_index(sm, &ix);
        let inst_kind = cix.inst_kind(instance);
        let mut pos = range.start;
        while pos < range.end {
            let (ans, end) =
                self.instance_run(sm, &ix, &cix, file, base, inst_kind, pos, range.end);
            if ans != ByteAns::Yes {
                return ans.to_compiled(pos);
            }
            debug_assert!(end > pos);
            pos = end.max(pos + 1);
        }
        Compiled::Yes
    }

    /// The compiled-bytes dump (`-fkiln-dump-pp-record=compiled`, WP-5535):
    /// maximal contiguous byte ranges per source file with their answer,
    /// `at`, and `why`. Identical format under `-E` and the full parse.
    pub fn dump_compiled(&self, sm: &SourceManager) -> String {
        let mut out = String::new();
        for file in sm.file_ids() {
            if !is_source_file_buffer(sm, file) {
                continue;
            }
            let name = sm.file_name(file);
            let len = sm.file_len(file).unwrap_or(0);
            if len == 0 {
                write_compiled_line(&mut out, name, 0, 0, self.compiled(sm, file, 0..0));
                continue;
            }
            if let Err(c) = self.check_record_and_file(sm, file, 0..len) {
                write_compiled_line(&mut out, name, 0, len, c);
                continue;
            }
            let ix = self.fate_index(sm);
            let cix = self.compiled_index(sm, &ix);
            let instances = cix.instances_for(file);
            let mut pos = 0u32;
            let mut cur_lo = 0u32;
            let mut cur_ans: Option<ByteAns> = None;
            while pos < len {
                let (ans, end) = self.file_run(sm, &ix, &cix, file, instances, pos, len);
                let next = end.max(pos + 1).min(len);
                match cur_ans {
                    Some(prev) if prev == ans => {}
                    Some(prev) => {
                        write_compiled_line(&mut out, name, cur_lo, pos, prev.to_compiled(cur_lo));
                        cur_lo = pos;
                        cur_ans = Some(ans);
                    }
                    None => {
                        cur_lo = pos;
                        cur_ans = Some(ans);
                    }
                }
                pos = next;
            }
            if let Some(prev) = cur_ans {
                write_compiled_line(&mut out, name, cur_lo, len, prev.to_compiled(cur_lo));
            }
        }
        out
    }
}

fn write_compiled_line(out: &mut String, name: &str, lo: u32, hi: u32, c: Compiled) {
    match c {
        Compiled::Yes => {
            let _ = writeln!(out, "compiled {name} {lo}..{hi} yes");
        }
        Compiled::No { at, why } => {
            let _ = writeln!(out, "compiled {name} {lo}..{hi} no {} at {at}", why.as_str());
        }
        Compiled::Unknown { at, why } => {
            let _ = writeln!(out, "compiled {name} {lo}..{hi} unknown {} at {at}", why.as_str());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_lex::{Std, TokKind};
    use kiln_source::SourceManager;
    use kiln_source::symbol::Interner;

    use super::{
        COMPILED_BOUNDARY_STEPS, COMPILED_EVAL_STEPS, Compiled, NotKnown, PpRecord, STEP_BUDGET,
    };
    use crate::{PpOptions, PpRecordScope, Preprocessor};

    fn run_pp(src: String) -> (SourceManager, kiln_source::FileId, PpRecord) {
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", src).unwrap();
        let rec = {
            let interner = Interner::new();
            let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let mut opts = PpOptions::new(Std::Cxx26);
            opts.pp_record = true;
            opts.pp_record_scope = PpRecordScope::Full;
            let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
            pp.enter_main_file(file);
            while pp.next().kind != TokKind::Eof {}
            *pp.take_record().unwrap()
        };
        (sm, file, rec)
    }

    /// Cost test (section 6, item 10): a range over a delivered run of 100,000
    /// tokens takes a constant number of boundary steps.
    #[test]
    fn delivered_run_100k_tokens_is_constant_steps() {
        let mut src = String::with_capacity(200_000);
        src.push_str("int s = 0");
        for _ in 0..50_000 {
            src.push_str(" + 1");
        }
        src.push_str(";\n");
        let len = u32::try_from(src.len()).unwrap();
        let (sm, file, rec) = run_pp(src);
        // Warm the index once, then measure.
        assert_eq!(rec.compiled(&sm, file, 0..1), Compiled::Yes);
        COMPILED_BOUNDARY_STEPS.with(|c| c.set(0));
        COMPILED_EVAL_STEPS.with(|c| c.set(0));
        assert_eq!(rec.compiled(&sm, file, 0..len), Compiled::Yes);
        let bsteps = COMPILED_BOUNDARY_STEPS.with(std::cell::Cell::get);
        let esteps = COMPILED_EVAL_STEPS.with(std::cell::Cell::get);
        assert_eq!(bsteps, 1, "100k-token delivered run must be 1 boundary step, got {bsteps}");
        assert_eq!(esteps, 0, "100k-token delivered run must take 0 walk steps, got {esteps}");
    }

    /// Cost test (section 6, item 10): doubling macros nested past the step
    /// budget fail closed with `Unknown { Unrecorded }` within the budget.
    #[test]
    fn doubling_macros_past_budget_fail_closed_within_budget() {
        let mut src = String::from("#define QUIET(...)\n");
        src.push_str("#define D0(x) QUIET(x)\n");
        for i in 1..=14 {
            let _ = writeln!(src, "#define D{i}(x) D{p}(x) D{p}(x)", p = i - 1);
        }
        let call_off = u32::try_from(src.len()).unwrap();
        src.push_str("D14(tok)\n");
        let tok_off = call_off + 4;
        let (sm, file, rec) = run_pp(src);
        // Warm index.
        assert_eq!(rec.compiled(&sm, file, 0..1), Compiled::Yes);
        COMPILED_EVAL_STEPS.with(|c| c.set(0));
        let ans = rec.compiled(&sm, file, tok_off..tok_off + 3);
        let esteps = COMPILED_EVAL_STEPS.with(std::cell::Cell::get);
        assert_eq!(
            ans,
            Compiled::Unknown { at: tok_off, why: NotKnown::Unrecorded },
            "doubling macro past budget must answer Unknown {{ Unrecorded }}"
        );
        assert!(
            esteps <= (STEP_BUDGET as usize) + 64,
            "doubling macro exceeded step budget: {esteps} > {STEP_BUDGET}"
        );
    }
}
