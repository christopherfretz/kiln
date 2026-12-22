//! Fates (WP-4967, spec/pp.md "Preprocessing record", "Fates"): what
//! became of each copy of a token written in a file, in argument text or
//! in a replacement list ([`PpRecord::fates`]).
//!
//! While recording ([`crate::PpRecordScope::Full`] only) the preprocessor
//! adds five small logs to the record: the runs of tokens it delivered to
//! its client, the `(` and `,` of every function-like invocation (and the
//! `(` and `)` of every `_Pragma`), the string operand of every `_Pragma`,
//! whether each expansion that met `__VA_OPT__` took it, and the extent of
//! every directive line. Everything else is read from the tables the record
//! already keeps and from the source manager's argument entries, in an
//! index built on the first query (and rebuilt when the record grew).
//!
//! The walk follows a token through the streams preprocessing reads: the
//! top-level stream (what the client receives), a directive's line, and
//! the pre-expansion of one argument of one invocation. In each stream a
//! token is collected as an argument, joined by a paste or stringized,
//! consumed as an invocation's name or punctuation, or it reaches the end
//! of the stream: delivered to the client, consumed by the directive, or
//! put in the pre-expanded argument, which every plain use of the
//! parameter copies (the copy is followed further) or none does (the
//! argument is dropped).

use std::fmt::Write as _;
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex, PoisonError};

use kiln_lex::{Interner, Punct, Symbol};
use kiln_source::{ExpansionKind, Loc, SourceManager, Span};

use super::{
    CondOutcome, DefSource, Dumper, EntryKind, ExpFlags, ExpIx, IX_MASK, MadeKind, NONE, Origin,
    ParamUse, PpRecord, RecordFlags, SpelledIn,
};
use crate::macros::MacroDef;
use crate::tok::PpTok;

/// What became of one copy of a written token ([`PpRecord::fates`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fate {
    /// The client (the parser, or `-E`) received it as the token at `at`.
    Delivered {
        /// The location the client received.
        at: Loc,
    },
    /// Its spelling went into the string literal made at `made` (`#x`,
    /// `#__VA_OPT__( )`).
    Stringized {
        /// The made token's location.
        made: Loc,
    },
    /// `##` joined it with a neighbour into the token made at `made`.
    Pasted {
        /// The made token's location.
        made: Loc,
    },
    /// Substituted nowhere in expansion `exp`: argument `arg` of `exp`
    /// carried it and no use of that parameter is in the result (none
    /// written, or only inside a `__VA_OPT__` not taken); or, for a
    /// replacement-list token (`arg: None`), the token itself is not in the
    /// result (inside a `__VA_OPT__` not taken, or a GNU `, ##
    /// __VA_ARGS__` comma removed with the omitted variadic argument).
    Dropped {
        /// The expansion.
        exp: ExpIx,
        /// The argument that carried it (`None`: a replacement-list token).
        arg: Option<u32>,
    },
    /// It was the name, the `(`, a `,` or the `)` of invocation `exp`, or
    /// an operand of builtin `exp` (`__has_cpp_attribute(x)`), on
    /// pre-expansion or rescan.
    Invoked {
        /// The invocation.
        exp: ExpIx,
    },
    /// A directive consumed it: a condition, an `#include` operand, a
    /// `#pragma` line, the operand of `_Pragma`. `exp` is the expansion
    /// whose result carried it into the directive (`None`: written on the
    /// directive's line).
    Directive {
        /// The expansion that carried it, if any.
        exp: Option<ExpIx>,
    },
    /// The walk is not exact here: a regrouped invocation, a gap of the
    /// record (a restored prefix, location space exhausted), a copy or a
    /// consumer the record does not show. The list is not closed.
    Unrecorded,
}

/// What the client received just before a delivered token
/// ([`PpRecord::delivered_before`], KM-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeliveredBefore {
    /// The token before it in the same delivered run: the same buffer
    /// range or expansion entry, only white space between them.
    Run,
    /// The last token of the run delivered just before its run.
    Token(Loc),
    /// It is the first token the client received.
    Start,
}

/// The result of [`PpRecord::check_fates`]: the closed-world invariant F1
/// checked against the tokens a client received.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FateCheck {
    /// Received tokens with a written place (`spelled_in` is `File`,
    /// `Arg` or `Body`).
    pub received: usize,
    /// Distinct written tokens checked: those received from, and every
    /// argument token written in a file and copied replacement-list token
    /// of an expanded definition written in a file (whose lists could
    /// claim a delivery).
    pub written: usize,
    /// Written tokens whose fates hold an [`Fate::Unrecorded`] (not
    /// checked: their list is not closed).
    pub unrecorded: usize,
    /// `(at, l)`: `l` was received from the written token `at` but is not
    /// exactly once a [`Fate::Delivered`] of `at`, or `fates(at)` delivers
    /// `l` and `l` was not received from `at`.
    pub mismatches: Vec<(Loc, Loc)>,
    /// [`PpRecord::carried`] checked against the same tokens (spec/pp.md
    /// "Carried fates", C1-C3 and the forward chains).
    pub carried: super::carried::CarriedCheck,
}

/// Class bits of a replacement-list token ([`body_classes`]).
pub(super) const OPERATOR: u8 = 1;
pub(super) const IN_VA_OPT: u8 = 2;
pub(super) const GNU_COMMA: u8 = 4;

/// The deepest walk followed before it answers `Unrecorded`.
const MAX_DEPTH: u32 = 512;

/// The stream a token is read in: the top level, a directive's line, or
/// the pre-expansion of argument `.1` of expansion `.0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ctx(pub(super) u32, pub(super) u32);

pub(super) const TOP: Ctx = Ctx(NONE, 0);
pub(super) const DIR: Ctx = Ctx(NONE, 1);

/// What a made token's operand became.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OpKind {
    Pasted,
    Stringized,
}

/// Which `#`-directive occupied a recorded directive line
/// ([`PpRecord::dir_facts`], WP-5533).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum DirLineKind {
    /// `#` followed by end of line (null directive).
    Null = 0,
    /// `# <number> ...` GNU line marker.
    LineMarker = 1,
    /// `#if`.
    If = 2,
    /// `#ifdef`.
    Ifdef = 3,
    /// `#ifndef`.
    Ifndef = 4,
    /// `#elif`.
    Elif = 5,
    /// `#elifdef`.
    Elifdef = 6,
    /// `#elifndef`.
    Elifndef = 7,
    /// `#else`.
    Else = 8,
    /// `#endif`.
    Endif = 9,
    /// `#include`.
    Include = 10,
    /// `#include_next`.
    IncludeNext = 11,
    /// `#import`.
    Import = 12,
    /// `#embed`.
    Embed = 13,
    /// `#define`.
    Define = 14,
    /// `#undef`.
    Undef = 15,
    /// `#line`.
    Line = 16,
    /// `#error`.
    Error = 17,
    /// `#warning`.
    Warning = 18,
    /// `#pragma`.
    Pragma = 19,
    /// `#ident`.
    Ident = 20,
    /// `#sccs`.
    Sccs = 21,
    /// `#__include_macros` (`-imacros` entry in the predefines buffer).
    IncludeMacros = 22,
    /// Unrecognized `#<name>` directive.
    Invalid = 23,
}

impl DirLineKind {
    /// Decode from the low 5 bits of a `dir_info` byte.
    pub(crate) const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Null),
            1 => Some(Self::LineMarker),
            2 => Some(Self::If),
            3 => Some(Self::Ifdef),
            4 => Some(Self::Ifndef),
            5 => Some(Self::Elif),
            6 => Some(Self::Elifdef),
            7 => Some(Self::Elifndef),
            8 => Some(Self::Else),
            9 => Some(Self::Endif),
            10 => Some(Self::Include),
            11 => Some(Self::IncludeNext),
            12 => Some(Self::Import),
            13 => Some(Self::Embed),
            14 => Some(Self::Define),
            15 => Some(Self::Undef),
            16 => Some(Self::Line),
            17 => Some(Self::Error),
            18 => Some(Self::Warning),
            19 => Some(Self::Pragma),
            20 => Some(Self::Ident),
            21 => Some(Self::Sccs),
            22 => Some(Self::IncludeMacros),
            23 => Some(Self::Invalid),
            _ => None,
        }
    }

    /// Stable spelling used by [`PpRecord::dump_dir_facts`].
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::LineMarker => "line-marker",
            Self::If => "if",
            Self::Ifdef => "ifdef",
            Self::Ifndef => "ifndef",
            Self::Elif => "elif",
            Self::Elifdef => "elifdef",
            Self::Elifndef => "elifndef",
            Self::Else => "else",
            Self::Endif => "endif",
            Self::Include => "include",
            Self::IncludeNext => "include_next",
            Self::Import => "import",
            Self::Embed => "embed",
            Self::Define => "define",
            Self::Undef => "undef",
            Self::Line => "line",
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Pragma => "pragma",
            Self::Ident => "ident",
            Self::Sccs => "sccs",
            Self::IncludeMacros => "include_macros",
            Self::Invalid => "invalid",
        }
    }
}

/// What the preprocessor did with a `#pragma` directive or `_Pragma(...)`
/// operator ([`PpRecord::dir_facts`], [`PpRecord::pragma_op_facts`], WP-5533).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum PragmaDisposition {
    /// Not a pragma, or a malformed/unexecuted pragma with no disposition.
    #[default]
    None = 0,
    /// Executed by the preprocessor with effect (`once`, `push_macro`,
    /// `pop_macro`, `message`, `GCC`/`clang` `poison`, `system_header`,
    /// `diagnostic`, `GCC` `warning`/`error`, and `clang`
    /// `deprecated`/`final`/`restrict_expansion`).
    Executed = 1,
    /// Consumed and discarded by the preprocessor with no effect (`mark`,
    /// `region`, `endregion`, `GCC`/`clang` `dependency`).
    Discarded = 2,
    /// Passed on to the client (`-E` or the parser) via a pragma marker
    /// (including `omp`, `pack`, `STDC`, and unknown pragmas).
    PassedOn = 3,
}

impl PragmaDisposition {
    /// Decode from a 2-bit disposition field.
    pub(crate) const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::None),
            1 => Some(Self::Executed),
            2 => Some(Self::Discarded),
            3 => Some(Self::PassedOn),
            _ => None,
        }
    }

    /// Stable spelling used by [`PpRecord::dump_dir_facts`].
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Executed => "executed",
            Self::Discarded => "discarded",
            Self::PassedOn => "passed_on",
        }
    }
}

/// Recorded facts for one `#`-directive line ([`PpRecord::dir_facts`], WP-5533).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DirFact {
    /// The directive's `#`.
    pub hash: Loc,
    /// The directive's end of line (`Eod`).
    pub end: Loc,
    /// Which `#`-directive occupied the line.
    pub kind: DirLineKind,
    /// The rest of the line held text that was parsed and not used
    /// (discarded left-over tokens, or `#pragma clang deprecated` /
    /// `final` / `restrict_expansion`).
    pub unused_text: bool,
    /// For `#if` / `#elif` / `#embed`: an operand was parsed without being
    /// evaluated (a short-circuited `&&` / `||` / `?:` operand, the
    /// discarded left-hand side of `,`, `__has_embed` with `prefix` /
    /// `suffix` / `if_empty`, or `#embed` with an unused `prefix` /
    /// `suffix` / `if_empty`).
    pub unevaluated_operand: bool,
    /// For `#pragma`: what the preprocessor did with the pragma
    /// (`PragmaDisposition::None` on non-`#pragma` lines).
    pub pragma: PragmaDisposition,
}

/// Recorded facts for one module or import directive whose tokens were not
/// delivered in `runs` ([`PpRecord::mod_dirs`], WP-5533).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModDirFact {
    /// First token of the directive (`export`, `module`, or `import`).
    pub lo: Loc,
    /// Byte just past the directive's `;` (or end of line on error).
    pub end: Loc,
    /// Tokens (such as attributes) between the module or header name and `;`
    /// were skipped unparsed.
    pub has_skipped_attrs: bool,
}

/// Recorded facts for one `_Pragma(...)` operator
/// ([`PpRecord::pragma_op_facts`], WP-5533).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PragmaOpFact {
    /// The string-literal operand's location.
    pub op: Loc,
    /// The `_Pragma` expansion's index.
    pub exp: ExpIx,
    /// What the preprocessor did with the pragma.
    pub pragma: PragmaDisposition,
    /// The pragma text held text that was parsed and not used.
    pub unused_text: bool,
}

/// Low 5 bits of `dir_info`: [`DirLineKind`].
const DIR_KIND_MASK: u8 = 0x1F;
/// Bit 5 of `dir_info`: the rest of the line holds text that was parsed and not used.
const DIR_FLAG_UNUSED_TEXT: u8 = 1 << 5;
/// Bit 6 of `dir_info` on `If` / `Elif` / `Embed`: an operand was parsed without evaluation.
const DIR_FLAG_UNEVALUATED_OPERAND: u8 = 1 << 6;
/// Bits 6..=7 of `dir_info` on `Pragma`: [`PragmaDisposition`].
const DIR_PRAGMA_SHIFT: u8 = 6;

/// Bit 28 of `pragma_ops` entry: reserved (must be 0).
const PRAGMA_OP_RESERVED_BIT: u32 = 1 << 28;
/// Bit 29 of `pragma_ops` entry: the pragma text holds text that was parsed and not used.
pub(super) const PRAGMA_OP_UNUSED_TEXT: u32 = 1 << 29;
/// Bits 30..=31 of `pragma_ops` entry: [`PragmaDisposition`].
pub(super) const PRAGMA_OP_DISP_SHIFT: u32 = 30;

/// Bit 0 of `mod_dirs` flags: tokens between the module/header name and `;` were skipped.
pub(crate) const MOD_DIR_HAS_ATTRS: u8 = 1 << 0;

/// Pack directive-line facts into the single `dir_info` byte.
pub(crate) const fn encode_dir_info(
    kind: DirLineKind,
    unused_text: bool,
    unevaluated_operand: bool,
    pragma: PragmaDisposition,
) -> u8 {
    let mut b = kind as u8;
    if unused_text {
        b |= DIR_FLAG_UNUSED_TEXT;
    }
    match kind {
        DirLineKind::Pragma => b |= (pragma as u8) << DIR_PRAGMA_SHIFT,
        DirLineKind::If | DirLineKind::Elif | DirLineKind::Embed => {
            if unevaluated_operand {
                b |= DIR_FLAG_UNEVALUATED_OPERAND;
            }
        }
        _ => {}
    }
    b
}

/// Decode and validate a `dir_info` byte (`None` if corrupt).
pub(super) const fn decode_dir_info(b: u8) -> Option<(DirLineKind, bool, bool, PragmaDisposition)> {
    let Some(kind) = DirLineKind::from_u8(b & DIR_KIND_MASK) else {
        return None;
    };
    let unused_text = b & DIR_FLAG_UNUSED_TEXT != 0;
    let hi = b >> 6;
    match kind {
        DirLineKind::Pragma => match PragmaDisposition::from_u8(hi) {
            Some(disp) => Some((kind, unused_text, false, disp)),
            None => None,
        },
        DirLineKind::If | DirLineKind::Elif | DirLineKind::Embed => {
            if hi > 1 {
                None
            } else {
                Some((kind, unused_text, hi == 1, PragmaDisposition::None))
            }
        }
        _ => {
            if hi != 0 {
                None
            } else {
                Some((kind, unused_text, false, PragmaDisposition::None))
            }
        }
    }
}

/// The logs kept while recording, and the index built from them and the
/// record's tables on first use. The logs are carried by a PCH snapshot
/// (spec/pp.md "Fates", WP-5043); the index is rebuilt by the first query.
#[derive(Debug, Default, kiln_snap::Snap)]
pub(crate) struct FateLog {
    /// Runs of delivered tokens `(first, last, tokens)`: each run lies in
    /// one buffer range or expansion entry, with only white space between
    /// consecutive tokens; disjoint, in delivery order.
    runs: Vec<(Loc, Loc, u32)>,
    /// The end of the last delivered token.
    last_hi: Loc,
    /// The `(` and `,` of every function-like invocation and the `(` and `)`
    /// of every `_Pragma`, with its expansion index.
    puncts: Vec<(Loc, u32)>,
    /// The string-literal operand of every `_Pragma`, with its expansion
    /// index in bits `0..=27`, bit 28 reserved (`0`), bit 29 unused-text
    /// flag, and bits `30..=31` [`PragmaDisposition`].
    pragma_ops: Vec<(Loc, u32)>,
    /// Each expansion that tested `__VA_OPT__`, with whether it was taken.
    va_opt: Vec<(u32, bool)>,
    /// Each `#`-directive line: its `#` and the end of its line.
    dirs: Vec<(Loc, Loc)>,
    /// Parallel to `dirs`: one byte per `#`-directive line encoding
    /// [`DirLineKind`], unused-text bit, and either [`PragmaDisposition`] or
    /// unevaluated-operand bit (WP-5533).
    dir_info: Vec<u8>,
    /// Module and import directives whose tokens were not delivered in `runs`:
    /// `(first_token_lo, end_after_semi, flags)` (WP-5533).
    mod_dirs: Vec<(Loc, Loc, u8)>,
    /// Bounded file byte ranges `[lo, end)` of delivered tokens that the
    /// consumer skipped unparsed on valid code (e.g. skipped attribute
    /// argument clauses), kept sorted and deduplicated (WP-5533).
    client_skipped: Vec<(Loc, Loc)>,
    /// `runs[..carried_runs]` came with a PCH snapshot: their tokens were
    /// received when the PCH was built, not in this run (set on restore).
    #[snap(skip)]
    carried_runs: usize,
    /// `incs[..carried_incs]` came with a PCH snapshot: those inclusion rows
    /// were read when the PCH was built, not in this run (set on restore).
    #[snap(skip)]
    carried_incs: usize,
    #[snap(skip)]
    index: Mutex<Option<Arc<FateIndex>>>,
}

impl FateLog {
    pub(super) fn bytes(&self) -> usize {
        use std::mem::size_of;
        self.runs.capacity() * size_of::<(Loc, Loc, u32)>()
            + self.dirs.capacity() * size_of::<(Loc, Loc)>()
            + self.dir_info.capacity() * size_of::<u8>()
            + self.mod_dirs.capacity() * size_of::<(Loc, Loc, u8)>()
            + self.client_skipped.capacity() * size_of::<(Loc, Loc)>()
            + (self.puncts.capacity() + self.pragma_ops.capacity()) * size_of::<(Loc, u32)>()
            + self.va_opt.capacity() * size_of::<(u32, bool)>()
            + self
                .index
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_deref()
                .map_or(0, FateIndex::bytes)
    }

    pub(super) fn dirs_raw(&self) -> &[(Loc, Loc)] {
        &self.dirs
    }

    pub(super) fn dir_info_raw(&self) -> &[u8] {
        &self.dir_info
    }

    pub(super) fn mod_dirs_raw(&self) -> &[(Loc, Loc, u8)] {
        &self.mod_dirs
    }

    pub(super) fn pragma_ops_raw(&self) -> &[(Loc, u32)] {
        &self.pragma_ops
    }

    pub(super) fn puncts_len_for_compiled(&self) -> usize {
        self.puncts.len()
    }
}

impl FateLog {
    /// The logs were just restored from a PCH snapshot: every run and
    /// inclusion row so far was read when the PCH was built.
    pub(super) fn restored_from_snapshot(&mut self, incs: usize) {
        self.carried_runs = self.runs.len();
        self.carried_incs = incs;
    }

    /// No log has a row.
    pub(super) fn is_empty(&self) -> bool {
        self.runs.is_empty()
            && self.puncts.is_empty()
            && self.pragma_ops.is_empty()
            && self.va_opt.is_empty()
            && self.dirs.is_empty()
            && self.dir_info.is_empty()
            && self.mod_dirs.is_empty()
            && self.client_skipped.is_empty()
            && !self.last_hi.is_valid()
    }

    /// The carried runs ([`Self::restored_from_snapshot`]), sorted.
    fn carried_sorted(&self) -> Vec<(Loc, Loc, u32)> {
        let mut v = self.runs[..self.carried_runs.min(self.runs.len())].to_vec();
        v.sort_unstable();
        v
    }

    /// The invariants the walk relies on, for logs decoded from a snapshot
    /// (`ne`: the record's expansions; `sm`: the restored source manager):
    /// every expansion index in range, every carried location (`(`, `,`,
    /// `_Pragma` parens and operands, directive line ends, module directive
    /// ends, run ends, the end of the last delivered token) allocated in `sm`,
    /// every directive line from its `#` to its end in one buffer range with
    /// one valid `dir_info` byte per `dirs` row, every module directive in
    /// one buffer range with valid flags, every run's ends in one range or
    /// entry, in order.
    pub(super) fn check(&self, ne: usize, sm: &SourceManager) -> Result<(), &'static str> {
        let exp = |e: u32| (e as usize) < ne;
        if !self.puncts.iter().all(|&(_, e)| exp(e))
            || !self.pragma_ops.iter().all(|&(_, e)| exp(e & IX_MASK))
            || !self.va_opt.iter().all(|&(e, _)| exp(e))
        {
            return Err("a fate log row names an expansion out of range");
        }
        if !self.pragma_ops.iter().all(|&(_, e)| e & PRAGMA_OP_RESERVED_BIT == 0) {
            return Err("a pragma operator fate row has reserved bits set");
        }
        if self.dir_info.len() != self.dirs.len() {
            return Err("directive fact table length does not match directive lines");
        }
        if !self.dir_info.iter().all(|&b| decode_dir_info(b).is_some()) {
            return Err("a directive fact byte has an invalid kind or flags");
        }
        if !self.mod_dirs.iter().all(|&(_, _, f)| f & !MOD_DIR_HAS_ATTRS == 0) {
            return Err("a module directive row has unknown flag bits");
        }
        // A line's or run's other end is checked within its first's entry.
        let allocated = |l: Loc| sm.entry_bounds(l).is_some();
        if !self.puncts.iter().all(|&(l, _)| allocated(l))
            || !self.pragma_ops.iter().all(|&(l, _)| allocated(l))
            || !self.dirs.iter().all(|&(h, _)| allocated(h))
            || !self.mod_dirs.iter().all(|&(lo, _, _)| allocated(lo))
            || !self.client_skipped.iter().all(|&(lo, _)| allocated(lo))
            || !self.runs.iter().all(|&(a, _, _)| allocated(a))
            || (self.last_hi.is_valid() && !allocated(self.last_hi))
        {
            return Err("a fate log location is not allocated in the source manager");
        }
        // `lo <= hi`, both in `lo`'s entry.
        let one_entry = |lo: Loc, hi: Loc| sm.same_entry_distance(lo, hi).is_some();
        if !self.dirs.iter().all(|&(h, end)| h.is_file() && one_entry(h, end)) {
            return Err("a directive line is not in one buffer range");
        }
        if !self.mod_dirs.iter().all(|&(lo, end, _)| lo.is_file() && one_entry(lo, end)) {
            return Err("a module directive is not in one buffer range");
        }
        if !self
            .client_skipped
            .iter()
            .all(|&(lo, end)| lo.is_file() && end.is_file() && lo < end && one_entry(lo, end))
        {
            return Err("a client-skipped range is not a non-empty file buffer range");
        }
        if !self.client_skipped.windows(2).all(|w| w[0] <= w[1]) {
            return Err("the client-skipped range table is not sorted");
        }
        if !self.runs.iter().all(|&(a, b, n)| n > 0 && one_entry(a, b)) {
            return Err("a delivered run is not in one range or entry");
        }
        Ok(())
    }
}

/// The lookup tables of the walk ([`PpRecord::fate_index`]).
#[derive(Debug, Default)]
pub(super) struct FateIndex {
    /// What the index was built from (rebuilt when any changed).
    key: [usize; 11],
    /// `(first, last, tokens)`, sorted.
    runs: Vec<(Loc, Loc, u32)>,
    /// Per run of `runs`: the `last` of the run delivered just before it
    /// (an invalid location for the unit's first run), KM-3.
    run_prev: Vec<Loc>,
    dirs: Vec<(Loc, Loc)>,
    /// `(name, exp)`.
    pub(super) names: Vec<(Loc, u32)>,
    /// `(punctuation, exp)`: `(`, `,`, `)` of function-like invocations and
    /// `(`, `)` of `_Pragma`.
    pub(super) puncts: Vec<(Loc, u32)>,
    /// `(operand, exp)`: string-literal operand of `_Pragma`.
    pub(super) pragma_ops: Vec<(Loc, u32)>,
    /// `(name, end, exp)` of non-`_Pragma` builtin invocations with operands.
    pub(super) builtins: Vec<(Loc, Loc, u32)>,
    /// `(token, exp, arg)` of every collected argument token.
    pub(super) arg_of: Vec<(Loc, u32, u32)>,
    /// `(operand, made, kind)`.
    pub(super) ops: Vec<(Loc, Loc, OpKind)>,
    /// `(exp, param token, made)` of each `#x`.
    strs: Vec<(u32, u32, Loc)>,
    /// `(param token location, spelling, base, len)` of each argument entry.
    copies: Vec<(Loc, Loc, Loc, u32)>,
    /// `(spelling, base, len)` of each argument entry, by spelling.
    by_spelling: Vec<(Loc, Loc, u32)>,
    /// The stream each expansion was invoked in.
    ctx: Vec<Ctx>,
    va_opt: Vec<(u32, bool)>,
    /// `(first body byte, end, def)` of each file definition with a body.
    defs: Vec<(Loc, Loc, u32)>,
    /// Expansions of each definition: `exps_by_def[def_off[d]..def_off[d + 1]]`.
    def_off: Vec<u32>,
    exps_by_def: Vec<u32>,
    /// Lazy compiled-bytes index, built on the first `compiled` / `compiled_in`
    /// call so `fates`-only callers pay zero build time and zero heap memory.
    compiled: Mutex<Option<Arc<super::compiled::CompiledIndex>>>,
}

impl FateIndex {
    pub(super) fn compiled_slot(&self) -> &Mutex<Option<Arc<super::compiled::CompiledIndex>>> {
        &self.compiled
    }

    fn bytes(&self) -> usize {
        use std::mem::size_of;
        size_of::<FateIndex>()
            + self.runs.capacity() * size_of::<(Loc, Loc, u32)>()
            + self.run_prev.capacity() * size_of::<Loc>()
            + self.dirs.capacity() * size_of::<(Loc, Loc)>()
            + self.by_spelling.capacity() * size_of::<(Loc, Loc, u32)>()
            + (self.names.capacity() + self.puncts.capacity() + self.pragma_ops.capacity())
                * size_of::<(Loc, u32)>()
            + self.builtins.capacity() * size_of::<(Loc, Loc, u32)>()
            + self.arg_of.capacity() * size_of::<(Loc, u32, u32)>()
            + self.ops.capacity() * size_of::<(Loc, Loc, OpKind)>()
            + self.strs.capacity() * size_of::<(u32, u32, Loc)>()
            + self.copies.capacity() * size_of::<(Loc, Loc, Loc, u32)>()
            + self.ctx.capacity() * size_of::<Ctx>()
            + self.va_opt.capacity() * size_of::<(u32, bool)>()
            + self.defs.capacity() * size_of::<(Loc, Loc, u32)>()
            + (self.def_off.capacity() + self.exps_by_def.capacity()) * size_of::<u32>()
            + self
                .compiled
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_deref()
                .map_or(0, super::compiled::CompiledIndex::bytes)
    }

    pub(super) fn ctx_of(&self, e: u32) -> Ctx {
        self.ctx.get(e as usize).copied().unwrap_or(TOP)
    }

    /// The invocation (and argument) that collected `l` in stream `ctx`.
    pub(super) fn collector(&self, l: Loc, ctx: Ctx) -> Option<(u32, u32)> {
        let i = self.arg_of.partition_point(|&(t, _, _)| t < l);
        self.arg_of[i..]
            .iter()
            .take_while(|&&(t, _, _)| t == l)
            .find(|&&(_, e, _)| self.ctx_of(e) == ctx)
            .map(|&(_, e, a)| (e, a))
    }

    /// Whether argument `a` of `e` collected `l` (O(log n)).
    pub(super) fn collected(&self, l: Loc, e: u32, a: u32) -> bool {
        self.arg_of.binary_search(&(l, e, a)).is_ok()
    }

    pub(super) fn find(v: &[(Loc, u32)], l: Loc, ok: impl Fn(u32) -> bool) -> Option<u32> {
        let i = v.partition_point(|&(t, _)| t < l);
        v[i..].iter().take_while(|&&(t, _)| t == l).find(|&&(_, e)| ok(e)).map(|&(_, e)| e)
    }

    pub(super) fn operand(&self, l: Loc) -> Option<(Loc, OpKind)> {
        let i = self.ops.partition_point(|&(t, _, _)| t < l);
        self.ops.get(i).filter(|x| x.0 == l).map(|&(_, m, k)| (m, k))
    }

    /// A non-`_Pragma` builtin invocation in stream `ctx` whose operands
    /// hold `l`. A copy substituted for a parameter written between the
    /// builtin's parentheses is found by its parameter's location (WP-5024);
    /// `_Pragma` operands and parentheses use `pragma_ops` and `puncts`.
    pub(super) fn builtin(&self, sm: &SourceManager, l: Loc, ctx: Ctx) -> Option<u32> {
        let mut at = l;
        for _ in 0..8 {
            let i = self.builtins.partition_point(|&(n, _, _)| n < at);
            let found = self.builtins[..i].iter().rev().take(8).find_map(|&(n, end, e)| {
                (at <= end && self.ctx_of(e) == ctx && sm.same_entry_distance(n, at).is_some())
                    .then_some(e)
            });
            if found.is_some() {
                return found;
            }
            match sm.expansion_info(at) {
                Some(x) if x.kind == ExpansionKind::MacroArg => at = x.expansion.lo,
                _ => return None,
            }
        }
        None
    }

    pub(super) fn delivered(&self, l: Loc) -> bool {
        let i = self.runs.partition_point(|&(a, _, _)| a <= l);
        i > 0 && l <= self.runs[i - 1].1
    }

    /// What the client received just before the delivered token at `l`
    /// ([`PpRecord::delivered_before`]).
    fn delivered_before(&self, l: Loc) -> Option<DeliveredBefore> {
        let i = self.runs.partition_point(|&(a, _, _)| a <= l).checked_sub(1)?;
        let (first, last, _) = self.runs[i];
        if l > last {
            return None;
        }
        Some(if l != first {
            DeliveredBefore::Run
        } else if self.run_prev[i].is_valid() {
            DeliveredBefore::Token(self.run_prev[i])
        } else {
            DeliveredBefore::Start
        })
    }

    /// The tokens delivered from runs that start in `lo..hi`.
    pub(super) fn delivered_in(&self, lo: Loc, hi: Loc) -> u32 {
        let i = self.runs.partition_point(|&(a, _, _)| a < lo);
        self.runs[i..].iter().take_while(|r| r.0 < hi).map(|r| r.2).sum()
    }

    /// The argument entries of the parameter token at `param` as a raw slice
    /// `(param, spelling, base, len)` (zero allocations).
    pub(super) fn copies_slice(&self, param: Loc) -> &[(Loc, Loc, Loc, u32)] {
        let lo = self.copies.partition_point(|&(p, _, _, _)| p < param);
        let hi = lo + self.copies[lo..].iter().take_while(|x| x.0 == param).count();
        &self.copies[lo..hi]
    }

    /// The argument entries of the parameter token at `param`, as
    /// `(base, len)` in allocation order.
    pub(super) fn copies_of(&self, param: Loc) -> Vec<(Loc, u32)> {
        let mut v: Vec<(Loc, u32)> =
            self.copies_slice(param).iter().map(|&(_, _, b, n)| (b, n)).collect();
        v.sort_unstable();
        v
    }

    /// The argument entries spelled in `lo..hi`, as `(base, len)`.
    pub(super) fn spelled_in_range(&self, lo: Loc, hi: Loc) -> impl Iterator<Item = (Loc, u32)> {
        let i = self.by_spelling.partition_point(|&(s, _, _)| s < lo);
        self.by_spelling[i..].iter().take_while(move |x| x.0 < hi).map(|&(_, b, n)| (b, n))
    }

    fn in_directive(&self, l: Loc) -> bool {
        let i = self.dirs.partition_point(|&(a, _)| a <= l);
        i > 0 && l <= self.dirs[i - 1].1
    }

    /// The copy of `t` made for the parameter token at `param`.
    fn copy(&self, param: Loc, t: Loc) -> Option<Loc> {
        let i = self.copies.partition_point(|&(p, s, _, _)| (p, s) <= (param, t));
        let &(p, s, base, len) = self.copies.get(i.checked_sub(1)?)?;
        let off = t.to_raw().checked_sub(s.to_raw())?;
        (p == param && off < len).then(|| base.with_offset(off))
    }

    pub(super) fn va_taken(&self, e: u32) -> Option<bool> {
        let i = self.va_opt.partition_point(|&(x, _)| x < e);
        self.va_opt.get(i).filter(|x| x.0 == e).map(|x| x.1)
    }

    pub(super) fn stringized(&self, e: u32, tok: u32) -> Option<Loc> {
        let i = self.strs.partition_point(|&(x, t, _)| (x, t) < (e, tok));
        self.strs.get(i).filter(|x| x.0 == e && x.1 == tok).map(|x| x.2)
    }

    pub(super) fn def_at(&self, at: Loc) -> Option<u32> {
        let i = self.defs.partition_point(|&(lo, _, _)| lo <= at);
        let &(_, hi, d) = self.defs.get(i.checked_sub(1)?)?;
        (at < hi).then_some(d)
    }

    pub(super) fn exps_of(&self, d: u32) -> &[u32] {
        let d = d as usize;
        match (self.def_off.get(d), self.def_off.get(d + 1)) {
            (Some(&lo), Some(&hi)) => &self.exps_by_def[lo as usize..hi as usize],
            _ => &[],
        }
    }
}

/// Zero-allocation classification of every replacement-list token of `def`
/// in body order, calling `visit(tok_index, class_bits)` (see [`body_classes`]).
pub(super) fn for_each_body_class(
    def: &MacroDef,
    va_opt: Symbol,
    mut visit: impl FnMut(usize, u8),
) {
    let body = &def.body;
    let len = body.len();
    let is_param =
        |t: &PpTok| def.function_like && t.ident().is_some_and(|s| def.param_index(s).is_some());
    let is_va_opt = |t: &PpTok| def.variadic && t.ident() == Some(va_opt);
    let mut depth = 0u32;
    let mut idx = 0;
    while idx < len {
        let tok = &body[idx];
        if depth == 0
            && is_va_opt(tok)
            && body.get(idx + 1).is_some_and(|x| x.is_punct(Punct::LParen))
        {
            visit(idx, OPERATOR);
            visit(idx + 1, OPERATOR);
            depth = 1;
            idx += 2;
            continue;
        }
        let mut class = 0u8;
        if depth > 0 {
            class |= IN_VA_OPT;
            if tok.is_punct(Punct::LParen) {
                depth += 1;
            } else if tok.is_punct(Punct::RParen) {
                depth -= 1;
                if depth == 0 {
                    visit(idx, OPERATOR);
                    idx += 1;
                    continue;
                }
            }
        }
        let next = body.get(idx + 1);
        let hash_op = def.function_like
            && tok.is_punct(Punct::Hash)
            && next.is_some_and(|x| is_param(x) || is_va_opt(x));
        if tok.is_paste_op() || is_param(tok) || hash_op {
            class |= OPERATOR;
        } else if def.variadic
            && tok.is_punct(Punct::Comma)
            && next.is_some_and(PpTok::is_paste_op)
            && body
                .get(idx + 2)
                .and_then(PpTok::ident)
                .and_then(|s| def.param_index(s))
                .is_some_and(|p| p + 1 == def.params.len())
        {
            class |= GNU_COMMA;
        }
        visit(idx, class);
        idx += 1;
    }
}

/// Per replacement-list token: [`OPERATOR`] for what is not copied into a
/// result (a parameter, `#` before a parameter or `__VA_OPT__`, `##`,
/// `__VA_OPT__` and its parentheses), [`IN_VA_OPT`] inside `__VA_OPT__( )`,
/// [`GNU_COMMA`] for the `,` of `, ## __VA_ARGS__`. Mirrors `expand_args`.
pub(super) fn body_classes(def: &MacroDef, va_opt: Symbol) -> Vec<u8> {
    let mut c = vec![0u8; def.body.len()];
    for_each_body_class(def, va_opt, |i, bits| c[i] = bits);
    c
}

/// Two delivered tokens are one run: in one entry, only white space
/// between them.
fn contiguous(sm: &SourceManager, prev_hi: Loc, lo: Loc) -> bool {
    match sm.same_entry_distance(prev_hi, lo) {
        Some(0) => true,
        Some(d) if d <= 64 => sm.span_text(Span::new(prev_hi, lo)).is_some_and(|t| {
            t.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 11 | 12))
        }),
        _ => false,
    }
}

// ---- building (the preprocessor's hooks) ----

impl PpRecord {
    /// The client received the token at `lo..hi`.
    pub(crate) fn fate_delivered(&mut self, sm: &SourceManager, lo: Loc, hi: Loc) {
        if !self.is_full() || !lo.is_valid() {
            return;
        }
        let log = &mut self.fates;
        match log.runs.last_mut() {
            Some(r) if log.last_hi.is_valid() && contiguous(sm, log.last_hi, lo) => {
                r.1 = lo;
                r.2 += 1;
            }
            _ => log.runs.push((lo, lo, 1)),
        }
        log.last_hi = hi;
    }

    /// Function-like invocation `e` was read with its `(` and `,` at
    /// `puncts` (its `)` is [`super::Expansion::end`]), or `_Pragma`
    /// invocation `e` was read with its `(` and `)` at `puncts`.
    pub(crate) fn fate_puncts(&mut self, e: u32, puncts: impl Iterator<Item = Loc>) {
        if !self.is_full() || e as usize >= self.exps.len() {
            return;
        }
        self.fates.puncts.extend(puncts.filter(|l| l.is_valid()).map(|l| (l, e)));
    }

    /// `_Pragma` invocation `e` consumed string-literal operand `op` (WP-4972).
    pub(crate) fn fate_pragma_op(&mut self, e: u32, op: Loc) {
        if self.is_full() && (e as usize) < self.exps.len() && op.is_valid() {
            self.fates.pragma_ops.push((op, e & IX_MASK));
        }
    }

    /// Sets the disposition and unused-text bit of `_Pragma` invocation `e`
    /// after its pragma body has run (WP-5533).
    pub(crate) fn fate_pragma_op_info(
        &mut self,
        e: u32,
        disp: PragmaDisposition,
        unused_text: bool,
    ) {
        if !self.is_full() || (e as usize) >= self.exps.len() {
            return;
        }
        let target = e & IX_MASK;
        if let Some((_, slot)) =
            self.fates.pragma_ops.iter_mut().rev().find(|(_, v)| (*v & IX_MASK) == target)
        {
            let flags = ((disp as u32) << PRAGMA_OP_DISP_SHIFT)
                | if unused_text { PRAGMA_OP_UNUSED_TEXT } else { 0 };
            *slot = target | flags;
        }
    }

    /// Expansion `e` tested `__VA_OPT__`: `taken` is whether the variadic
    /// argument was present and non-empty after pre-expansion.
    pub(crate) fn fate_va_opt(&mut self, e: u32, taken: bool) {
        if self.is_full() && (e as usize) < self.exps.len() {
            self.fates.va_opt.push((e, taken));
        }
    }

    /// A `#`-directive line ran from `hash` to `end` with packed fact byte `info`.
    pub(crate) fn fate_directive(&mut self, hash: Loc, end: Loc, info: u8) {
        if self.is_full() && hash.is_valid() && end.is_valid() && hash <= end {
            self.fates.dirs.push((hash, end));
            self.fates.dir_info.push(info);
        }
    }

    /// A module or import directive whose tokens were not delivered in `runs`
    /// ran from `lo` to `end` with `flags` (WP-5533).
    pub(crate) fn fate_mod_directive(&mut self, lo: Loc, end: Loc, flags: u8) {
        if self.is_full() && lo.is_valid() && end.is_valid() && lo <= end {
            self.fates.mod_dirs.push((lo, end, flags & MOD_DIR_HAS_ATTRS));
        }
    }

    /// A bounded file byte range `[lo, end)` of delivered tokens was skipped
    /// unparsed by the consumer on valid code (WP-5533). Kept sorted and
    /// deduplicated.
    pub(crate) fn fate_client_skipped(&mut self, lo: Loc, end: Loc) {
        if self.is_full() && lo.is_file() && end.is_file() && lo < end {
            let v = &mut self.fates.client_skipped;
            let pair = (lo, end);
            let i = v.partition_point(|&x| x < pair);
            if v.get(i) != Some(&pair) {
                v.insert(i, pair);
            }
        }
    }

    /// The index, built (or rebuilt, when the record grew) on demand.
    pub(super) fn fate_index(&self, sm: &SourceManager) -> Arc<FateIndex> {
        let log = &self.fates;
        let key = [
            self.exps.len(),
            self.arg_toks.len(),
            self.entries.len(),
            self.defs.len(),
            log.runs.len(),
            log.last_hi.to_raw() as usize,
            log.puncts.len(),
            log.pragma_ops.len(),
            log.va_opt.len(),
            log.dirs.len(),
            sm.expansion_count() as usize,
        ];
        let mut slot = log.index.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.as_ref().is_none_or(|x| x.key != key) {
            *slot = Some(Arc::new(self.build_fate_index(sm, key)));
        }
        Arc::clone(slot.as_ref().expect("built above"))
    }

    #[allow(clippy::too_many_lines)]
    fn build_fate_index(&self, sm: &SourceManager, key: [usize; 11]) -> FateIndex {
        let log = &self.fates;
        let mut ix = FateIndex { key, ..FateIndex::default() };
        // Each run with the last token of the run delivered before it.
        let mut runs: Vec<((Loc, Loc, u32), Loc)> = log
            .runs
            .iter()
            .enumerate()
            .map(|(i, &r)| (r, i.checked_sub(1).map_or(Loc::INVALID, |p| log.runs[p].1)))
            .collect();
        runs.sort_unstable_by_key(|x| x.0);
        (ix.runs, ix.run_prev) = runs.into_iter().unzip();
        ix.dirs.clone_from(&log.dirs);
        ix.dirs.sort_unstable();
        ix.va_opt.clone_from(&log.va_opt);
        ix.va_opt.sort_unstable();
        ix.va_opt.dedup_by_key(|x| x.0);
        ix.puncts.clone_from(&log.puncts);
        ix.pragma_ops.extend(log.pragma_ops.iter().map(|&(l, e)| (l, e & IX_MASK)));
        for (i, x) in self.exps.iter().enumerate() {
            let e = i as u32;
            ix.names.push((x.name, e));
            let def = &self.defs[x.def.index()].def;
            if let Some(b) = def.builtin {
                if b != crate::Builtin::Pragma && x.end != x.name && x.end.is_valid() {
                    ix.builtins.push((x.name, x.end, e));
                }
            } else if def.function_like && x.end != x.name && x.end.is_valid() {
                ix.puncts.push((x.end, e));
            }
            for (j, a) in self.args(ExpIx(e)).enumerate() {
                ix.arg_of.extend(a.toks.iter().map(|&t| (t, e, j as u32)));
            }
        }
        ix.names.sort_unstable();
        ix.puncts.sort_unstable();
        ix.pragma_ops.sort_unstable();
        ix.builtins.sort_unstable();
        ix.arg_of.sort_unstable();
        for base in self.mades() {
            let Some(m) = self.made(sm, base) else { continue };
            match m.kind {
                MadeKind::Paste => {
                    // An invalid paste's last operand is the token it
                    // rejected, delivered after it: not joined.
                    let n = m.operands.len() - usize::from(m.invalid && !m.operands.is_empty());
                    ix.ops.extend(m.operands[..n].iter().map(|&o| (o, base, OpKind::Pasted)));
                }
                MadeKind::Stringize if m.va_opt => {
                    ix.ops.extend(m.operands.iter().map(|&o| (o, base, OpKind::Stringized)));
                }
                MadeKind::Stringize => {
                    if let (Some(e), Some((_, j))) = (m.exp, m.body) {
                        ix.strs.push((e.0, j, base));
                    }
                }
                _ => {}
            }
        }
        ix.ops.sort_unstable_by_key(|x| (x.0, x.1));
        ix.strs.sort_unstable();
        for x in sm.expansion_entries(0) {
            if x.info.kind == ExpansionKind::MacroArg {
                let i = x.info;
                ix.copies.push((i.expansion.lo, i.spelling, i.base, i.len));
                ix.by_spelling.push((i.spelling, i.base, i.len));
            }
        }
        ix.copies.sort_unstable();
        ix.by_spelling.sort_unstable();
        // The stream of each invocation: parents come first.
        ix.ctx.reserve_exact(self.exps.len());
        for (i, x) in self.exps.iter().enumerate() {
            let e = ExpIx(i as u32);
            let c = match self.parent(e).filter(|p| p.0 < e.0) {
                None if self.flags(e).contains(ExpFlags::IN_DIRECTIVE) => DIR,
                None => TOP,
                Some(p) => match ix.collector_of_exp(x.name, p.0) {
                    Some(j) => Ctx(p.0, j),
                    None => ix.ctx_of(p.0),
                },
            };
            ix.ctx.push(c);
        }
        let mut count = vec![0u32; self.defs.len() + 1];
        for x in &self.exps {
            count[x.def.index()] += 1;
        }
        ix.def_off.reserve_exact(count.len());
        let mut acc = 0u32;
        for &c in &count {
            ix.def_off.push(acc);
            acc += c;
        }
        let mut fill = ix.def_off.clone();
        ix.exps_by_def = vec![0; self.exps.len()];
        for (i, x) in self.exps.iter().enumerate() {
            let slot = &mut fill[x.def.index()];
            ix.exps_by_def[*slot as usize] = i as u32;
            *slot += 1;
        }
        for (d, x) in self.defs.iter().enumerate() {
            let m = &x.def;
            if x.source != DefSource::Builtin && !m.body.is_empty() && m.def_start.is_valid() {
                ix.defs.push((m.def_start, m.def_start.with_offset(m.def_len.max(1)), d as u32));
            }
        }
        ix.defs.sort_unstable();
        ix
    }
}

impl FateIndex {
    /// The argument of `p` that holds token `l` (before `ctx` exists).
    fn collector_of_exp(&self, l: Loc, p: u32) -> Option<u32> {
        let i = self.arg_of.partition_point(|&(t, e, _)| (t, e) < (l, p));
        self.arg_of.get(i).filter(|x| x.0 == l && x.1 == p).map(|x| x.2)
    }
}

/// How a parameter use substitutes its argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sub {
    /// `#x`: the argument as written, stringized.
    Str,
    /// Next to `##`: the argument as written, copied.
    Paste,
    /// The pre-expanded argument, copied.
    Plain,
}

/// Sink receiving fates produced by [`Walk`]; returning [`ControlFlow::Break`]
/// stops the walk early (used by [`PpRecord::compiled`]).
pub(super) trait WalkSink {
    /// Called at the start of every [`Walk::walk`] step; returning `false`
    /// stops the walk immediately (e.g. step budget exhausted).
    fn step(&mut self) -> bool {
        true
    }

    /// Receives one fate produced at location `at` (`pragma_exp` is `Some(e)`
    /// iff this `Fate::Directive` came from `_Pragma` operand `e`, rather than
    /// a directive line).
    fn emit(&mut self, fate: Fate, at: Loc, pragma_exp: Option<ExpIx>) -> ControlFlow<()>;
}

/// Sink that collects every fate into a [`Vec<Fate>`], never stopping early.
struct VecSink(Vec<Fate>);

impl WalkSink for VecSink {
    fn emit(&mut self, fate: Fate, _at: Loc, _pragma_exp: Option<ExpIx>) -> ControlFlow<()> {
        self.0.push(fate);
        ControlFlow::Continue(())
    }
}

/// One walk's state.
struct Walk<'a, S: WalkSink> {
    r: &'a PpRecord,
    sm: &'a SourceManager,
    ix: &'a FateIndex,
    sink: S,
    emitted: usize,
}

#[cfg(test)]
thread_local! {
    /// Steps taken by [`Walk::walk`] on this thread (for scaling tests).
    pub(super) static FATES_WALK_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<S: WalkSink> Walk<'_, S> {
    #[inline]
    fn emit(&mut self, fate: Fate, at: Loc, pragma_exp: Option<ExpIx>) -> ControlFlow<()> {
        self.emitted += 1;
        self.sink.emit(fate, at, pragma_exp)
    }

    /// The fates of the token at `l`, read in stream `ctx`.
    fn walk(&mut self, l: Loc, ctx: Ctx, depth: u32) -> ControlFlow<()> {
        #[cfg(test)]
        FATES_WALK_STEPS.with(|n| n.set(n.get() + 1));
        if !self.sink.step() {
            return ControlFlow::Break(());
        }
        if depth > MAX_DEPTH || !l.is_valid() {
            return self.emit(Fate::Unrecorded, l, None);
        }
        let ix = self.ix;
        if let Some((e, a)) = ix.collector(l, ctx) {
            return self.arg(l, e, a, depth + 1);
        }
        match ix.operand(l) {
            Some((made, OpKind::Pasted)) => return self.emit(Fate::Pasted { made }, l, None),
            Some((made, OpKind::Stringized)) => {
                return self.emit(Fate::Stringized { made }, l, None);
            }
            None => {}
        }
        let here = |e: u32| ix.ctx_of(e) == ctx;
        if let Some(e) =
            FateIndex::find(&ix.names, l, here).or_else(|| FateIndex::find(&ix.puncts, l, here))
        {
            return self.emit(Fate::Invoked { exp: ExpIx(e) }, l, None);
        }
        if let Some(e) = FateIndex::find(&ix.pragma_ops, l, here) {
            let exp = ExpIx(e);
            return self.emit(Fate::Directive { exp: Some(exp) }, l, Some(exp));
        }
        if let Some(e) = ix.builtin(self.sm, l, ctx) {
            return self.emit(Fate::Invoked { exp: ExpIx(e) }, l, None);
        }
        match ctx {
            // A directive delivers some of its tokens: `#embed`'s
            // `prefix`, `suffix` and `if_empty`.
            TOP | DIR if ix.delivered(l) => self.emit(Fate::Delivered { at: l }, l, None),
            TOP => self.emit(Fate::Unrecorded, l, None),
            DIR => {
                let exp = match self.r.origin(self.sm, l) {
                    Origin::Body { exp, .. } | Origin::Arg { exp, .. } => Some(exp),
                    Origin::Made { exp, .. } => exp,
                    _ => None,
                };
                self.emit(Fate::Directive { exp }, l, None)
            }
            Ctx(e, a) => self.pre_out(l, e, a, depth + 1),
        }
    }

    /// Visits every active parameter use `(tok, sub)` of argument `a` of `e`
    /// in body order without allocating. Returns `Err(())` when `__VA_OPT__`
    /// outcome is unknown (unrecorded); returns `Ok(ControlFlow)` otherwise.
    fn for_each_active_use(
        &mut self,
        e: u32,
        a: u32,
        mut f: impl FnMut(&mut Self, u32, Sub) -> ControlFlow<()>,
    ) -> Result<ControlFlow<()>, ()> {
        let x = &self.r.exps[e as usize];
        let def = &self.r.defs[x.def.index()].def;
        let taken = self.ix.va_taken(e);
        // Check first whether any use of `a` is inside a `__VA_OPT__` whose
        // outcome was not recorded (matches `uses` returning `None` before
        // emitting any fate).
        if taken.is_none() {
            let mut unknown = false;
            crate::expand::for_each_param_use(def, self.r.va_opt, |p, u| {
                if p == a && u.in_va_opt {
                    unknown = true;
                }
            });
            if unknown {
                return Err(());
            }
        }
        let mut flow = ControlFlow::Continue(());
        crate::expand::for_each_param_use(def, self.r.va_opt, |p, u| {
            if flow.is_break() || p != a {
                return;
            }
            if u.in_va_opt && taken == Some(false) {
                return;
            }
            let hashed = u.tok > 0
                && def.body.get(u.tok as usize - 1).is_some_and(|t| t.is_punct(Punct::Hash));
            let sub = match u.kind {
                ParamUse::Stringized if hashed => Sub::Str,
                ParamUse::PasteOperand => Sub::Paste,
                // Inside `#__VA_OPT__( )`, non-paste parameters are
                // substituted pre-expanded and their copies stringized.
                _ => Sub::Plain,
            };
            flow = f(self, u.tok, sub);
        });
        Ok(flow)
    }

    /// Token `l` was collected as part of argument `a` of `e`.
    fn arg(&mut self, l: Loc, e: u32, a: u32, depth: u32) -> ControlFlow<()> {
        let r = self.r;
        if r.flags(ExpIx(e)).contains(ExpFlags::REGROUPED) {
            return self.emit(Fate::Unrecorded, l, None);
        }
        let n0 = self.emitted;
        let ctx = self.ix.ctx_of(e);
        let pre = Ctx(e, a);
        // Consumed while the argument was pre-expanded (also when only
        // `__VA_OPT__` needed the pre-expansion).
        let consumed = self.ix.collector(l, pre).is_some()
            || FateIndex::find(&self.ix.names, l, |x| self.ix.ctx_of(x) == pre).is_some()
            || FateIndex::find(&self.ix.puncts, l, |x| self.ix.ctx_of(x) == pre).is_some()
            || FateIndex::find(&self.ix.pragma_ops, l, |x| self.ix.ctx_of(x) == pre).is_some()
            || self.ix.builtin(self.sm, l, pre).is_some();
        let mut plain_done = false;
        let Ok(flow) = self.for_each_active_use(e, a, |w, tok, sub| match sub {
            Sub::Str => match w.ix.stringized(e, tok) {
                Some(made) => w.emit(Fate::Stringized { made }, l, None),
                None => w.emit(Fate::Unrecorded, l, None),
            },
            Sub::Paste => w.follow_copy(l, e, tok, ctx, depth),
            Sub::Plain if !plain_done => {
                plain_done = true;
                w.walk(l, pre, depth)
            }
            Sub::Plain => ControlFlow::Continue(()),
        }) else {
            return self.emit(Fate::Unrecorded, l, None);
        };
        flow?;
        if consumed && !plain_done {
            self.walk(l, pre, depth)?;
        }
        if self.emitted == n0 {
            return self.emit(Fate::Dropped { exp: ExpIx(e), arg: Some(a) }, l, None);
        }
        ControlFlow::Continue(())
    }

    /// The copy of `t` substituted for body token `tok` of `e` (read in
    /// `ctx`, the stream `e` was invoked in).
    fn follow_copy(&mut self, t: Loc, e: u32, tok: u32, ctx: Ctx, depth: u32) -> ControlFlow<()> {
        let x = &self.r.exps[e as usize];
        let def = &self.r.defs[x.def.index()].def;
        let param = match def.rel.get(tok as usize) {
            Some(&(lo, _)) if x.entry.is_valid() => x.entry.with_offset(lo),
            _ => return self.emit(Fate::Unrecorded, t, None),
        };
        match self.ix.copy(param, t) {
            Some(c) if c != t => self.walk(c, ctx, depth),
            _ => self.emit(Fate::Unrecorded, t, None),
        }
    }

    /// Token `t` is in the pre-expanded argument `a` of `e` (or passes
    /// through it unexpanded): every plain use copies it.
    fn pre_out(&mut self, t: Loc, e: u32, a: u32, depth: u32) -> ControlFlow<()> {
        let ctx = self.ix.ctx_of(e);
        let mut any = false;
        let Ok(flow) = self.for_each_active_use(e, a, |w, tok, sub| {
            if sub == Sub::Plain {
                any = true;
                return w.follow_copy(t, e, tok, ctx, depth);
            }
            ControlFlow::Continue(())
        }) else {
            return self.emit(Fate::Unrecorded, t, None);
        };
        flow?;
        if !any {
            return self.emit(Fate::Dropped { exp: ExpIx(e), arg: Some(a) }, t, None);
        }
        ControlFlow::Continue(())
    }
}

impl PpRecord {
    /// Runs [`Walk`] from token `l` in stream `ctx`, forwarding fates to `sink`
    /// until `sink` breaks or the walk finishes.
    pub(super) fn walk_with_sink<S: WalkSink>(
        &self,
        sm: &SourceManager,
        ix: &FateIndex,
        l: Loc,
        ctx: Ctx,
        sink: &mut S,
    ) {
        struct RefSink<'s, T: WalkSink>(&'s mut T);
        impl<T: WalkSink> WalkSink for RefSink<'_, T> {
            fn step(&mut self) -> bool {
                self.0.step()
            }
            fn emit(&mut self, fate: Fate, at: Loc, pragma_exp: Option<ExpIx>) -> ControlFlow<()> {
                self.0.emit(fate, at, pragma_exp)
            }
        }
        let mut w = Walk { r: self, sm, ix, sink: RefSink(sink), emitted: 0 };
        let _ = w.walk(l, ctx, 0);
    }
}

record_methods! {
    /// Every fate of the token written at `at` (spec/pp.md "Fates", KM-1):
    /// a token of a file, of argument text, or of the replacement list of a
    /// definition recorded from a file. For a replacement-list token each
    /// fate comes with the expansion of its definition it belongs to (the
    /// others: `None`), and every expansion yields at least one fate. In
    /// preprocessing order; empty for a location that is no written token
    /// (an operator or parameter of a replacement list, text in a skipped
    /// group, a macro location: see [`Self::fates_of_made`] and
    /// [`Self::fates_of_copy`]) and on a [`crate::PpRecordScope::Structure`]
    /// record.
    ///
    /// Closed world (F1): unless a [`Fate::Unrecorded`] is yielded, the list
    /// is every fate, and every location `l` the client received with
    /// [`Self::spelled_in`] `File(at)`, `Arg(at)` or `Body(_, at)` is
    /// exactly one [`Fate::Delivered`] `{ at: l }`.
    pub fn fates(
        &self,
        sm: &SourceManager,
        at: Loc,
    ) -> impl ExactSizeIterator<Item = (Option<ExpIx>, Fate)> + '_ {
        self.fates_vec(sm, at).into_iter()
    }

    /// What the client received just before the token it received at `at`
    /// (KM-3, spec/pp.md "Fates"): the previous token of the same delivered
    /// run, the last token of the run delivered before (a directive line
    /// between them is no token), or nothing. `None` when `at` was not
    /// delivered or the record is not [`crate::PpRecordScope::Full`].
    pub fn delivered_before(&self, sm: &SourceManager, at: Loc) -> Option<DeliveredBefore> {
        if !self.is_full() || !at.is_valid() {
            return None;
        }
        self.fate_index(sm).delivered_before(at)
    }

    /// The fates of the token made at `made` (a `##` or `#` result, a
    /// builtin's result: a location [`Self::made`] answers for), as
    /// [`Self::fates`] gives them for a written token (F4).
    pub fn fates_of_made(
        &self,
        sm: &SourceManager,
        made: Loc,
    ) -> impl ExactSizeIterator<Item = Fate> + '_ {
        let mut out = Vec::new();
        if self.is_full()
            && let Some(m) = self.made(sm, made)
            && made == m.base
        {
            let ix = self.fate_index(sm);
            let ctx = m.exp.map_or(DIR, |e| ix.ctx_of(e.0));
            let mut w = Walk { r: self, sm, ix: &ix, sink: VecSink(out), emitted: 0 };
            let _ = w.walk(made, ctx, 0);
            out = w.sink.0;
            self.close(&mut out);
        }
        out.into_iter()
    }

    /// The fates of the copy at `copy` of a written token in the result of
    /// an expansion (a location [`Self::origin`] answers `Arg` or `Body`
    /// for: a [`crate::Carried::Forwarded`]'s `first`), as [`Self::fates`]
    /// gives them for the written token, but for this copy alone. Empty
    /// for another location and on a
    /// [`crate::PpRecordScope::Structure`] record.
    pub fn fates_of_copy(
        &self,
        sm: &SourceManager,
        copy: Loc,
    ) -> impl ExactSizeIterator<Item = Fate> + '_ {
        let mut out = Vec::new();
        if self.is_full()
            && copy.is_macro()
            && let Origin::Arg { exp, .. } | Origin::Body { exp, .. } = self.origin(sm, copy)
        {
            let ix = self.fate_index(sm);
            let mut w = Walk { r: self, sm, ix: &ix, sink: VecSink(out), emitted: 0 };
            let _ = w.walk(copy, ix.ctx_of(exp.0), 0);
            out = w.sink.0;
            self.close(&mut out);
        }
        out.into_iter()
    }

    /// The fates dump (`-fkiln-dump-pp-record=fates`, spec/pp.md "Fates"):
    /// `fate <at> <text> [exp <key>] <fate>` per fate of each argument
    /// token written in a file and each copied token of the replacement
    /// list of a definition written in a file that was expanded, by
    /// location; then the F1 check of `received` ([`Self::check_fates`]):
    /// `fates-check received <n> written <n> unrecorded <n> mismatches
    /// <n>` and a `fates-mismatch <at> <loc>` line per mismatch. Keys are
    /// [`Self::dump`]'s.
    pub fn dump_fates(
        &self,
        sm: &SourceManager,
        interner: &Interner,
        received: &[Loc],
    ) -> String {
        let mut out = String::new();
        if self.is_full() {
            Dumper::new(self, sm, interner).write_fates(&mut out, received);
        }
        out
    }

    /// Recorded facts for every `#`-directive line read while recording in
    /// [`crate::PpRecordScope::Full`] scope (WP-5533). Empty in
    /// [`crate::PpRecordScope::Structure`] scope.
    pub fn dir_facts(&self) -> impl ExactSizeIterator<Item = DirFact> + '_ {
        let pairs = if self.is_full() {
            let n = self.fates.dirs.len().min(self.fates.dir_info.len());
            &self.fates.dirs[..n]
        } else {
            &[]
        };
        let info = &self.fates.dir_info[..pairs.len()];
        pairs.iter().zip(info.iter()).map(|(&(hash, end), &b)| {
            let (kind, unused_text, unevaluated_operand, pragma) =
                decode_dir_info(b).unwrap_or((DirLineKind::Invalid, false, false, PragmaDisposition::None));
            DirFact { hash, end, kind, unused_text, unevaluated_operand, pragma }
        })
    }

    /// Recorded facts for every module or import directive whose tokens were
    /// not delivered in `runs` while recording in
    /// [`crate::PpRecordScope::Full`] scope (WP-5533). Empty in
    /// [`crate::PpRecordScope::Structure`] scope.
    pub fn mod_dirs(&self) -> impl ExactSizeIterator<Item = ModDirFact> + '_ {
        let rows = if self.is_full() { self.fates.mod_dirs.as_slice() } else { &[] };
        rows.iter().map(|&(lo, end, flags)| ModDirFact {
            lo,
            end,
            has_skipped_attrs: flags & MOD_DIR_HAS_ATTRS != 0,
        })
    }

    /// Recorded disposition and unused-text facts for every `_Pragma(...)`
    /// operator recorded in [`crate::PpRecordScope::Full`] scope (WP-5533).
    /// Empty in [`crate::PpRecordScope::Structure`] scope.
    pub fn pragma_op_facts(&self) -> impl ExactSizeIterator<Item = PragmaOpFact> + '_ {
        let rows = if self.is_full() { self.fates.pragma_ops.as_slice() } else { &[] };
        rows.iter().map(|&(op, packed)| {
            let exp = ExpIx(packed & IX_MASK);
            let unused_text = packed & PRAGMA_OP_UNUSED_TEXT != 0;
            let pragma =
                PragmaDisposition::from_u8((packed >> PRAGMA_OP_DISP_SHIFT) as u8).unwrap_or_default();
            PragmaOpFact { op, exp, pragma, unused_text }
        })
    }

    /// Sorted, deduplicated file byte ranges `[lo, end)` of delivered tokens
    /// that the consumer skipped unparsed on valid code while recording in
    /// [`crate::PpRecordScope::Full`] scope (WP-5533). Empty in
    /// [`crate::PpRecordScope::Structure`] scope.
    pub fn client_skipped(&self) -> &[(Loc, Loc)] {
        if self.is_full() { self.fates.client_skipped.as_slice() } else { &[] }
    }

    /// Count of leading inclusion rows in [`Self::incs`] that were read
    /// when a restored PCH prefix was built rather than in this run (WP-5533).
    /// `0` when no PCH record was restored.
    pub fn carried_inclusions(&self) -> usize {
        if self.is_full() { self.fates.carried_incs.min(self.incs.len()) } else { 0 }
    }

    /// The directive-facts dump (`-fkiln-dump-pp-record=dir-facts`, WP-5533):
    /// one `dir-fact` line per `#`-directive line, one `mod-dir` line per
    /// recorded module/import directive, one `pragma-op` line per `_Pragma`
    /// operator, and a `dir-facts-summary` line. Empty in
    /// [`crate::PpRecordScope::Structure`] scope.
    pub fn dump_dir_facts(&self, sm: &SourceManager, interner: &Interner) -> String {
        let mut out = String::new();
        if self.is_full() {
            Dumper::new(self, sm, interner).write_dir_facts(&mut out);
        }
        out
    }

    /// Checks F1 against `received`, the locations a client received (in
    /// any order): every one whose written place is a token of a file, of
    /// argument text or of a replacement list must be exactly one
    /// [`Fate::Delivered`] of that token, and no list of those tokens or of
    /// any written argument or replacement-list token may deliver anything
    /// else (spec/pp.md "Fates"). Written tokens with an
    /// [`Fate::Unrecorded`] are counted, not checked. Under a record
    /// carried with a PCH snapshot, a delivery in one of the prefix's runs
    /// counts as received (when the PCH was built; `received` holds this
    /// run's tokens only). A delivery whose `spelled_in` is not a written
    /// place is not checked, as such a received token is not.
    pub fn check_fates(&self, sm: &SourceManager, received: &[Loc]) -> FateCheck {
        let mut by_at: Vec<(Loc, Loc)> = received
            .iter()
            .filter_map(|&l| match self.spelled_in(sm, l) {
                SpelledIn::File(at) | SpelledIn::Arg(at) | SpelledIn::Body(_, at) => Some((at, l)),
                _ => None,
            })
            .collect();
        by_at.sort_unstable();
        let mut check = FateCheck { received: by_at.len(), ..FateCheck::default() };
        if !self.is_full() {
            return check;
        }
        // The runs carried from a PCH prefix were received when the PCH was
        // built (not in `received`): a delivery in one counts as received.
        let carried = self.fates.carried_sorted();
        let at_build = |l: Loc| {
            let i = carried.partition_point(|&(a, _, _)| a <= l);
            i > 0 && l <= carried[i - 1].1
        };
        check.carried = self.check_carried(sm, received, &at_build);
        // Every written token received from, and every argument and
        // replacement-list token (whose fates may claim a delivery).
        let mut subjects: Vec<Loc> = by_at.iter().map(|x| x.0).collect();
        subjects.extend(self.fate_subjects(sm));
        subjects.sort_unstable();
        subjects.dedup();
        let mut lo = 0;
        for at in subjects {
            while lo < by_at.len() && by_at[lo].0 < at {
                lo += 1;
            }
            let hi = lo + by_at[lo..].iter().take_while(|x| x.0 == at).count();
            let fates = self.fates_vec(sm, at);
            check.written += 1;
            if fates.iter().any(|x| x.1 == Fate::Unrecorded) {
                check.unrecorded += 1;
                continue;
            }
            // A delivery whose written place `received` would not hold
            // (`spelled_in` not `File`, `Arg` or `Body`: e.g. prefix text
            // a restored source manager cannot verify) is not checked.
            let placed = |l: Loc| {
                matches!(
                    self.spelled_in(sm, l),
                    SpelledIn::File(_) | SpelledIn::Arg(_) | SpelledIn::Body(..)
                )
            };
            let mut got: Vec<Loc> = fates
                .iter()
                .filter_map(|x| match x.1 {
                    Fate::Delivered { at } if placed(at) => Some(at),
                    _ => None,
                })
                .collect();
            got.sort_unstable();
            let mut want: Vec<Loc> = by_at[lo..hi].iter().map(|x| x.1).collect();
            let mut built: Vec<Loc> = got.iter().copied().filter(|&l| at_build(l)).collect();
            if !built.is_empty() {
                built.dedup();
                want.extend(built);
                want.sort_unstable();
            }
            check.mismatches.extend(sorted_difference(&got, &want).map(|l| (at, l)));
        }
        check
    }
}

/// The locations in one of two sorted lists and not the other, counting
/// repeats (a location twice in one and once in the other is once in the
/// result).
fn sorted_difference<'a>(one: &'a [Loc], two: &'a [Loc]) -> impl Iterator<Item = Loc> + 'a {
    let (mut x, mut y) = (one.iter().peekable(), two.iter().peekable());
    std::iter::from_fn(move || {
        loop {
            match (x.peek().copied(), y.peek().copied()) {
                (Some(a), Some(b)) if a == b => {
                    x.next();
                    y.next();
                }
                (Some(&a), Some(&b)) if a < b => {
                    x.next();
                    return Some(a);
                }
                (_, Some(&b)) => {
                    y.next();
                    return Some(b);
                }
                (Some(&a), None) => {
                    x.next();
                    return Some(a);
                }
                (None, None) => return None,
            }
        }
    })
}

impl PpRecord {
    fn fates_vec(&self, sm: &SourceManager, at: Loc) -> Vec<(Option<ExpIx>, Fate)> {
        if !self.is_full() || !at.is_valid() || at.is_macro() {
            return Vec::new();
        }
        let ix = self.fate_index(sm);
        let mut res = Vec::new();
        if let Some(d) = ix.def_at(at) {
            let def = &self.defs[d as usize].def;
            let off = at.to_raw() - def.def_start.to_raw();
            let Ok(b) = def.rel.binary_search_by_key(&off, |&(lo, _)| lo) else {
                return res;
            };
            let class = body_classes(def, self.va_opt)[b];
            if class & OPERATOR != 0 {
                return res;
            }
            let restored = self.defs[d as usize].source == DefSource::Restored;
            for &e in ix.exps_of(d) {
                let x = &self.exps[e as usize];
                let exp = Some(ExpIx(e));
                let elided = self.flags(ExpIx(e)).contains(ExpFlags::VA_ELIDED);
                let fate = if restored {
                    Some(Fate::Unrecorded)
                } else if class & IN_VA_OPT != 0 && ix.va_taken(e) != Some(true) {
                    Some(match ix.va_taken(e) {
                        Some(false) => Fate::Dropped { exp: ExpIx(e), arg: None },
                        _ => Fate::Unrecorded,
                    })
                } else if class & GNU_COMMA != 0 && elided {
                    Some(Fate::Dropped { exp: ExpIx(e), arg: None })
                } else if !x.entry.is_valid() {
                    Some(Fate::Unrecorded)
                } else {
                    None
                };
                if let Some(f) = fate {
                    res.push((exp, f));
                    continue;
                }
                let inst = match self.row(x.entry) {
                    Some((EntryKind::Single, _)) => x.entry,
                    _ => x.entry.with_offset(off),
                };
                // The expansion copied another copy of this text (a
                // definition imported again from a header unit built in
                // the same run): the entries do not show this token copied.
                if sm.spelling_loc(inst) != at {
                    res.push((exp, Fate::Unrecorded));
                    continue;
                }
                let mut w = Walk { r: self, sm, ix: &ix, sink: VecSink(Vec::new()), emitted: 0 };
                let _ = w.walk(inst, ix.ctx_of(e), 0);
                res.extend(w.sink.0.into_iter().map(|f| (exp, f)));
            }
        } else {
            // Text of a skipped group was never read as tokens.
            if let Some(c) = self.cond_at(sm, at)
                && self.cond(c).outcome() != CondOutcome::Taken
            {
                return res;
            }
            let ctx = if ix.in_directive(at) { DIR } else { TOP };
            let mut w = Walk { r: self, sm, ix: &ix, sink: VecSink(Vec::new()), emitted: 0 };
            let _ = w.walk(at, ctx, 0);
            res.extend(w.sink.0.into_iter().map(|f| (None, f)));
        }
        drop(ix);
        let gaps = RecordFlags(
            RecordFlags::LOC_SPACE_EXHAUSTED.0 | RecordFlags::TRUNCATED.0 | RecordFlags::RESTORED.0,
        );
        if self.gaps().0 & gaps.0 != 0 && !res.iter().any(|x| x.1 == Fate::Unrecorded) {
            res.push((None, Fate::Unrecorded));
        }
        res
    }

    /// Ends a made token's list as [`Self::fates_vec`] ends a written one.
    fn close(&self, out: &mut Vec<Fate>) {
        let gaps = RecordFlags::LOC_SPACE_EXHAUSTED.0 | RecordFlags::TRUNCATED.0;
        if self.gaps().0 & gaps != 0 && !out.contains(&Fate::Unrecorded) {
            out.push(Fate::Unrecorded);
        }
    }

    /// The written tokens whose fates the dump prints: every argument token
    /// written in a file, and every token of a file definition's
    /// replacement list that is copied into its expansions, by location.
    fn fate_subjects(&self, sm: &SourceManager) -> Vec<Loc> {
        let mut v: Vec<Loc> = self.arg_toks.iter().copied().filter(|l| l.is_file()).collect();
        let ix = self.fate_index(sm);
        for &(_, _, d) in &ix.defs {
            if ix.exps_of(d).is_empty() || !self.defs[d as usize].source.is_file() {
                continue;
            }
            let def = &self.defs[d as usize].def;
            let classes = body_classes(def, self.va_opt);
            for (b, &(lo, _)) in def.rel.iter().enumerate() {
                if classes[b] & OPERATOR == 0 {
                    v.push(def.def_start.with_offset(lo));
                }
            }
        }
        v.sort_unstable();
        v.dedup();
        v
    }
}

impl Dumper<'_, '_> {
    fn fate(&self, f: Fate) -> String {
        match f {
            Fate::Delivered { at } => format!("delivered {}", self.loc(at)),
            Fate::Stringized { made } => format!("stringized {}", self.loc(made)),
            Fate::Pasted { made } => format!("pasted {}", self.loc(made)),
            Fate::Dropped { exp, arg: Some(a) } => {
                format!("dropped {} a{a}", self.exp_keys[exp.index()])
            }
            Fate::Dropped { exp, arg: None } => format!("dropped {}", self.exp_keys[exp.index()]),
            Fate::Invoked { exp } => format!("invoked {}", self.exp_keys[exp.index()]),
            Fate::Directive { exp: Some(e) } => format!("directive {}", self.exp_keys[e.index()]),
            Fate::Directive { exp: None } => "directive".to_string(),
            Fate::Unrecorded => "unrecorded".to_string(),
        }
    }

    /// [`PpRecord::dump_fates`].
    fn write_fates(&self, out: &mut String, received: &[Loc]) {
        let (r, sm) = (self.r, self.sm);
        for at in r.fate_subjects(sm) {
            let text = kiln_lex::token_end(sm, self.interner, at, kiln_lex::LexOptions::default())
                .and_then(|end| sm.span_text(Span::new(at, end)))
                .unwrap_or("?");
            let key = self.file_loc(at);
            for (exp, f) in r.fates(sm, at) {
                let _ = write!(out, "fate {key} {text}");
                if let Some(e) = exp {
                    let _ = write!(out, " exp {}", self.exp_keys[e.index()]);
                }
                let _ = writeln!(out, " {}", self.fate(f));
            }
        }
        self.write_carried(out);
        let c = r.check_fates(sm, received);
        let _ = writeln!(
            out,
            "fates-check received {} written {} unrecorded {} mismatches {}",
            c.received,
            c.written,
            c.unrecorded,
            c.mismatches.len()
        );
        for &(at, l) in &c.mismatches {
            let _ = writeln!(out, "fates-mismatch {} {}", self.file_loc(at), self.loc(l));
        }
        self.write_carried_check(out, &c.carried);
    }

    /// [`PpRecord::dump_dir_facts`].
    fn write_dir_facts(&self, out: &mut String) {
        let r = self.r;
        let mut dirs_n = 0usize;
        for f in r.dir_facts() {
            dirs_n += 1;
            let _ = write!(
                out,
                "dir-fact {}..{} {}",
                self.file_loc(f.hash),
                self.file_loc(f.end),
                f.kind.as_str()
            );
            if f.kind == DirLineKind::Pragma {
                let _ = write!(out, " pragma={}", f.pragma.as_str());
            }
            if f.unused_text {
                out.push_str(" unused_text");
            }
            if f.unevaluated_operand {
                out.push_str(" unevaluated");
            }
            out.push('\n');
        }
        let mut mod_dirs_n = 0usize;
        for m in r.mod_dirs() {
            mod_dirs_n += 1;
            let _ = write!(out, "mod-dir {}..{}", self.file_loc(m.lo), self.file_loc(m.end));
            if m.has_skipped_attrs {
                out.push_str(" skipped_attrs");
            }
            out.push('\n');
        }
        let mut pragma_ops_n = 0usize;
        for p in r.pragma_op_facts() {
            pragma_ops_n += 1;
            let _ = write!(
                out,
                "pragma-op {} exp {} pragma={}",
                self.loc(p.op),
                self.exp_keys[p.exp.index()],
                p.pragma.as_str()
            );
            if p.unused_text {
                out.push_str(" unused_text");
            }
            out.push('\n');
        }
        let mut client_skipped_n = 0usize;
        for &(lo, end) in r.client_skipped() {
            client_skipped_n += 1;
            let _ = writeln!(out, "client-skipped {}..{}", self.file_loc(lo), self.file_loc(end));
        }
        let _ = writeln!(
            out,
            "dir-facts-summary dirs {dirs_n} mod_dirs {mod_dirs_n} pragma_ops {pragma_ops_n} client_skipped {client_skipped_n} carried_incs {} client_discarded {} text_module_dir {}",
            r.carried_inclusions(),
            r.client_discarded(),
            r.has_text_module_directive()
        );
    }
}

#[cfg(test)]
mod tests {
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_snap::{Reader, Writer};
    use kiln_source::{Loc, SourceManager};

    use super::super::{PpRecord, RecordCarry};
    use crate::{PpOptions, Preprocessor};

    type Damage = Box<dyn Fn(&mut PpRecord)>;

    /// WP-5043: the fate logs carried by a snapshot are checked on restore;
    /// a damaged log (an expansion out of range, a location the source
    /// manager never allocated, a directive line not in one buffer range, a
    /// run across entries) refuses the record (the driver then replays the
    /// header), never a panic. An intact copy restores, its directive lines
    /// in a virtual buffer and in a `#line`'d region included.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn damaged_fate_logs_refuse_the_record() {
        let sm = SourceManager::new();
        let interner = kiln_lex::Interner::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let src = "#define F(a, ...) a __VA_OPT__(+) __VA_ARGS__\n\
                   #define DO(s) _Pragma(s)\nint x = F(1, 2);\nDO(\"GCC diagnostic push\")\n\
                   #line 90 \"elsewhere.h\"\n#define G 3\nint y = F(G);\n";
        let main = sm.add_virtual("t.cpp", src.into()).unwrap();
        let other = sm.add_virtual("o.h", "int o;\n".into()).unwrap();
        let opts = PpOptions { pp_record: true, ..PpOptions::default() };
        let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        let mut w = Writer::new();
        w.put(pp.record().unwrap());
        let bytes = w.into_bytes();
        let decoded = || -> PpRecord { Reader::new(&bytes).get().unwrap() };
        let d = decoded();
        assert!(
            !d.fates.runs.is_empty()
                && !d.fates.puncts.is_empty()
                && !d.fates.pragma_ops.is_empty()
        );
        assert!(d.fates.va_opt.len() == 2 && d.fates.dirs.len() == 4);
        let restore = |rec: &PpRecord| {
            let mut w = Writer::new();
            w.put(rec);
            let b = w.into_bytes();
            let opts = PpOptions { pp_record: true, ..PpOptions::default() };
            let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
            let mut r = Reader::new(&b);
            pp.snap_restore_record(&mut r).map(|c| (c, pp.record().unwrap().is_complete()))
        };
        assert_eq!(restore(&decoded()).unwrap(), (RecordCarry::Restored, true));
        let (far, elsewhere) = (1 << 20, sm.loc(other, 0));
        // Never allocated: a file and a macro location past every entry.
        let (no_file, no_macro) = (Loc::from_raw(0x7fff_0000), Loc::from_raw(0xffff_0000));
        let valid_file_loc = d.fates.dirs[0].0;
        let valid_file_end = d.fates.dirs[0].1;
        let valid_macro_loc = d.fates.pragma_ops[0].0;
        assert!(valid_macro_loc.is_macro());
        // (what, the refusal's reason, the damage)
        let (range, alloc, dir, run, dir_len, dir_byte, pragma_res, mod_flags, mod_dir) = (
            "out of range",
            "not allocated",
            "not in one buffer range",
            "not in one range or entry",
            "directive fact table length",
            "invalid kind or flags",
            "reserved bits",
            "unknown flag bits",
            "module directive is not in one buffer range",
        );
        let client_skip_range = "non-empty file buffer range";
        let client_skip_sorted = "not sorted";
        let flags_unknown = "unknown bits";
        let damaged: [(&str, &str, Damage); 29] = [
            ("punct", range, Box::new(move |r| r.fates.puncts[0].1 = far)),
            ("punct file loc", alloc, Box::new(move |r| r.fates.puncts[0].0 = no_file)),
            ("punct macro loc", alloc, Box::new(move |r| r.fates.puncts[0].0 = no_macro)),
            ("pragma_op", range, Box::new(move |r| r.fates.pragma_ops[0].1 = far)),
            (
                "pragma_op with disp out of range",
                range,
                Box::new(move |r| r.fates.pragma_ops[0].1 = far | (1 << 30)),
            ),
            (
                "pragma_op reserved bit",
                pragma_res,
                Box::new(|r| r.fates.pragma_ops[0].1 |= 1 << 28),
            ),
            ("pragma_op file loc", alloc, Box::new(move |r| r.fates.pragma_ops[0].0 = no_file)),
            ("pragma_op macro loc", alloc, Box::new(move |r| r.fates.pragma_ops[0].0 = no_macro)),
            (
                "dir loc",
                alloc,
                Box::new(move |r| *r.fates.dirs.last_mut().unwrap() = (no_file, no_file)),
            ),
            ("dir across files", dir, Box::new(move |r| r.fates.dirs[0].1 = elsewhere)),
            (
                "dir_info length mismatch",
                dir_len,
                Box::new(|r| {
                    r.fates.dir_info.pop();
                }),
            ),
            ("dir_info out-of-range kind 24", dir_byte, Box::new(|r| r.fates.dir_info[0] = 24)),
            ("dir_info out-of-range kind 31", dir_byte, Box::new(|r| r.fates.dir_info[0] = 31)),
            (
                "dir_info high bit on define",
                dir_byte,
                Box::new(|r| r.fates.dir_info[0] = (super::DirLineKind::Define as u8) | (1 << 6)),
            ),
            (
                "dir_info bit 7 on if",
                dir_byte,
                Box::new(|r| r.fates.dir_info[0] = (super::DirLineKind::If as u8) | (1 << 7)),
            ),
            (
                "mod_dir unknown flags",
                mod_flags,
                Box::new(move |r| r.fates.mod_dirs.push((valid_file_loc, valid_file_loc, 1 << 1))),
            ),
            (
                "mod_dir unallocated",
                alloc,
                Box::new(move |r| r.fates.mod_dirs.push((no_file, no_file, 0))),
            ),
            (
                "mod_dir across files",
                mod_dir,
                Box::new(move |r| r.fates.mod_dirs.push((valid_file_loc, elsewhere, 0))),
            ),
            (
                "mod_dir macro loc",
                mod_dir,
                Box::new(move |r| r.fates.mod_dirs.push((valid_macro_loc, valid_macro_loc, 0))),
            ),
            (
                "client_skipped unallocated",
                alloc,
                Box::new(move |r| r.fates.client_skipped.push((no_file, no_file))),
            ),
            (
                "client_skipped empty",
                client_skip_range,
                Box::new(move |r| r.fates.client_skipped.push((valid_file_loc, valid_file_loc))),
            ),
            (
                "client_skipped across files",
                client_skip_range,
                Box::new(move |r| r.fates.client_skipped.push((valid_file_loc, elsewhere))),
            ),
            (
                "client_skipped macro loc",
                client_skip_range,
                Box::new(move |r| {
                    r.fates.client_skipped.push((valid_macro_loc, valid_macro_loc.with_offset(1)));
                }),
            ),
            (
                "client_skipped unsorted",
                client_skip_sorted,
                Box::new(move |r| {
                    let a = (valid_file_loc, valid_file_loc.with_offset(1));
                    let b = (valid_file_loc.with_offset(1), valid_file_end);
                    r.fates.client_skipped.push(b);
                    r.fates.client_skipped.push(a);
                }),
            ),
            ("flags unknown bit", flags_unknown, Box::new(|r| r.flags.insert_status(1 << 9))),
            ("last_hi", alloc, Box::new(move |r| r.fates.last_hi = no_macro)),
            ("va_opt", range, Box::new(move |r| r.fates.va_opt[0].0 = far)),
            ("dir", dir, Box::new(|r| r.fates.dirs[0] = (r.fates.dirs[0].1, r.fates.dirs[0].0))),
            ("run", run, Box::new(move |r| r.fates.runs[0].1 = elsewhere)),
        ];
        // Also check empty run explicitly.
        let mut empty_run = decoded();
        empty_run.fates.runs[0].2 = 0;
        let e = format!("{}", restore(&empty_run).expect_err("empty run"));
        assert!(e.contains("PpRecord") && e.contains(run), "empty run: {e}");
        for (what, why, damage) in damaged {
            let mut rec = decoded();
            damage(&mut rec);
            let e = format!("{}", restore(&rec).expect_err(what));
            assert!(e.contains("PpRecord") && e.contains(why), "{what}: {e}");
        }
        assert!(!decoded().fates.dirs[0].0.is_macro() && decoded().fates.last_hi != Loc::INVALID);
        assert_eq!(decoded().fates.dirs.len(), decoded().fates.dir_info.len());
    }
}
