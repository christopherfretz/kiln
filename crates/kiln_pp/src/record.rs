//! The preprocessing record (spec/pp.md "Preprocessing record"): what
//! macro expansion did, kept on request ([`crate::PpOptions::pp_record`])
//! so that a tooling client can ask where a token location came from.
//!
//! Nothing is stored per token. The record keeps the definitions (with
//! their history), one row per expansion with its argument spans, and a
//! side index of the source-manager entries made in macro expansion;
//! [`PpRecord::origin`] reads a location's entry and finds it there.
//!
//! It also keeps one row per conditional directive (live and dead, with
//! its outcome and its links to the rest of its conditional), one per
//! inclusion directive (with its outcome and the instance it entered),
//! and the `#pragma once` that took effect; [`PpRecord::inclusion_of`]
//! gives a location's include context.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use kiln_lex::{Interner, Symbol};
use kiln_source::fx::FxHashMap;
use kiln_source::{ExpansionKind, FileId, FileOrigin, Loc, SourceManager, Span};

use kiln_snap::Snap;

use crate::macros::MacroDef;
use crate::options::PpRecordScope;

// Define PpRecord's methods through this macro so newly added public shared
// accessors are counted at entry, even if they never inspect a table.
macro_rules! record_methods {
    (@methods [$($methods:tt)*]) => {
        impl PpRecord { $($methods)* }
    };
    (@methods [$($methods:tt)*]
        $(#[$attr:meta])* pub fn $name:ident $(<$($param:lifetime),+>)?
        (&$($lifetime:lifetime)? $receiver:ident $(, $($args:tt)*)?)
        $(-> $result:ty)? $body:block $($rest:tt)*
    ) => {
        record_methods! { @methods [
            $($methods)*
            $(#[$attr])* pub fn $name $(<$($param),+>)?
            (&$($lifetime)? $receiver $(, $($args)*)?) $(-> $result)? {
                $receiver.count_read();
                $body
            }
        ] $($rest)* }
    };
    (@methods [$($methods:tt)*] $(#[$attr:meta])* pub $next:ident $($rest:tt)*) => {
        compile_error!("public PpRecord methods must be audited shared accessors");
    };
    (@methods [$($methods:tt)*] $method:item $($rest:tt)*) => {
        record_methods! { @methods [$($methods)* $method] $($rest)* }
    };
    ($($methods:tt)*) => {
        record_methods! { @methods [] $($methods)* }
    };
}

mod carried;
mod carry;
mod fates;
mod lazy;
mod scope_neutrality;
mod shadow;
mod stage3;
mod written;
pub use carried::{Carried, CarriedCheck};
pub use carry::RecordCarry;
pub use fates::{DeliveredBefore, Fate, FateCheck};
pub(crate) use scope_neutrality::{
    CondScopeMacro, CondScopeMacroKind, macro_def_is_scope_hazardous, scan_skipped_arm,
};
pub use scope_neutrality::{ScopeMacroHazard, ScopeNeutrality};
pub(crate) use shadow::{DIV_DIRECT, DIV_INDIRECT, ROW_CDIV, ROW_INFL, RecShadow};
pub use shadow::{Divergence, ShadowInfo, ShadowStats};
pub(crate) use stage3::SavedScopes;
pub use stage3::{Made, Query, Read, ReadKind, ReadOwner, StackEvent, StackKind};
use stage3::{SCOPE_NONE, ScopedProv};
pub use written::{NoWritten, Place, Written};

/// A definition's index in [`PpRecord::defs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Snap)]
pub struct DefIx(u32);

/// An expansion's index in [`PpRecord::exps`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Snap)]
pub struct ExpIx(u32);

impl DefIx {
    /// The index.
    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// The definition at position `i` of [`PpRecord::defs`].
    ///
    /// # Panics
    /// If `i` does not fit in a `u32`.
    pub fn from_index(i: usize) -> DefIx {
        DefIx(u32::try_from(i).expect("a definition index"))
    }
}

impl ExpIx {
    /// The index.
    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// The expansion at position `i` of [`PpRecord::exps`].
    ///
    /// # Panics
    /// If `i` does not fit in a `u32`.
    pub fn from_index(i: usize) -> ExpIx {
        ExpIx(u32::try_from(i).expect("an expansion index"))
    }
}

/// No expansion (a `u32` slot).
const NONE: u32 = u32::MAX;
/// Expansion indices fit below the flag bits of [`Expansion::parent`].
const IX_MASK: u32 = 0x0FFF_FFFF;

/// Where a definition came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snap)]
pub enum DefSource {
    /// A `#define` in a file.
    File,
    /// A builtin macro (`__LINE__`, `__has_include`, `_Pragma`, ...).
    Builtin,
    /// The predefines text of `<built-in>` (including an identical `-D`
    /// redefinition of an active predefined macro, WP-3963).
    Predefined,
    /// The `<command line>` part of the predefines buffer (`-D`, `-U`) or
    /// [`crate::PpOptions::defines`] / `undefines`.
    CommandLine,
    /// A `#define`, `#undef`, or inclusion inside a file entered via
    /// `-include` or `-imacros`, or transitively `#include`d from one
    /// (WP-3971).
    ForcedInclude,
    /// Not seen being defined: restored from a PCH snapshot or a
    /// preprocessor-state record, or imported; registered when first met.
    Restored,
}

impl DefSource {
    /// Written in a physical source file (`File` or `ForcedInclude`).
    pub const fn is_file(self) -> bool {
        matches!(self, DefSource::File | DefSource::ForcedInclude)
    }

    /// Injected by the command line (`CommandLine` or `ForcedInclude`).
    pub const fn is_command_line(self) -> bool {
        matches!(self, DefSource::CommandLine | DefSource::ForcedInclude)
    }

    /// The direct [`Provenance`] implied by this source alone.
    pub const fn direct_provenance(self) -> Provenance {
        match self {
            DefSource::Predefined => Provenance::PREDEFINE,
            DefSource::CommandLine | DefSource::ForcedInclude => Provenance::CMDLINE,
            DefSource::File | DefSource::Builtin | DefSource::Restored => Provenance::EMPTY,
        }
    }
}

/// Transitive macro/directive provenance flags (spec/pp.md "Preprocessing
/// record", WP-3963, WP-3971): whether a conditional, definition, `#undef`, or
/// inclusion depends on command-line inputs (`-D`, `-U`, `-include`,
/// `-imacros`) and/or predefined macros (`<built-in>`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Snap)]
pub struct Provenance(u8);

impl Provenance {
    /// Purely source-driven (no command-line or predefined provenance).
    pub const EMPTY: Provenance = Provenance(0);
    /// Depends on a command-line input: a `-D` (other than an identical
    /// redefinition of an active predefined macro), a `-U`, or a `#define` /
    /// `#undef` inside a `-include` / `-imacros` file (or transitively its
    /// `#include`s).
    pub const CMDLINE: Provenance = Provenance(1);
    /// Depends on a predefined macro (including an identical `-D`
    /// redefinition of an active predefined macro).
    pub const PREDEFINE: Provenance = Provenance(2);
    /// All defined provenance bits.
    pub const ALL: Provenance = Provenance(Self::CMDLINE.0 | Self::PREDEFINE.0);

    /// No provenance flag is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// All bits in `other` are set.
    pub const fn contains(self, other: Provenance) -> bool {
        self.0 & other.0 == other.0
    }

    /// The raw flag bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Constructs a [`Provenance`] from raw flag bits masked to [`Self::ALL`].
    pub(crate) const fn from_bits_masked(bits: u8) -> Self {
        Provenance(bits & Self::ALL.0)
    }

    /// True if no reserved bits are set.
    pub(crate) const fn is_valid(self) -> bool {
        self.0 & !Self::ALL.0 == 0
    }
}

impl std::ops::BitOr for Provenance {
    type Output = Provenance;

    fn bitor(self, rhs: Provenance) -> Provenance {
        Provenance(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for Provenance {
    fn bitor_assign(&mut self, rhs: Provenance) {
        self.0 |= rhs.0;
    }
}

/// How a definition stopped being in effect (the latest event).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snap)]
pub enum DefEnd {
    /// Still in effect (or made current again by `pop_macro`).
    Live,
    /// Ended by the `#undef` (or `-U`) whose `#` is at the location.
    Undef(Loc),
    /// Replaced by a redefinition.
    Replaced(DefIx),
    /// Replaced by a `pop_macro`: the location is its event's `at` (the
    /// `#`, or the `_Pragma` token), see [`PpRecord::stack_events`].
    Popped(Loc),
}

/// One definition.
#[derive(Debug, Snap)]
pub struct Definition {
    /// The definition.
    pub def: Arc<MacroDef>,
    /// Where it came from.
    pub source: DefSource,
    /// Transitive provenance: direct provenance of `source` unioned with the
    /// enclosing conditional's provenance (WP-3963, WP-3971).
    pub provenance: Provenance,
    /// The `#` of the `#define` (invalid for builtin and restored ones).
    pub hash: Loc,
    /// The end of the directive: the newline of its last line (invalid
    /// like `hash`).
    pub end: Loc,
    /// How it ended.
    pub ended: DefEnd,
    /// Start of its parameter locations in `params`.
    params: u32,
}

/// Flags of one expansion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Snap)]
pub struct ExpFlags(u8);

impl ExpFlags {
    /// Expanded inside a directive (`#if`, `#include`, ...).
    pub const IN_DIRECTIVE: ExpFlags = ExpFlags(1);
    /// The variadic argument was omitted (`F(1)` for `F(a, ...)`).
    pub const VA_ELIDED: ExpFlags = ExpFlags(2);
    /// Error recovery regrouped the arguments (too many arguments, a
    /// braced list split by commas): a client should not edit inside it.
    pub const REGROUPED: ExpFlags = ExpFlags(4);

    /// No flag.
    pub const fn empty() -> ExpFlags {
        ExpFlags(0)
    }

    pub(crate) const fn from_bits(b: u8) -> ExpFlags {
        ExpFlags(b)
    }

    /// All of `f` are set.
    pub const fn contains(self, f: ExpFlags) -> bool {
        self.0 & f.0 == f.0
    }

    /// The flags as bits.
    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// One expansion (24 bytes).
#[derive(Clone, Copy, Debug, Snap)]
pub struct Expansion {
    /// The definition expanded.
    pub def: DefIx,
    /// The invocation's name token.
    pub name: Loc,
    /// The `)` of a function-like invocation, else the name (may be in
    /// another entry than `name`).
    pub end: Loc,
    /// Base of the result's entry (replacement list, the single token of a
    /// trivial expansion, a builtin's result); invalid for an empty one.
    pub entry: Loc,
    /// `ExpIx` of the parent (or `IX_MASK`), flags in the top 4 bits.
    parent: u32,
    /// Start of its arguments in `args`.
    args: u32,
}

/// One argument row: its token locations start at `tok_start` in
/// `arg_toks`; `hi` is the end of its last token, or the `,`/`)` that
/// ended it when it is empty.
#[derive(Clone, Copy, Debug, Snap)]
struct ArgRow {
    tok_start: u32,
    hi: Loc,
}

/// One argument of an expansion, as collected (before pre-expansion).
#[derive(Clone, Copy, Debug)]
pub struct Arg<'a> {
    /// From the first token to the end of the last; empty at the `,` or
    /// `)` that ended an empty argument.
    pub span: Span,
    /// The locations of its tokens.
    pub toks: &'a [Loc],
}

/// One `#undef` or `-U`.
#[derive(Clone, Copy, Debug, Snap)]
pub struct Undef {
    /// The directive's `#`.
    pub hash: Loc,
    /// The name token.
    pub name_loc: Loc,
    /// The name.
    pub name: Symbol,
    /// `File`, `Predefined`, `CommandLine` or `ForcedInclude`.
    pub source: DefSource,
    /// Transitive provenance: direct provenance of `source` unioned with the
    /// enclosing conditional's provenance (WP-3963, WP-3971).
    pub provenance: Provenance,
    /// The definition it ended, if the name was defined.
    pub ended: Option<DefIx>,
}

/// A skipped `#define` or `#undef` directive's index in
/// [`PpRecord::skipped_macros`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Snap)]
pub struct SkippedMacroIx(u32);

impl SkippedMacroIx {
    /// The index.
    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// The row at position `i` of [`PpRecord::skipped_macros`].
    ///
    /// # Panics
    /// If `i` does not fit in a `u32`.
    pub fn from_index(i: usize) -> SkippedMacroIx {
        SkippedMacroIx(u32::try_from(i).expect("a row index"))
    }
}

/// Which macro directive was met inside a skipped conditional group
/// (spec/pp.md "Preprocessing record", WP-3970).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Snap)]
pub enum SkippedMacroKind {
    /// `#define`.
    Define,
    /// `#undef`.
    Undef,
}

/// One `#define` or `#undef` directive met inside a skipped conditional group
/// (48 bytes plus any macro name text; spec/pp.md "Preprocessing record",
/// WP-3970).
///
/// Kept separate from [`PpRecord::defs`] and [`PpRecord::undefs`] so no
/// consumer can confuse a skipped directive with an active macro definition.
/// Stores the spelled macro name without interning into [`Interner`] so
/// skipped groups never alter symbol numbering when recording is enabled.
#[derive(Clone, Debug, PartialEq, Eq, Snap)]
pub struct SkippedMacro {
    /// The directive's `#`: its key.
    pub hash: Loc,
    /// The end of the directive's logical line (same definition as
    /// [`Conditional::end`]: past line splices and multi-line block comments).
    pub end: Loc,
    /// The macro name token's file span (an empty span right after the
    /// directive name when missing, or the first non-identifier token's span
    /// when malformed).
    pub name_span: Span,
    /// The written macro name identifier (with line splices removed), or
    /// `None` when missing or malformed.
    pub name: Option<Box<str>>,
    /// Whether this was a `#define` or `#undef`.
    pub kind: SkippedMacroKind,
    /// For `#define` with a valid name: true iff `(` immediately followed the
    /// name with no intervening whitespace ([cpp.replace]). Always false for
    /// `#undef` and malformed `#define`.
    pub function_like: bool,
    /// `CondIx` of the innermost enclosing skipped conditional row (`NONE` if
    /// unavailable).
    cond: u32,
    /// The entered inclusion holding the directive (`NONE`: main file or
    /// predefines; matches [`PpRecord::inclusion_of`]).
    parent: u32,
}

impl SkippedMacro {
    /// The written macro name, if well-formed.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The innermost enclosing skipped conditional row whose group holds this
    /// directive.
    pub fn cond(&self) -> Option<CondIx> {
        (self.cond != NONE).then_some(CondIx(self.cond))
    }

    /// The entered inclusion whose range holds this directive (`None`: main
    /// file or predefines).
    pub fn parent(&self) -> Option<IncIx> {
        (self.parent != NONE).then_some(IncIx(self.parent))
    }

    /// From the `#` to the end of the directive's logical line.
    pub fn directive(&self) -> Span {
        Span::new(self.hash, self.end)
    }

    /// True if this row is a skipped `#define`.
    pub fn is_define(&self) -> bool {
        self.kind == SkippedMacroKind::Define
    }

    /// True if this row is a skipped `#undef`.
    pub fn is_undef(&self) -> bool {
        self.kind == SkippedMacroKind::Undef
    }

    /// True if this row is a function-like skipped `#define`.
    pub fn is_function_like(&self) -> bool {
        self.function_like
    }
}

/// A conditional directive's index in [`PpRecord::conds`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Snap)]
pub struct CondIx(u32);

/// An inclusion directive's index in [`PpRecord::incs`]; an entered one
/// also names its instance (the include context of what lies in it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Snap)]
pub struct IncIx(u32);

/// A skipped inclusion directive's index in [`PpRecord::skipped_inclusions`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Snap)]
pub struct SkippedIncIx(u32);

impl CondIx {
    /// The index.
    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// The row at position `i` of [`PpRecord::conds`].
    ///
    /// # Panics
    /// If `i` does not fit in a `u32`.
    pub fn from_index(i: usize) -> CondIx {
        CondIx(u32::try_from(i).expect("a row index"))
    }
}

impl IncIx {
    /// The index.
    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// The row at position `i` of [`PpRecord::incs`].
    ///
    /// # Panics
    /// If `i` does not fit in a `u32`.
    pub fn from_index(i: usize) -> IncIx {
        IncIx(u32::try_from(i).expect("a row index"))
    }
}

impl SkippedIncIx {
    /// The index.
    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// The row at position `i` of [`PpRecord::skipped_inclusions`].
    ///
    /// # Panics
    /// If `i` does not fit in a `u32`.
    pub fn from_index(i: usize) -> SkippedIncIx {
        SkippedIncIx(u32::try_from(i).expect("a row index"))
    }
}

/// The kind of a conditional directive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CondKind {
    /// `#if`.
    If,
    /// `#ifdef`.
    Ifdef,
    /// `#ifndef`.
    Ifndef,
    /// `#elif`.
    Elif,
    /// `#elifdef`.
    Elifdef,
    /// `#elifndef`.
    Elifndef,
    /// `#else`.
    Else,
    /// `#endif`.
    Endif,
}

impl CondKind {
    const ALL: [CondKind; 8] = [
        CondKind::If,
        CondKind::Ifdef,
        CondKind::Ifndef,
        CondKind::Elif,
        CondKind::Elifdef,
        CondKind::Elifndef,
        CondKind::Else,
        CondKind::Endif,
    ];

    /// `#if`, `#ifdef` or `#ifndef`: it opens a conditional.
    pub const fn is_opener(self) -> bool {
        matches!(self, CondKind::If | CondKind::Ifdef | CondKind::Ifndef)
    }

    /// The directive name.
    pub const fn name(self) -> &'static str {
        match self {
            CondKind::If => "if",
            CondKind::Ifdef => "ifdef",
            CondKind::Ifndef => "ifndef",
            CondKind::Elif => "elif",
            CondKind::Elifdef => "elifdef",
            CondKind::Elifndef => "elifndef",
            CondKind::Else => "else",
            CondKind::Endif => "endif",
        }
    }
}

/// What became of a conditional directive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CondOutcome {
    /// Its condition was evaluated true (`#else`: no sibling was taken):
    /// its group was preprocessed.
    Taken,
    /// Its condition was evaluated false (or was erroneous), or an `#else`
    /// whose sibling was taken: its group was skipped.
    NotTaken,
    /// An `#elif*` after a taken group: its condition was never evaluated.
    NotEvaluated,
    /// A directive of a conditional nested in a skipped group: nesting
    /// only, nothing evaluated.
    Dead,
    /// A live `#endif`.
    Closes,
}

impl CondOutcome {
    const ALL: [CondOutcome; 5] = [
        CondOutcome::Taken,
        CondOutcome::NotTaken,
        CondOutcome::NotEvaluated,
        CondOutcome::Dead,
        CondOutcome::Closes,
    ];

    fn name(self) -> &'static str {
        match self {
            CondOutcome::Taken => "taken",
            CondOutcome::NotTaken => "not-taken",
            CondOutcome::NotEvaluated => "not-evaluated",
            CondOutcome::Dead => "dead",
            CondOutcome::Closes => "closes",
        }
    }
}

/// The bit of [`Conditional::opener`] that marks an include guard, and of
/// [`Conditional::next`] that marks an unterminated conditional.
const TOP_BIT: u32 = 1 << 31;

/// One conditional directive (20 bytes).
#[derive(Clone, Copy, Debug, Snap)]
pub struct Conditional {
    /// The directive's `#`: its key.
    pub hash: Loc,
    /// The end of the directive name: the condition is `cond..end`.
    pub cond: Loc,
    /// The end of the directive's logical line: its newline (past line
    /// splices and a block comment that continues on later lines), or the
    /// end of the file.
    pub end: Loc,
    /// `CondIx` of the opener (`IX_MASK`: none), kind in bits 28..31,
    /// `TOP_BIT`: an include guard kiln recognized.
    opener: u32,
    /// `CondIx` of the next directive of the conditional (`IX_MASK`: none
    /// yet), outcome in bits 28..31, `TOP_BIT` (on an opener): the file
    /// ended inside the conditional.
    next: u32,
}

impl Conditional {
    /// The directive's kind.
    pub fn kind(&self) -> CondKind {
        CondKind::ALL[((self.opener >> 28) & 7) as usize]
    }

    /// What became of it.
    pub fn outcome(&self) -> CondOutcome {
        CondOutcome::ALL.get(((self.next >> 28) & 7) as usize).copied().unwrap_or(CondOutcome::Dead)
    }

    /// The `#if`/`#ifdef`/`#ifndef` of its conditional (itself for an
    /// opener; `None` for a stray `#elif`/`#else`/`#endif`).
    pub fn opener(&self) -> Option<CondIx> {
        let o = self.opener & IX_MASK;
        (o != IX_MASK).then_some(CondIx(o))
    }

    /// The next `#elif*`/`#else`/`#endif` of its conditional (`None` for an
    /// `#endif`, and for the last directive of a conditional the file
    /// ended in, or that is still open).
    pub fn next(&self) -> Option<CondIx> {
        let n = self.next & IX_MASK;
        (n != IX_MASK).then_some(CondIx(n))
    }

    /// On an opener: kiln recognized it as the file's include guard (its
    /// controlling macro decides whether a later `#include` is skipped).
    /// Final once the inclusion holding it has ended.
    pub fn is_guard(&self) -> bool {
        self.opener & TOP_BIT != 0
    }

    /// On an opener: the file ended inside the conditional (an error).
    pub fn is_unterminated(&self) -> bool {
        self.next & TOP_BIT != 0
    }

    /// From the `#` to the end of the directive's logical line.
    pub fn directive(&self) -> Span {
        Span::new(self.hash, self.end)
    }

    /// What follows the directive name to the end of the logical line,
    /// untrimmed (comments included; empty for a bare `#else`).
    pub fn condition(&self) -> Span {
        Span::new(self.cond, self.end)
    }

    /// True if this row controls a skipped conditional arm (`NotTaken`,
    /// `NotEvaluated`, or a non-`#endif` `Dead` directive with an opener;
    /// WP-5217).
    pub fn is_skipped_arm(&self) -> bool {
        self.kind() != CondKind::Endif
            && self.opener().is_some()
            && matches!(
                self.outcome(),
                CondOutcome::NotTaken | CondOutcome::NotEvaluated | CondOutcome::Dead
            )
    }
}

/// The kind of an inclusion directive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snap)]
pub enum IncKind {
    /// `#include`.
    Include,
    /// `#include_next`.
    IncludeNext,
    /// `#import`.
    Import,
    /// A header-unit `import <h>;` / `import "h";`.
    HeaderImport,
    /// `#embed`.
    Embed,
    /// `-include`: an `#include` line of the command-line part of the
    /// predefines buffer.
    CommandLine,
}

impl IncKind {
    fn name(self) -> &'static str {
        match self {
            IncKind::Include => "include",
            IncKind::IncludeNext => "include_next",
            IncKind::Import => "import",
            IncKind::HeaderImport => "header-import",
            IncKind::Embed => "embed",
            IncKind::CommandLine => "-include",
        }
    }
}

/// What became of an inclusion directive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snap)]
pub enum IncOutcome {
    /// The file was entered; `base` is the location of its byte 0 in this
    /// inclusion (the instance's range).
    Entered {
        /// Byte 0 of the inclusion's range.
        base: Loc,
    },
    /// Not entered: `#pragma once`, or an earlier `#import` of the file.
    SkippedOnce,
    /// Not entered: kiln recognized the file's include guard and its
    /// controlling macro is defined, by `def` (`None` in
    /// [`PpRecordScope::Structure`], which does not record definitions).
    SkippedGuard {
        /// The guard macro's definition current at the directive (`None` in
        /// [`PpRecordScope::Structure`]).
        def: Option<DefIx>,
    },
    /// No file found (an error, or `-MG`).
    NotFound,
    /// Entering the file would pass the include depth limit (an error).
    DepthLimit,
    /// The depth limit was hit earlier and the file had already been
    /// entered once: it is not entered again (clang's include-cycle cut).
    AfterDepthLimit,
    /// No usable header name: nothing was looked up (an error).
    Malformed,
    /// An `#embed` whose resource was found and embedded.
    Embedded,
    /// A header-unit import whose unit was not read from source here: its
    /// macros came from a module file (the record is then incomplete,
    /// [`RecordFlags::IMPORTED`]) or from an earlier import in this
    /// translation unit. When kiln replays the copy of the header a module
    /// file carries, that copy's range is this row's instance (its rows
    /// have this context), not a range of `file`.
    Imported,
}

impl IncOutcome {
    fn name(self) -> &'static str {
        match self {
            IncOutcome::Entered { .. } => "entered",
            IncOutcome::SkippedOnce => "skipped-once",
            IncOutcome::SkippedGuard { .. } => "skipped-guard",
            IncOutcome::NotFound => "not-found",
            IncOutcome::DepthLimit => "depth-limit",
            IncOutcome::AfterDepthLimit => "after-depth-limit",
            IncOutcome::Malformed => "malformed",
            IncOutcome::Embedded => "embedded",
            IncOutcome::Imported => "imported",
        }
    }
}

/// One inclusion directive.
#[derive(Clone, Debug, Snap)]
pub struct Inclusion {
    /// The directive's `#` (the first token, `import` or `export`, of a
    /// header-unit import): its key.
    pub hash: Loc,
    /// The end of the directive's logical line (the end of the `;` of a
    /// header-unit import).
    pub end: Loc,
    /// The header name as written in the file: for a name from a macro, the
    /// invocation (the token `H` of `#include H`), never a macro location;
    /// for a malformed directive, the token that ended it.
    pub name: Span,
    /// The name with its delimiters, after macro expansion (`<vector>`,
    /// `"x.h"`); empty for a malformed directive.
    pub written: Box<str>,
    /// The file found (see spec/pp.md for which outcomes have one).
    pub file: Option<FileId>,
    /// The search-path index it was found at (`None`: relative to the
    /// includer, or an absolute name, or no file). For an `#embed`, the
    /// index in the `--embed-dir` list.
    pub lookup: Option<u32>,
    /// The directive's kind.
    pub kind: IncKind,
    /// Where the directive is: `File`, `Predefined`, `CommandLine` or
    /// `ForcedInclude`.
    pub source: DefSource,
    /// Transitive provenance in [`PpRecordScope::Full`] scope (direct
    /// provenance of `source`, enclosing conditional, and any macros expanded
    /// in the operand/`#embed` parameters); [`Provenance::EMPTY`] in
    /// [`PpRecordScope::Structure`] scope.
    pub provenance: Provenance,
    /// What became of it.
    pub outcome: IncOutcome,
    /// The first expansion entered while reading the name (`NONE`).
    name_exp: u32,
    /// The entered inclusion holding the directive (`NONE`: the main
    /// file, the predefines).
    parent: u32,
}

impl Inclusion {
    /// The entered inclusion whose range holds the directive (`None`: the
    /// main file or the predefines buffer).
    pub fn parent(&self) -> Option<IncIx> {
        (self.parent != NONE).then_some(IncIx(self.parent))
    }

    /// The name came from a macro: the first expansion entered while it
    /// was read (the name's expansions are the `IN_DIRECTIVE` rows from it
    /// whose name lies in [`Inclusion::name`]).
    pub fn name_exp(&self) -> Option<ExpIx> {
        (self.name_exp != NONE).then_some(ExpIx(self.name_exp))
    }

    /// From the `#` (or `import`/`export`) to the end of the directive's
    /// logical line (or `;` for a header-unit import).
    pub fn directive(&self) -> Span {
        Span::new(self.hash, self.end)
    }

    /// `<...>` (else `"..."`); `None` for a malformed directive.
    pub fn angled(&self) -> Option<bool> {
        match self.written.as_bytes().first() {
            Some(b'<') => Some(true),
            Some(b'"') => Some(false),
            _ => None,
        }
    }
}

/// What kind of operand a [`SkippedInclusion`] directive carries (spec/pp.md
/// "Preprocessing record", WP-3728).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snap)]
pub enum SkippedIncOperandKind {
    /// A single raw header-name token (`"y.h"` or `<y.h>`).
    HeaderName,
    /// Raw preprocessing tokens of a macro-form operand (`#include HDR`,
    /// `#include MAKE_HDR(a, b)`), kept as written without macro expansion,
    /// lookup, or evaluation.
    Macro,
    /// No usable operand (nothing after the directive name, an unterminated
    /// `"` or `<`, an empty `""` or `<>`, or a prefixed string literal).
    Malformed,
}

impl SkippedIncOperandKind {
    fn name(self) -> &'static str {
        match self {
            SkippedIncOperandKind::HeaderName => "header-name",
            SkippedIncOperandKind::Macro => "macro",
            SkippedIncOperandKind::Malformed => "malformed",
        }
    }
}

/// What a [`SkippedInclusion`] directive with a header-name operand would
/// resolve to under the TU's header-search state at that point, when
/// [`crate::PpOptions::pp_record_resolve_skipped`] is enabled (spec/pp.md
/// "Preprocessing record", WP-3865).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Snap)]
pub enum SkippedIncResolution {
    /// Not resolved: skipped-inclusion resolution was disabled (opt-in off),
    /// the operand was not a literal header-name (`Macro` or `Malformed`),
    /// the directive was inside a module-file replay, or lookup failed with an
    /// error / unsupported resolver.
    #[default]
    Unresolved,
    /// Header or `#embed` search found this file (same [`FileId`] identity as
    /// live inclusions, without entering it or perturbing preprocessor/driver
    /// state).
    Found(FileId),
    /// Search completed and no matching file was found.
    NotFound,
}

/// One inclusion directive (`#include`, `#include_next`, `#import`, `#embed`)
/// met inside a skipped conditional group (56 bytes plus its written operand;
/// spec/pp.md "Preprocessing record", WP-3728, WP-3865, WP-5183).
#[derive(Clone, Debug, Snap)]
pub struct SkippedInclusion {
    /// The directive's `#`: its key.
    pub hash: Loc,
    /// The end of the directive's logical line (same definition as
    /// [`Conditional::end`]: past line splices and multi-line block comments).
    pub end: Loc,
    /// The operand's written range in the file (the header-name token, the
    /// span of the raw macro tokens, or the offending/empty span for
    /// [`SkippedIncOperandKind::Malformed`]).
    pub operand: Span,
    /// The operand text as spelled: the raw header-name token (`"y.h"`,
    /// `<y.h>`) for `HeaderName`, the raw tokens joined as written for
    /// `Macro`, or empty for `Malformed`.
    pub written: Box<str>,
    /// The directive's kind (`Include`, `IncludeNext`, `Import`, or `Embed`).
    pub kind: IncKind,
    /// Whether `written` is a header-name, a macro operand, or malformed.
    pub operand_kind: SkippedIncOperandKind,
    /// Whether an enclosing conditional group's condition was locally proven to
    /// require a positive `__has_include` (for `#include`) or
    /// `__has_include_next` (for `#include_next`) check with the exact same
    /// literal header-name operand (including quotes vs angle brackets) and the
    /// same search start (`includer` file and `include_next` start index) as
    /// this directive (spec/pp.md "Preprocessing record", WP-5183).
    ///
    /// Always `false` for non-`HeaderName` operands, `#import`, `#embed`,
    /// macro-form `__has_include(MACRO)` operands, or any condition where the
    /// local Boolean proof fails closed.
    pub guarded_by_has_include: bool,
    /// Would-be header/resource resolution under the TU's search state when
    /// [`crate::PpOptions::pp_record_resolve_skipped`] is on;
    /// [`SkippedIncResolution::Unresolved`] otherwise (WP-3865).
    pub resolution: SkippedIncResolution,
    /// `CondIx` of the innermost enclosing skipped conditional row (`NONE` if
    /// unavailable, e.g. truncated).
    cond: u32,
    /// The entered inclusion holding the directive (`NONE`: main file or
    /// predefines; matches [`PpRecord::inclusion_of`]).
    parent: u32,
}

impl SkippedInclusion {
    /// The innermost enclosing skipped conditional row whose group holds this
    /// directive.
    pub fn cond(&self) -> Option<CondIx> {
        (self.cond != NONE).then_some(CondIx(self.cond))
    }

    /// The entered inclusion whose range holds this directive (`None`: main
    /// file or predefines).
    pub fn parent(&self) -> Option<IncIx> {
        (self.parent != NONE).then_some(IncIx(self.parent))
    }

    /// From the `#` to the end of the directive's logical line.
    pub fn directive(&self) -> Span {
        Span::new(self.hash, self.end)
    }

    /// The resolved [`FileId`] when [`Self::resolution`] is
    /// [`SkippedIncResolution::Found`].
    pub fn resolved_file(&self) -> Option<FileId> {
        match self.resolution {
            SkippedIncResolution::Found(f) => Some(f),
            SkippedIncResolution::NotFound | SkippedIncResolution::Unresolved => None,
        }
    }

    /// True iff this skipped `#include` / `#include_next` is both locally
    /// proven to require a matching positive `__has_include` /
    /// `__has_include_next` guard ([`Self::guarded_by_has_include`]) and
    /// probed as [`SkippedIncResolution::NotFound`]: its controlling group
    /// cannot be entered in this search configuration (WP-5183).
    pub fn is_settled_missing(&self) -> bool {
        self.guarded_by_has_include && self.resolution == SkippedIncResolution::NotFound
    }

    /// `<...>` (`Some(true)`) or `"..."` (`Some(false)`) when `operand_kind`
    /// is [`SkippedIncOperandKind::HeaderName`]; `None` for macro or malformed
    /// operands.
    pub fn angled(&self) -> Option<bool> {
        if self.operand_kind != SkippedIncOperandKind::HeaderName {
            return None;
        }
        match self.written.as_bytes().first() {
            Some(b'<') => Some(true),
            Some(b'"') => Some(false),
            _ => None,
        }
    }

    /// Whether the operand is a raw header-name token (`"..."` or `<...>`).
    pub fn is_header_name(&self) -> bool {
        self.operand_kind == SkippedIncOperandKind::HeaderName
    }

    /// Whether the operand is a non-header-name macro operand.
    pub fn is_macro(&self) -> bool {
        self.operand_kind == SkippedIncOperandKind::Macro
    }

    /// Whether the operand was malformed.
    pub fn is_malformed(&self) -> bool {
        self.operand_kind == SkippedIncOperandKind::Malformed
    }
}

/// One live `#line` directive or GNU line marker (`# <n> ["file" [flags...]]`)
/// (8 bytes; spec/pp.md "Preprocessing record", WP-3893).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Snap)]
pub struct LineDirective {
    /// The directive's `#`: its key. Use [`PpRecord::inclusion_of`] on `hash`
    /// to obtain the inclusion instance.
    pub hash: Loc,
    /// The end of the directive's logical line (same definition as
    /// [`Conditional::end`]: its newline past line splices and multi-line
    /// block comments, or the end of the file).
    pub end: Loc,
}

impl LineDirective {
    /// From the `#` to the end of the directive's logical line.
    pub fn directive(&self) -> Span {
        Span::new(self.hash, self.end)
    }
}

/// The include context of a location ([`PpRecord::inclusion_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IncContext {
    /// The main file (the root of every chain).
    Main,
    /// The predefines buffer `<built-in>` (predefines, `-D`, `-U`, the
    /// `-include` lines).
    Builtin,
    /// The inclusion (instance) whose range holds it: an `Entered` row,
    /// or an `Imported` one whose module file's copy was replayed.
    Inclusion(IncIx),
    /// A location of a declaration imported from a module image: the
    /// buffer is one of [`PpRecord::images`]`[image]`'s files, which this
    /// translation unit did not preprocess (not recorded,
    /// [`RecordFlags::IMPORTED`]).
    Imported {
        /// The index in [`PpRecord::images`].
        image: u32,
    },
    /// A location the record did not see entered: invalid, unknown, or in
    /// a buffer lexed in its own range that is not the main file (a
    /// scratch buffer, a named module's replayed unit).
    Unknown,
}

/// An import whose unit was built from its module file's declaration
/// image (spec/pp.md "Preprocessing record", stage 4): its purview was not
/// preprocessed here, so the record has no rows for it; a location in one
/// of its `files` answers [`Origin::Imported`] (a macro location) or
/// [`IncContext::Imported`].
#[derive(Clone, Debug, PartialEq, Eq, Snap)]
pub struct ImageUnit {
    /// The module (`M`, `M:P`).
    pub module: Box<str>,
    /// The module name of the import.
    pub at: Loc,
    /// The buffers the image's locations are in (its file table, the
    /// unit's main file first).
    pub files: Box<[FileId]>,
}

/// What made a token spelled in scratch space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MadeKind {
    /// `##`.
    Paste,
    /// `#` (or `#__VA_OPT__`).
    Stringize,
    /// A builtin macro's result.
    Builtin,
    /// The text of a `_Pragma` operand.
    PragmaText,
    /// A macro-expanded `<...>` glued into a header name.
    HeaderName,
    /// The `##` of a paste that formed no valid token (for its diagnostic).
    InvalidPaste,
    /// The bytes of an `#embed` directive (WP-2544): `exp` is `None` and
    /// `from` the directive's `#`.
    Embed,
}

/// A kind of entry row (the top 4 bits of the row's `u32`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntryKind {
    Body = 0,
    Single = 1,
    Paste = 2,
    Stringize = 3,
    Builtin = 4,
    PragmaText = 5,
    HeaderName = 6,
    InvalidPaste = 7,
}

impl EntryKind {
    fn from_bits(b: u32) -> EntryKind {
        match b {
            0 => EntryKind::Body,
            1 => EntryKind::Single,
            2 => EntryKind::Paste,
            3 => EntryKind::Stringize,
            4 => EntryKind::Builtin,
            5 => EntryKind::PragmaText,
            6 => EntryKind::HeaderName,
            _ => EntryKind::InvalidPaste,
        }
    }

    fn made(self) -> Option<MadeKind> {
        Some(match self {
            EntryKind::Body | EntryKind::Single => return None,
            EntryKind::Paste => MadeKind::Paste,
            EntryKind::Stringize => MadeKind::Stringize,
            EntryKind::Builtin => MadeKind::Builtin,
            EntryKind::PragmaText => MadeKind::PragmaText,
            EntryKind::HeaderName => MadeKind::HeaderName,
            EntryKind::InvalidPaste => MadeKind::InvalidPaste,
        })
    }
}

/// Where a token location came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Not a macro location.
    File(Loc),
    /// Body token `tok` of `exp`'s definition.
    Body {
        /// The expansion.
        exp: ExpIx,
        /// The body token's index.
        tok: u32,
    },
    /// A token of argument `arg` of `exp`, substituted at body token
    /// `use_tok`.
    Arg {
        /// The expansion.
        exp: ExpIx,
        /// The argument's index.
        arg: u32,
        /// The body token (a parameter) it was substituted for.
        use_tok: u32,
        /// Its location before substitution (ask again if it is a macro
        /// location).
        from: Loc,
        /// Its index among the argument's tokens, when `from` is one.
        index: Option<u32>,
    },
    /// A token spelled in scratch space.
    Made {
        /// The expansion it was made in (`None` for a header name).
        exp: Option<ExpIx>,
        /// What made it.
        kind: MadeKind,
        /// The entry's expansion range (see spec/pp.md).
        from: Span,
        /// The body tokens of `exp`'s definition that `from` covers (the
        /// operands of a paste, the `#` and its operand), when it lies in
        /// the replacement list.
        body: Option<(u32, u32)>,
    },
    /// A macro location of a declaration imported from a module image,
    /// whose expansion location is in one of
    /// [`PpRecord::images`]`[image]`'s files: made when the module was
    /// compiled, not here (not recorded, [`RecordFlags::IMPORTED`]).
    Imported {
        /// The index in [`PpRecord::images`].
        image: u32,
    },
    /// A macro location the record did not see made.
    Unknown,
}

/// Where a source token is written, after following argument substitutions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpelledIn {
    /// The location is directly in a main or included source file.
    File(Loc),
    /// A substituted argument written at this file location.
    Arg(Loc),
    /// A replacement-list byte at this location in a source definition.
    Body(DefIx, Loc),
    /// A token made by this source definition.
    Made(DefIx, MadeKind),
    /// No recorded source spelling or source definition applies.
    Outside,
}

/// One use of a parameter in a replacement list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Use {
    /// The body token's index.
    pub tok: u32,
    /// How it is used.
    pub kind: ParamUse,
    /// Inside `__VA_OPT__( )`.
    pub in_va_opt: bool,
}

/// How a parameter is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamUse {
    /// Substituted (pre-expanded).
    Plain,
    /// Operand of `#`, or a non-paste parameter inside `#__VA_OPT__( )`.
    Stringized,
    /// Next to a `##` paste operator (substituted unexpanded, including inside
    /// `#__VA_OPT__( )`).
    PasteOperand,
}

/// Gaps in what the record covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Snap)]
pub struct RecordFlags(u8);

impl RecordFlags {
    /// A PCH snapshot or a preprocessor-state record was installed, or a
    /// definition was met that the record did not see made.
    pub const RESTORED: RecordFlags = RecordFlags(1);
    /// A named module's unit was built from its declaration image (its
    /// purview was not preprocessed here, [`PpRecord::images`]), or a
    /// header unit's macros were met that the record did not see made.
    pub const IMPORTED: RecordFlags = RecordFlags(2);
    /// Location space ran out: an expansion or an inclusion has no
    /// locations of its own.
    pub const LOC_SPACE_EXHAUSTED: RecordFlags = RecordFlags(4);
    /// More expansions than the record can index (2^28).
    pub const TRUNCATED: RecordFlags = RecordFlags(8);
    /// Shadow preprocessing could not follow part of the run (a restored
    /// prefix, a header unit, assembler-with-cpp, the include depth
    /// limit, a record overflow, a stable-entered file turned volatile):
    /// every read is `Indirect` (the reads made before it first turned on
    /// are rewritten at that moment, later ones stored so) and every row
    /// is influenced (spec/pp.md "Shadow preprocessing").
    pub const SHADOW_INCOMPLETE: RecordFlags = RecordFlags(16);

    /// No gap.
    pub const fn empty() -> RecordFlags {
        RecordFlags(0)
    }

    /// All of `f` are set.
    pub const fn contains(self, f: RecordFlags) -> bool {
        self.0 & f.0 == f.0
    }

    /// No flag is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The flags as bits.
    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// Why a record is [`RecordFlags::RESTORED`] ([`PpRecord::restored_why`],
/// spec/pp.md "Coverage"): one bit per cause, empty exactly when the
/// record is not `RESTORED`. A `Full` record carried with a PCH snapshot
/// is complete; these are what cannot be carried.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RestoredWhy(u8);

impl RestoredWhy {
    /// A PCH snapshot was restored without a record (the PCH was built
    /// with recording off): the prefix's rows are absent.
    pub const NOT_CARRIED: RestoredWhy = RestoredWhy(1);
    /// A `Full` consumer restored a PCH whose record is `Structure`
    /// scoped: the prefix's macro tables are absent.
    pub const STRUCTURE_PREFIX: RestoredWhy = RestoredWhy(2);
    /// A preprocessor-state record was installed
    /// (`Preprocessor::install_state`): its macros came without rows.
    pub const STATE_RECORD: RestoredWhy = RestoredWhy(4);
    /// A definition was met that the record did not see made (source
    /// [`DefSource::Restored`]).
    pub const UNSEEN_DEFINITION: RestoredWhy = RestoredWhy(8);
    /// Every cause, with its name in the dump.
    pub const ALL: [(RestoredWhy, &'static str); 4] = [
        (RestoredWhy::NOT_CARRIED, "not-carried"),
        (RestoredWhy::STRUCTURE_PREFIX, "structure-prefix"),
        (RestoredWhy::STATE_RECORD, "state-record"),
        (RestoredWhy::UNSEEN_DEFINITION, "unseen-definition"),
    ];

    /// No cause.
    pub const fn empty() -> RestoredWhy {
        RestoredWhy(0)
    }

    /// All of `w` are set.
    pub const fn contains(self, w: RestoredWhy) -> bool {
        self.0 & w.0 == w.0
    }

    /// No cause is set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The causes as bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// The names of the causes set, in bit order.
    pub fn names(self) -> impl Iterator<Item = &'static str> {
        Self::ALL.into_iter().filter(move |&(w, _)| self.contains(w)).map(|(_, n)| n)
    }

    const fn known(self) -> bool {
        self.0 & !0xf == 0
    }
}

/// The preprocessing record of one translation unit.
#[derive(Debug, Snap)]
pub struct PpRecord {
    #[snap(skip)]
    read_count: AtomicU64,
    scope: PpRecordScope,
    defs: Vec<Definition>,
    exps: Vec<Expansion>,
    args: Vec<ArgRow>,
    arg_toks: Vec<Loc>,
    params: Vec<Loc>,
    /// Base of each Macro entry made in expansion, with
    /// `EntryKind << 28 | ExpIx` (`IX_MASK`: none); sorted by base.
    entries: Vec<(Loc, u32)>,
    undefs: Vec<Undef>,
    /// `Arc::as_ptr` of every recorded definition (the record keeps each
    /// alive, so an address is never reused while it is a key), and of
    /// every alias. Rebuilt after a snapshot restore.
    #[snap(skip)]
    by_ptr: FxHashMap<usize, DefIx>,
    /// A header unit's exported definitions as its importers see them
    /// (they went through the preprocessor-state record, spec/modules.md
    /// §11.13 "Header units"), each with the definition recorded in the
    /// unit: kept alive here, keyed in `by_ptr`.
    aliases: Vec<(Arc<MacroDef>, DefIx)>,
    /// The imports whose unit was built from a declaration image.
    images: Vec<ImageUnit>,
    /// The last declaration image that lists each file. Rebuilt from
    /// `images` after snapshot restore.
    #[snap(skip)]
    image_by_file: BTreeMap<FileId, usize>,
    flags: SharedFlags,
    /// Why the record is `RESTORED` ([`RestoredWhy`] bits).
    restored_why: AtomicU8,
    /// Parameter locations of the `#define` being read.
    #[snap(skip)]
    pub(crate) pending_params: Vec<Loc>,
    /// The end of the `#define` being read (its line's newline).
    pub(crate) pending_end: Loc,
    /// The main predefines buffer and the offset where
    /// [`crate::PpOptions::defines`] start.
    pub(crate) predef_tail: Option<(FileId, u32)>,
    va_opt: Symbol,
    conds: Vec<Conditional>,
    /// Non-neutral scope-neutrality entries for skipped conditional arms,
    /// strictly sorted by `CondIx` (WP-5217). Preserved in both `Full` and
    /// `Structure` scope and carried across PCH snapshots.
    cond_scope_non_neutral: Vec<(u32, ScopeNeutrality)>,
    /// Macro names altered in a conditional arm (skipped or live) in a way
    /// that can affect enclosing namespace / linkage-specification scope when
    /// expanded live (WP-5217). Preserved in both `Full` and `Structure` scope
    /// and carried across PCH snapshots.
    cond_scope_macros: Vec<CondScopeMacro>,
    /// Live macro expansions (and live mentions of skipped scope-macro
    /// definitions) whose expansion can change enclosing namespace / linkage
    /// scope across macro configurations (WP-5217). Preserved in both `Full`
    /// and `Structure` scope and carried across PCH snapshots.
    scope_macro_hazards: Vec<ScopeMacroHazard>,
    /// Previous main files replaced by [`crate::Preprocessor::enter_next_main_file`]
    /// (e.g. a snapshot-restored prefix file; WP-5217).
    prefix_main_files: Vec<FileId>,
    /// Fast lookup tables rebuilt from `cond_scope_macros` on snapshot restore.
    #[snap(skip)]
    scope_macro_index: ScopeMacroIndex,
    /// `scope_macro_hazards` sorted by `(use_loc, chain, arm)` for O(log n)
    /// span queries; rebuilt on demand and not snapshotted.
    #[snap(skip)]
    scope_hazard_index: lazy::LazyIndex<usize, Vec<ScopeMacroHazard>>,
    /// `(inc_loc, IncIx)` for every entered inclusion, sorted by `inc_loc` for
    /// O(log n + k) span queries; rebuilt on demand and not snapshotted.
    #[snap(skip)]
    entered_inc_index: lazy::LazyIndex<usize, Vec<(Loc, u32)>>,
    incs: Vec<Inclusion>,
    skipped_inclusions: Vec<SkippedInclusion>,
    skipped_macros: Vec<SkippedMacro>,
    line_directives: Vec<LineDirective>,
    /// Base of each entered inclusion's range with its `IncIx`; sorted by
    /// base.
    inc_bases: Vec<(Loc, u32)>,
    onces: Vec<Loc>,
    /// The resource of each `Embedded` row that has one, by `IncIx`
    /// ([`PpRecord::resource`]); sorted.
    resources: Vec<(u32, Box<str>)>,
    /// The main file (its own range is the root context).
    pub(crate) main_file: Option<FileId>,
    /// Stage 3: made-token operands, condition reads, queries, push/pop
    /// events, conditional nesting.
    s3: stage3::Stage3,
    /// Shadow preprocessing's tables ([`crate::PpOptions::shadow`]);
    /// not carried by a snapshot.
    #[snap(skip)]
    shadow: Option<Box<RecShadow>>,
    /// What became of each written token ([`PpRecord::fates`]): the
    /// delivered runs, invocation punctuation, `__VA_OPT__` outcomes and
    /// directive lines, carried by a snapshot (WP-5043), with their index
    /// (not carried).
    fates: fates::FateLog,
    /// Every file location where a `__COUNTER__` that was expanded is
    /// written or taken in (`Full` scope; spec/pp.md "Written ranges"),
    /// sorted, without repeats; carried by a snapshot (a span of the
    /// restored prefix taking one in is `Made`, as it is live).
    counter_at: Vec<Loc>,
    /// The bytes of every directive read (`Full` scope): from the start
    /// of its line through its line terminator, and every skipped group;
    /// and the first byte of every file location where a `_Pragma` that
    /// ran is written or taken in; `(lo, hi)` file locations, in reading
    /// order, touching rows joined.
    dir_bytes: Vec<(Loc, Loc)>,
    /// The tables of [`PpRecord::written_range`], built on first use; not
    /// carried by a snapshot.
    #[snap(skip)]
    written: lazy::LazyIndex<(usize, usize), written::NameIndex>,
    /// Argument token position index for [`PpRecord::origin`], built on the
    /// first binary-search miss on a long argument and extended incrementally
    /// as new arguments append; not carried by a snapshot.
    #[snap(skip)]
    arg_pos: OnceLock<ArgPosIndex>,
}

/// Fast O(1) lookup tables rebuilt from [`PpRecord::cond_scope_macros`] after
/// snapshot restore (WP-5217).
#[derive(Debug, Default)]
struct ScopeMacroIndex {
    skipped_scope_defs: FxHashMap<Box<str>, (CondIx, CondIx, bool)>,
    skipped_redefs: FxHashMap<Box<str>, (CondIx, CondIx)>,
    live_scope_changes: FxHashMap<Box<str>, (CondIx, CondIx, bool)>,
}

impl ScopeMacroIndex {
    fn clear(&mut self) {
        self.skipped_scope_defs.clear();
        self.skipped_redefs.clear();
        self.live_scope_changes.clear();
    }

    fn insert(&mut self, entry: &CondScopeMacro) -> bool {
        match entry.kind {
            CondScopeMacroKind::SkippedScopeDef => {
                if let Some(existing) = self.skipped_scope_defs.get_mut(entry.name.as_ref()) {
                    if !entry.function_like {
                        existing.2 = false;
                    }
                    return false;
                }
                self.skipped_scope_defs
                    .insert(entry.name.clone(), (entry.chain, entry.arm, entry.function_like));
                true
            }
            CondScopeMacroKind::SkippedRedefOrUndef => {
                if self.skipped_redefs.contains_key(entry.name.as_ref()) {
                    return false;
                }
                self.skipped_redefs.insert(entry.name.clone(), (entry.chain, entry.arm));
                true
            }
            CondScopeMacroKind::LiveScopeChange => {
                if let Some(existing) = self.live_scope_changes.get_mut(entry.name.as_ref()) {
                    if !entry.function_like {
                        existing.2 = false;
                    }
                    return false;
                }
                self.live_scope_changes
                    .insert(entry.name.clone(), (entry.chain, entry.arm, entry.function_like));
                true
            }
        }
    }

    fn bytes(&self) -> usize {
        use std::mem::size_of;
        self.skipped_scope_defs.capacity() * (size_of::<(Box<str>, (CondIx, CondIx, bool))>() + 1)
            + self.skipped_scope_defs.keys().map(|k| k.len()).sum::<usize>()
            + self.skipped_redefs.capacity() * (size_of::<(Box<str>, (CondIx, CondIx))>() + 1)
            + self.skipped_redefs.keys().map(|k| k.len()).sum::<usize>()
            + self.live_scope_changes.capacity()
                * (size_of::<(Box<str>, (CondIx, CondIx, bool))>() + 1)
            + self.live_scope_changes.keys().map(|k| k.len()).sum::<usize>()
    }
}

/// Arguments with at most this many tokens scan linearly on a binary-search
/// miss instead of building [`ArgPosIndex`].
const SMALL_ARG_SCAN: usize = 8;

/// Incremental index of argument token positions for [`PpRecord::origin`]:
/// marks which arguments are sorted by `Loc` (so a binary-search miss is O(1)
/// `None`), and stores a per-row sorted `(tok, pos)` table for any unsorted
/// long argument (so a miss is O(log n) and returns the first matching
/// position). Because argument rows are append-only, once built the index
/// extends in O(new argument length) per `arg()` without discarding prior rows.
#[derive(Debug, Default)]
struct ArgPosIndex {
    /// Number of [`ArgRow`]s indexed (`0..indexed`).
    indexed: usize,
    /// One bit per indexed [`ArgRow`] (`1` iff its `toks` slice is
    /// `<= SMALL_ARG_SCAN` or sorted by `Loc`).
    sorted: Vec<u64>,
    /// `(arg_row, sorted (tok, pos) pairs)` for unsorted arguments with more
    /// than [`SMALL_ARG_SCAN`] tokens, in ascending `arg_row` order.
    unsorted: Vec<(u32, Vec<(Loc, u32)>)>,
}

impl ArgPosIndex {
    fn bytes(&self) -> usize {
        self.sorted.capacity() * size_of::<u64>()
            + self.unsorted.capacity() * size_of::<(u32, Vec<(Loc, u32)>)>()
            + self
                .unsorted
                .iter()
                .map(|(_, v)| v.capacity() * size_of::<(Loc, u32)>())
                .sum::<usize>()
    }

    fn push_row(&mut self, row: usize, slice: &[Loc]) {
        debug_assert_eq!(row, self.indexed);
        #[cfg(test)]
        ORIGIN_ARG_WORK.with(|n| n.set(n.get() + slice.len().max(1)));
        let word = row / 64;
        if word >= self.sorted.len() {
            self.sorted.resize(word + 1, 0);
        }
        if slice.len() <= SMALL_ARG_SCAN || slice.windows(2).all(|w| w[0] <= w[1]) {
            self.sorted[word] |= 1u64 << (row % 64);
        } else if let Ok(r) = u32::try_from(row) {
            let mut pairs: Vec<(Loc, u32)> = slice
                .iter()
                .enumerate()
                .filter_map(|(pos, &tok)| u32::try_from(pos).ok().map(|p| (tok, p)))
                .collect();
            pairs.sort_unstable();
            pairs.shrink_to_fit();
            self.unsorted.push((r, pairs));
        }
        self.indexed = row + 1;
    }

    fn is_sorted(&self, row: usize) -> bool {
        self.sorted.get(row / 64).is_some_and(|&w| (w >> (row % 64)) & 1 != 0)
    }

    fn find_unsorted(&self, row: u32, tok: Loc) -> Option<u32> {
        let idx = self.unsorted.binary_search_by_key(&row, |&(r, _)| r).ok()?;
        let pairs = &self.unsorted[idx].1;
        let i = pairs.partition_point(|&(t, _)| t < tok);
        pairs.get(i).filter(|&&(t, _)| t == tok).map(|&(_, pos)| pos)
    }
}

#[cfg(test)]
thread_local! {
    /// Token comparisons and index-build steps done by
    /// [`PpRecord::arg_token_index`] on this thread (for scaling tests).
    static ORIGIN_ARG_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// [`RecordFlags`] that the preprocessor may set through a shared
/// reference ([`PpRecord::set_plain_flag`]) while queries read them from
/// any thread. `Relaxed`: the flags are set only by the thread recording,
/// and a reader on another thread sees the record only after it was
/// handed over (a happens-before edge).
#[derive(Debug, Default, Snap)]
struct SharedFlags(AtomicU8);

impl SharedFlags {
    #[inline]
    fn get(&self) -> RecordFlags {
        RecordFlags(self.0.load(Ordering::Relaxed))
    }

    #[inline]
    fn set(&mut self, f: RecordFlags) {
        *self.0.get_mut() = f.0;
    }

    /// Sets the bits of `f` too.
    fn insert(&self, f: RecordFlags) {
        self.0.fetch_or(f.0, Ordering::Relaxed);
    }
}

// A tooling client reads the record (and the source manager it is read
// with) from worker threads (spec/pp.md "Thread safety").
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<PpRecord>();
};

/// A conditional's kind and outcome bits.
const fn cond_bits(kind: CondKind, outcome: CondOutcome) -> (u32, u32) {
    ((kind as u32) << 28, (outcome as u32) << 28)
}

fn ptr(d: &Arc<MacroDef>) -> usize {
    Arc::as_ptr(d) as usize
}

impl PpRecord {
    /// Calls made so far to this record's public shared accessors. Calls
    /// from one accessor to another count separately. This method leaves
    /// the count alone. The counter is local to this record and saturates
    /// at `u64::MAX`.
    pub fn audit_reads(&self) -> u64 {
        self.read_count.load(Ordering::Relaxed)
    }

    /// `Relaxed`: a statistic, read by no query; each call counts once,
    /// whatever the threads.
    fn count_read(&self) {
        let _ = self
            .read_count
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1));
    }
}

record_methods! {
    pub(crate) fn new(va_opt: Symbol, scope: PpRecordScope) -> PpRecord {
        PpRecord {
            read_count: AtomicU64::new(0),
            scope,
            defs: Vec::new(),
            exps: Vec::new(),
            args: Vec::new(),
            arg_toks: Vec::new(),
            params: Vec::new(),
            entries: Vec::new(),
            undefs: Vec::new(),
            by_ptr: FxHashMap::default(),
            aliases: Vec::new(),
            images: Vec::new(),
            image_by_file: BTreeMap::new(),
            flags: SharedFlags::default(),
            restored_why: AtomicU8::new(0),
            pending_params: Vec::new(),
            pending_end: Loc::INVALID,
            predef_tail: None,
            va_opt,
            conds: Vec::new(),
            cond_scope_non_neutral: Vec::new(),
            cond_scope_macros: Vec::new(),
            scope_macro_hazards: Vec::new(),
            prefix_main_files: Vec::new(),
            scope_macro_index: ScopeMacroIndex::default(),
            scope_hazard_index: lazy::LazyIndex::default(),
            entered_inc_index: lazy::LazyIndex::default(),
            incs: Vec::new(),
            skipped_inclusions: Vec::new(),
            skipped_macros: Vec::new(),
            line_directives: Vec::new(),
            inc_bases: Vec::new(),
            onces: Vec::new(),
            resources: Vec::new(),
            main_file: None,
            s3: stage3::Stage3::default(),
            shadow: None,
            fates: fates::FateLog::default(),
            counter_at: Vec::new(),
            dir_bytes: Vec::new(),
            written: lazy::LazyIndex::default(),
            arg_pos: OnceLock::new(),
        }
    }

    /// Turns on the shadow tables (`PpOptions::shadow`).
    pub(crate) fn enable_shadow(&mut self, havoc: crate::options::Havoc, params: bool) {
        self.shadow = Some(Box::new(RecShadow::new(havoc, params)));
    }

    /// A conditional directive; `prev` is the latest row of its
    /// conditional (`NONE` for an opener, or a stray directive), `outer`
    /// (for an opener) the row whose group holds it (`NONE`: none). An
    /// evaluated row takes the reads of the condition just evaluated.
    /// `base_prov` is the current file frame's inherited provenance (HIGH-B,
    /// WP-3963/WP-3971). When `push_scope` is true and the row carries
    /// non-empty local provenance, pushes a new active scope frame and returns
    /// `(row_ix, scope_id)` (WP-5182); `row_ix` is `NONE` once full.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_cond(
        &mut self,
        kind: CondKind,
        outcome: CondOutcome,
        hash: Loc,
        cond: Loc,
        end: Loc,
        prev: u32,
        outer: u32,
        base_prov: Provenance,
        push_scope: bool,
        interner: &Interner,
    ) -> (u32, u32) {
        let c = self.push_cond_row(kind, outcome, hash, cond, end, prev);
        let scope =
            self.attach_cond(c, kind, outcome, prev, outer, base_prov, push_scope, interner);
        (c, scope)
    }

    fn push_cond_row(
        &mut self,
        kind: CondKind,
        outcome: CondOutcome,
        hash: Loc,
        cond: Loc,
        end: Loc,
        prev: u32,
    ) -> u32 {
        let Ok(c) = u32::try_from(self.conds.len()) else { return NONE };
        if c >= IX_MASK {
            self.set_flag(RecordFlags::TRUNCATED);
            return NONE;
        }
        let opener = if kind.is_opener() {
            c
        } else {
            match self.conds.get_mut(prev as usize) {
                Some(p) => {
                    p.next = (p.next & !IX_MASK) | c;
                    p.opener & IX_MASK
                }
                None => IX_MASK,
            }
        };
        let (k, o) = cond_bits(kind, outcome);
        self.s3.cond_index_reset();
        self.conds.push(Conditional { hash, cond, end, opener: opener | k, next: IX_MASK | o });
        c
    }

    /// The opener of row `c` is the include guard kiln recognized.
    pub(crate) fn set_guard(&mut self, c: u32) {
        if let Some(o) = self.conds.get(c as usize).map(|x| x.opener & IX_MASK)
            && let Some(x) = self.conds.get_mut(o as usize)
        {
            x.opener |= TOP_BIT;
        }
    }

    /// The file ended inside the conditional whose latest row is `c`.
    pub(crate) fn set_unterminated(&mut self, c: u32) {
        if let Some(o) = self.conds.get(c as usize).map(|x| x.opener & IX_MASK)
            && let Some(x) = self.conds.get_mut(o as usize)
        {
            x.next |= TOP_BIT;
        }
    }

    /// Records a skipped conditional arm's scope neutrality (WP-5217).
    /// Neutral rows are omitted from the sparse table.
    pub(crate) fn set_cond_scope_neutrality(&mut self, c: CondIx, neutrality: ScopeNeutrality) {
        if neutrality == ScopeNeutrality::Neutral {
            return;
        }
        if !self.conds.get(c.index()).is_some_and(Conditional::is_skipped_arm) {
            return;
        }
        match self.cond_scope_non_neutral.last() {
            Some(&(last, _)) if last < c.0 => self.cond_scope_non_neutral.push((c.0, neutrality)),
            None => self.cond_scope_non_neutral.push((c.0, neutrality)),
            Some(_) => match self.cond_scope_non_neutral.binary_search_by_key(&c.0, |&(i, _)| i) {
                Ok(pos) => self.cond_scope_non_neutral[pos].1 = neutrality,
                Err(pos) => self.cond_scope_non_neutral.insert(pos, (c.0, neutrality)),
            },
        }
    }

    /// Records a macro name altered inside a conditional arm (WP-5217).
    pub(crate) fn push_cond_scope_macro(&mut self, entry: CondScopeMacro) {
        if entry.name.is_empty() {
            return;
        }
        if self.scope_macro_index.insert(&entry) {
            self.cond_scope_macros.push(entry);
        } else if !entry.function_like
            && let Some(prev) = self
                .cond_scope_macros
                .iter_mut()
                .find(|e| e.kind == entry.kind && e.name == entry.name)
        {
            prev.function_like = false;
        }
    }

    /// Rebuilds [`Self::scope_macro_index`] from [`Self::cond_scope_macros`]
    /// after snapshot restore (WP-5217).
    pub(crate) fn rebuild_scope_macro_index(&mut self) {
        self.scope_macro_index.clear();
        for entry in &self.cond_scope_macros {
            let _ = self.scope_macro_index.insert(entry);
        }
        self.scope_hazard_index.reset();
        self.entered_inc_index.reset();
    }

    /// True if any conditional arm has recorded a skipped scope-macro
    /// definition or a live conditional scope-macro change (WP-5217).
    pub(crate) fn has_scope_macro_defs(&self) -> bool {
        !self.scope_macro_index.skipped_scope_defs.is_empty()
            || !self.scope_macro_index.live_scope_changes.is_empty()
    }

    /// Fast lookup of `CondScopeMacroKind::SkippedScopeDef` by name.
    pub(crate) fn skipped_scope_def(&self, name: &str) -> Option<(CondIx, CondIx, bool)> {
        self.scope_macro_index.skipped_scope_defs.get(name).copied()
    }

    /// Fast lookup of `CondScopeMacroKind::LiveScopeChange` by name.
    pub(crate) fn live_scope_change(&self, name: &str) -> Option<(CondIx, CondIx, bool)> {
        self.scope_macro_index.live_scope_changes.get(name).copied()
    }

    /// Fast lookup of `CondScopeMacroKind::SkippedRedefOrUndef` by name.
    pub(crate) fn skipped_redef(&self, name: &str) -> Option<(CondIx, CondIx)> {
        self.scope_macro_index.skipped_redefs.get(name).copied()
    }

    /// Map of skipped scope-macro definitions for `scan_skipped_arm` and
    /// `macro_def_is_scope_hazardous`.
    pub(crate) fn skipped_scope_defs_map(&self) -> &FxHashMap<Box<str>, (CondIx, CondIx, bool)> {
        &self.scope_macro_index.skipped_scope_defs
    }

    /// Records a live macro expansion / mention whose expansion can change
    /// enclosing namespace or linkage-specification scope across macro
    /// configurations (WP-5217).
    pub(crate) fn push_scope_macro_hazard(&mut self, hazard: ScopeMacroHazard) {
        if !hazard.use_loc.is_file() {
            return;
        }
        if self.scope_macro_hazards.last() == Some(&hazard) {
            return;
        }
        self.scope_hazard_index.reset();
        self.scope_macro_hazards.push(hazard);
    }

    /// Records a prior main file before `enter_next_main_file` replaces
    /// `self.main_file` (WP-5217).
    pub(crate) fn push_prefix_main_file(&mut self, file: FileId) {
        if !self.prefix_main_files.contains(&file) {
            self.prefix_main_files.push(file);
        }
    }

    /// An inclusion directive; returns its index (`NONE` once full).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn inclusion(
        &mut self,
        kind: IncKind,
        source: DefSource,
        hash: Loc,
        name: Span,
        written: &str,
        name_exp: u32,
        parent: u32,
        base_prov: Provenance,
        enclosing_cond: u32,
    ) -> u32 {
        let Ok(i) = u32::try_from(self.incs.len()) else { return NONE };
        if i >= IX_MASK {
            self.set_flag(RecordFlags::TRUNCATED);
            return NONE;
        }
        let name_exp = if (name_exp as usize) < self.exps.len() { name_exp } else { NONE };
        let provenance = if self.is_full() {
            source.direct_provenance() | base_prov | self.cond_prov_of_raw(enclosing_cond)
        } else {
            Provenance::EMPTY
        };
        self.entered_inc_index.reset();
        self.incs.push(Inclusion {
            hash,
            end: Loc::INVALID,
            name,
            written: written.into(),
            file: None,
            lookup: None,
            kind,
            source,
            provenance,
            outcome: IncOutcome::Malformed,
            name_exp,
            parent,
        });
        i
    }

    /// The end of inclusion `i`'s directive.
    pub(crate) fn set_inc_end(&mut self, i: u32, end: Loc) {
        if let Some(x) = self.incs.get_mut(i as usize) {
            x.end = end;
        }
    }

    /// What became of inclusion `i`, with the file found and its
    /// search-path index. An `Entered` one becomes an instance.
    /// In `Full` scope, `SkippedGuard` inherits its guard definition's
    /// provenance (and any skipped-directive provenance for that macro), and
    /// `SkippedOnce` inherits the provenance recorded when `#pragma once` or
    /// `#import` marked the file once (MED-4, WP-3963/WP-3971).
    pub(crate) fn set_inc_outcome(
        &mut self,
        i: u32,
        outcome: IncOutcome,
        file: Option<FileId>,
        lookup: Option<u32>,
        interner: &Interner,
    ) {
        let extra_prov = if self.is_full() {
            match outcome {
                IncOutcome::SkippedGuard { def: Some(def) } => {
                    let d = &self.defs[def.index()];
                    d.provenance | self.skipped_macro_prov_of(interner.as_str(d.def.name))
                }
                IncOutcome::SkippedOnce => file.map_or(Provenance::EMPTY, |f| self.once_prov_of(f)),
                _ => Provenance::EMPTY,
            }
        } else {
            Provenance::EMPTY
        };
        let Some(x) = self.incs.get_mut(i as usize) else { return };
        x.outcome = outcome;
        x.file = file;
        x.lookup = lookup;
        x.provenance |= extra_prov;
        self.entered_inc_index.reset();
        if let IncOutcome::Entered { base } = outcome {
            self.set_inc_base(i, base);
        }
    }

    pub(crate) fn inc_prov_of_raw(&self, i: u32) -> Provenance {
        if i == NONE {
            Provenance::EMPTY
        } else {
            self.incs.get(i as usize).map_or(Provenance::EMPTY, |x| x.provenance)
        }
    }

    /// Records provenance for `#import` marking `file` once (either when
    /// `#import` enters `file`, or when `#import` skips a file previously
    /// entered by `#include`, MED-4).
    pub(crate) fn record_import_once_prov(
        &mut self,
        file: FileId,
        inc: u32,
        from_prior_enter: bool,
    ) {
        if !self.is_full() {
            return;
        }
        let mut prov = self.inc_prov_of_raw(inc);
        if from_prior_enter {
            for x in &self.incs {
                if x.file == Some(file) && matches!(x.outcome, IncOutcome::Entered { .. }) {
                    prov |= x.provenance;
                }
            }
        }
        self.record_once_prov(file, prov);
    }

    /// Inclusion `i`'s instance starts at `base` (an `Entered` row, or an
    /// `Imported` one whose module file's copy of the header is replayed).
    pub(crate) fn set_inc_base(&mut self, i: u32, base: Loc) {
        self.entered_inc_index.reset();
        // Bases are handed out in increasing order, except a buffer's own
        // range (location space exhausted, a header unit).
        let at = self.inc_bases.partition_point(|&(b, _)| b <= base);
        self.inc_bases.insert(at, (base, i));
    }

    /// Whether row `i` has an instance (a range of its own).
    fn has_instance(&self, i: u32) -> bool {
        match self.incs.get(i as usize).map(|x| x.outcome) {
            Some(IncOutcome::Entered { .. }) => true,
            Some(IncOutcome::Imported) => self.inc_bases.iter().any(|&(_, j)| j == i),
            _ => false,
        }
    }

    /// The `#pragma once` (or `_Pragma("once")`) at `at` in `file` took effect.
    pub(crate) fn once(
        &mut self,
        at: Loc,
        file: FileId,
        base_prov: Provenance,
        enclosing_cond: u32,
        rec_inc: u32,
    ) {
        self.onces.push(at);
        if self.is_full() {
            let prov =
                base_prov | self.cond_prov_of_raw(enclosing_cond) | self.inc_prov_of_raw(rec_inc);
            self.record_once_prov(file, prov);
        }
    }

    /// The number of expansions so far (where a directive's name
    /// expansions start).
    pub(crate) fn exp_count(&self) -> u32 {
        u32::try_from(self.exps.len()).unwrap_or(NONE)
    }

    // ---- building (the preprocessor's hooks) ----

    /// Sets `f`, a flag that never makes the record `SHADOW_INCOMPLETE`
    /// (`IMPORTED`), from a shared borrow. `RESTORED` is set with its
    /// cause ([`Self::set_restored`]).
    pub(crate) fn set_plain_flag(&self, f: RecordFlags) {
        debug_assert!(
            f.0 & (RecordFlags::TRUNCATED.0
                | RecordFlags::LOC_SPACE_EXHAUSTED.0
                | RecordFlags::SHADOW_INCOMPLETE.0
                | RecordFlags::RESTORED.0)
                == 0
        );
        self.flags.insert(f);
    }

    /// [`Self::restored_why`], not counted as a read.
    fn why(&self) -> RestoredWhy {
        RestoredWhy(self.restored_why.load(Ordering::Relaxed))
    }

    /// Sets `RESTORED` for `why`, from a shared borrow.
    pub(crate) fn set_restored(&self, why: RestoredWhy) {
        debug_assert!(!why.is_empty());
        self.restored_why.fetch_or(why.0, Ordering::Relaxed);
        self.flags.insert(RecordFlags::RESTORED);
    }

    /// Sets `f`; dropped reads or locations make a shadow record
    /// `SHADOW_INCOMPLETE`, and the first time that flag turns on every
    /// read made so far fails closed.
    pub(crate) fn set_flag(&mut self, f: RecordFlags) {
        let mut f = f.0;
        // Dropped reads or locations: shadow's promises do not hold.
        if self.shadow.is_some()
            && f & (RecordFlags::TRUNCATED.0 | RecordFlags::LOC_SPACE_EXHAUSTED.0) != 0
        {
            f |= RecordFlags::SHADOW_INCOMPLETE.0;
        }
        debug_assert!(f & RecordFlags::RESTORED.0 == 0, "RESTORED is set with its cause");
        let was = self.flags.get();
        self.flags.set(RecordFlags(was.0 | f));
        if f & RecordFlags::SHADOW_INCOMPLETE.0 != 0
            && !was.contains(RecordFlags::SHADOW_INCOMPLETE)
        {
            self.shadow_failed_now();
        }
    }

    /// The preprocessing record's scope ([`crate::PpOptions::pp_record_scope`],
    /// spec/pp.md "Preprocessing record", WP-3729).
    #[inline]
    pub fn scope(&self) -> PpRecordScope {
        self.scope
    }

    #[inline]
    pub(crate) fn is_full(&self) -> bool {
        self.scope.is_full()
    }

    /// A definition made by a directive (or the predefines).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn define(
        &mut self,
        def: &Arc<MacroDef>,
        old: Option<&Arc<MacroDef>>,
        source: DefSource,
        hash: Loc,
        end: Loc,
        base_prov: Provenance,
        enclosing_cond: u32,
        interner: &Interner,
    ) {
        debug_assert!(self.is_full(), "define called on a Structure record");
        if !self.is_full() {
            return;
        }
        let provenance =
            source.direct_provenance() | base_prov | self.cond_prov_of_raw(enclosing_cond);
        let cur_sp = self.cur_scope_prov();
        let direct_sp = match source {
            DefSource::Predefined => ScopedProv::from_always(Provenance::PREDEFINE),
            DefSource::CommandLine => ScopedProv::from_always(Provenance::CMDLINE),
            DefSource::ForcedInclude if cur_sp.cmdline == SCOPE_NONE => {
                ScopedProv::from_always(Provenance::CMDLINE)
            }
            _ => ScopedProv::EMPTY,
        };
        let scoped = direct_sp.merge(cur_sp, self.active_scopes());
        debug_assert_eq!(scoped.as_provenance(), provenance);
        self.clear_undef_prov(def.name);
        self.clear_skipped_macro_prov(interner.as_str(def.name));
        let d = self.push_def(def, source, provenance, hash, end);
        self.set_def_scoped(d, scoped);
        if let Some(o) = old {
            let o = self.lookup(o);
            self.defs[o.index()].ended = DefEnd::Replaced(d);
        }
    }

    fn push_def(
        &mut self,
        def: &Arc<MacroDef>,
        source: DefSource,
        provenance: Provenance,
        hash: Loc,
        end: Loc,
    ) -> DefIx {
        let d = DefIx(u32::try_from(self.defs.len()).unwrap_or(u32::MAX));
        let params = u32::try_from(self.params.len()).unwrap_or(u32::MAX);
        let n = def.params.len();
        if self.pending_params.len() == n {
            self.params.append(&mut self.pending_params);
        } else {
            self.pending_params.clear();
            self.params.extend(std::iter::repeat_n(Loc::INVALID, n));
        }
        self.defs.push(Definition {
            def: Arc::clone(def),
            source,
            provenance,
            hash,
            end,
            ended: DefEnd::Live,
            params,
        });
        self.by_ptr.insert(ptr(def), d);
        d
    }

    /// The index of `def`, registering a definition the record did not see
    /// made (a builtin, or one restored or imported).
    pub(crate) fn lookup(&mut self, def: &Arc<MacroDef>) -> DefIx {
        debug_assert!(self.is_full(), "lookup called on a Structure record");
        if let Some(&d) = self.by_ptr.get(&ptr(def)) {
            return d;
        }
        let source = if def.builtin.is_some() {
            DefSource::Builtin
        } else {
            self.set_restored(RestoredWhy::UNSEEN_DEFINITION);
            DefSource::Restored
        };
        self.pending_params.clear();
        self.push_def(def, source, Provenance::EMPTY, Loc::INVALID, Loc::INVALID)
    }

    /// Is `def` recorded?
    pub(crate) fn knows(&self, def: &Arc<MacroDef>) -> bool {
        self.by_ptr.contains_key(&ptr(def))
    }

    /// An `#undef` (or `-U`) of `name`; `old` the definition it removes.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn undef(
        &mut self,
        name: Symbol,
        hash: Loc,
        name_loc: Loc,
        source: DefSource,
        old: Option<&Arc<MacroDef>>,
        base_prov: Provenance,
        enclosing_cond: u32,
        interner: &Interner,
    ) {
        debug_assert!(self.is_full(), "undef called on a Structure record");
        if !self.is_full() {
            return;
        }
        let provenance =
            source.direct_provenance() | base_prov | self.cond_prov_of_raw(enclosing_cond);
        let cur_sp = self.cur_scope_prov();
        let direct_sp = match source {
            DefSource::Predefined => ScopedProv::from_always(Provenance::PREDEFINE),
            DefSource::CommandLine => ScopedProv::from_always(Provenance::CMDLINE),
            DefSource::ForcedInclude if cur_sp.cmdline == SCOPE_NONE => {
                ScopedProv::from_always(Provenance::CMDLINE)
            }
            _ => ScopedProv::EMPTY,
        };
        let scoped = direct_sp.merge(cur_sp, self.active_scopes());
        debug_assert_eq!(scoped.as_provenance(), provenance);
        let name_str = interner.as_str(name);
        if !source.is_file() || provenance.is_empty() {
            // Command-line `-U`, forced-include `#undef`, or unconditional
            // file `#undef`: sets/clears `undef_prov` and clears any prior
            // skipped-directive provenance.
            self.set_undef_prov_scoped(name, provenance, scoped);
            self.clear_skipped_macro_prov(name_str);
        } else if old.is_some() {
            // Conditional (or conditionally-included) file `#undef` of a
            // currently defined macro: undefining it depended on `provenance`.
            let prev_skipped = self.skipped_macro_prov_of(name_str);
            let prev_skipped_sp = self.skipped_scoped_of(name_str);
            let merged_sp = scoped.merge(prev_skipped_sp, self.active_scopes());
            self.set_undef_prov_scoped(name, provenance | prev_skipped, merged_sp);
            self.clear_skipped_macro_prov(name_str);
        } else if !self.skipped_macro_prov_of(name_str).is_empty() {
            // LOW-3: Conditional file `#undef` of an already-undefined macro is
            // a no-op on macro state (consistent with skipped `#undef` of an
            // already-undefined macro). Leave any prior `undef_prov` intact,
            // and if prior skipped-directive provenance exists, OR `provenance`
            // into it since whether this `#undef` ran depends on `provenance`.
            self.or_skipped_macro_prov_scoped(name_str, provenance, scoped);
        }
        let ended = old.map(|o| {
            let o = self.lookup(o);
            self.defs[o.index()].ended = DefEnd::Undef(hash);
            o
        });
        self.undefs.push(Undef { hash, name_loc, name, source, provenance, ended });
    }

    /// `pop_macro` at `at` (its event's `at`) made `restored` current,
    /// replacing `current`. Restores the undefined and skipped-directive
    /// provenance captured at the matching `push_macro`, OR'd with any
    /// enclosing conditional / base-file provenance at the `pop_macro` site
    /// (MED-2, HIGH-B, WP-3963).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pop(
        &mut self,
        at: Loc,
        name: Symbol,
        restored: Option<&Arc<MacroDef>>,
        current: Option<&Arc<MacroDef>>,
        base_prov: Provenance,
        enclosing_cond: u32,
        interner: &Interner,
    ) {
        debug_assert!(self.is_full(), "pop called on a Structure record");
        if !self.is_full() {
            return;
        }
        let (saved_undef, saved_skipped, saved_undef_sp, saved_skipped_sp) =
            self.pop_macro_prov(name);
        let pop_ctx = base_prov | self.cond_prov_of_raw(enclosing_cond);
        let cur_sp = self.cur_scope_prov();
        debug_assert_eq!(cur_sp.as_provenance(), pop_ctx);
        let name_str = interner.as_str(name);
        if let Some(c) = current {
            let c = self.lookup(c);
            self.defs[c.index()].ended = DefEnd::Popped(at);
        }
        if let Some(r) = restored {
            let r = self.lookup(r);
            self.defs[r.index()].ended = DefEnd::Live;
            self.clear_undef_prov(name);
            let new_skipped_sp = saved_skipped_sp.merge(cur_sp, self.active_scopes());
            self.set_skipped_macro_prov_scoped(name_str, saved_skipped | pop_ctx, new_skipped_sp);
        } else {
            let new_undef_sp = saved_undef_sp.merge(cur_sp, self.active_scopes());
            self.set_undef_prov_scoped(name, saved_undef | pop_ctx, new_undef_sp);
            self.set_skipped_macro_prov_scoped(name_str, saved_skipped, saved_skipped_sp);
        }
    }

    /// Enters an expansion; returns its index (`NONE` once full).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn expansion(
        &mut self,
        def: &Arc<MacroDef>,
        name: Loc,
        end: Loc,
        parent: u32,
        flags: ExpFlags,
    ) -> u32 {
        debug_assert!(self.is_full(), "expansion called on a Structure record");
        if !self.is_full() {
            return NONE;
        }
        let Ok(e) = u32::try_from(self.exps.len()) else { return NONE };
        if e >= IX_MASK {
            self.set_flag(RecordFlags::TRUNCATED);
            return NONE;
        }
        let d = self.lookup(def);
        let parent = if parent == NONE { IX_MASK } else { parent & IX_MASK };
        self.written.reset();
        self.exps.push(Expansion {
            def: d,
            name,
            end,
            entry: Loc::INVALID,
            parent: parent | (u32::from(flags.0) << 28),
            args: u32::try_from(self.args.len()).unwrap_or(u32::MAX),
        });
        e
    }

    /// One argument of the expansion entered last: its token locations and
    /// the end of the last (or the `,`/`)` for an empty one).
    pub(crate) fn arg(&mut self, toks: impl Iterator<Item = Loc>, hi: Loc) {
        debug_assert!(self.is_full(), "arg called on a Structure record");
        if !self.is_full() {
            return;
        }
        let tok_start = u32::try_from(self.arg_toks.len()).unwrap_or(u32::MAX);
        self.arg_toks.extend(toks);
        let row = self.args.len();
        self.args.push(ArgRow { tok_start, hi });
        if let Some(ix) = self.arg_pos.get_mut() {
            let slice = &self.arg_toks[tok_start as usize..];
            ix.push_row(row, slice);
        }
    }

    /// A Macro entry with base `base` was made for expansion `e`.
    pub(crate) fn entry(&mut self, base: Loc, kind: EntryKind, e: u32) {
        debug_assert!(self.is_full(), "entry called on a Structure record");
        if !self.is_full() {
            return;
        }
        let ix = if e == NONE { IX_MASK } else { e & IX_MASK };
        if matches!(kind, EntryKind::Body | EntryKind::Single | EntryKind::Builtin)
            && let Some(x) = self.exps.get_mut(e as usize)
        {
            x.entry = base;
        }
        debug_assert!(self.entries.last().is_none_or(|&(b, _)| b < base));
        self.entries.push((base, ((kind as u32) << 28) | ix));
    }

    // ---- reading ----

    /// Every definition made while recording, in order.
    pub fn defs(&self) -> &[Definition] {
        &self.defs
    }

    /// Definition `d`.
    pub fn def(&self, d: DefIx) -> &Definition {
        &self.defs[d.index()]
    }

    /// The index of a definition, if recorded (for example the one
    /// [`crate::MacroTable::get`] returns now).
    pub fn def_of(&self, def: &MacroDef) -> Option<DefIx> {
        self.by_ptr.get(&(std::ptr::from_ref(def) as usize)).copied()
    }

    /// Every expansion, in preprocessing order.
    pub fn exps(&self) -> &[Expansion] {
        &self.exps
    }

    /// Expansion `e`.
    pub fn exp(&self, e: ExpIx) -> &Expansion {
        &self.exps[e.index()]
    }

    /// The expansion whose result (or pre-expanded argument) held `e`'s
    /// name.
    pub fn parent(&self, e: ExpIx) -> Option<ExpIx> {
        let p = self.exps.get(e.index())?.parent & IX_MASK;
        (p != IX_MASK).then_some(ExpIx(p))
    }

    /// `e`'s flags.
    pub fn flags(&self, e: ExpIx) -> ExpFlags {
        self.exps.get(e.index()).map_or(ExpFlags::empty(), |x| ExpFlags((x.parent >> 28) as u8))
    }

    /// `e`'s arguments, as collected.
    pub fn args(&self, e: ExpIx) -> impl ExactSizeIterator<Item = Arg<'_>> + '_ {
        let range = match self.exps.get(e.index()) {
            Some(x) => {
                let lo = x.args as usize;
                let hi = self.exps.get(e.index() + 1).map_or(self.args.len(), |n| n.args as usize);
                lo..hi
            }
            None => 0..0,
        };
        range.map(move |i| self.arg_at(i))
    }

    fn arg_at(&self, i: usize) -> Arg<'_> {
        let r = self.args[i];
        let end = self.args.get(i + 1).map_or(self.arg_toks.len(), |n| n.tok_start as usize);
        let toks = &self.arg_toks[r.tok_start as usize..end];
        let lo = toks.first().copied().unwrap_or(r.hi);
        Arg { span: Span::new(lo, r.hi), toks }
    }

    /// The locations of `d`'s parameter names.
    pub fn param_locs(&self, d: DefIx) -> &[Loc] {
        let Some(x) = self.defs.get(d.index()) else { return &[] };
        let lo = x.params as usize;
        &self.params[lo..lo + x.def.params.len()]
    }

    /// The uses of parameter `p` in `d`'s replacement list.
    pub fn param_uses(&self, d: DefIx, p: usize) -> Vec<Use> {
        let Some(x) = self.defs.get(d.index()) else { return Vec::new() };
        crate::expand::param_uses(&x.def, self.va_opt)
            .into_iter()
            .filter(|&(q, _)| q as usize == p)
            .map(|(_, u)| u)
            .collect()
    }

    /// The expansions of `d`, in order (a scan).
    pub fn expansions_of(&self, d: DefIx) -> impl Iterator<Item = ExpIx> + '_ {
        self.exps.iter().enumerate().filter(move |(_, x)| x.def == d).map(|(i, _)| ExpIx(i as u32))
    }

    /// Every `#undef` and `-U`, in order.
    pub fn undefs(&self) -> &[Undef] {
        &self.undefs
    }

    /// Every conditional directive, in the order met (live and dead).
    pub fn conds(&self) -> &[Conditional] {
        &self.conds
    }

    /// Conditional directive `c`.
    pub fn cond(&self, c: CondIx) -> &Conditional {
        &self.conds[c.index()]
    }

    /// The group `c` controls: from the end of its line to the `#` of the
    /// next directive of its conditional, or, when there is none yet, to
    /// the end of the inclusion holding it (unterminated). `None` for an
    /// `#endif` and a stray directive (no opener).
    pub fn group(&self, sm: &SourceManager, c: CondIx) -> Option<Span> {
        let x = &self.conds[c.index()];
        if x.kind() == CondKind::Endif || x.opener().is_none() {
            return None;
        }
        let hi = if let Some(n) = x.next() {
            self.conds[n.index()].hash
        } else {
            let (f, off) = sm.offset_of(x.end)?;
            let len = u32::try_from(sm.text(f).len()).ok()?;
            x.end.with_offset(len.checked_sub(off)?)
        };
        Some(Span::new(x.end, hi))
    }

    /// The conditional directives whose `#` lies in the file range `span`
    /// (a scan).
    pub fn conds_in(&self, span: Span) -> impl Iterator<Item = CondIx> + '_ {
        self.conds
            .iter()
            .enumerate()
            .filter(move |(_, x)| span.lo <= x.hash && x.hash < span.hi)
            .map(|(i, _)| CondIx(i as u32))
    }

    /// Scope neutrality of a single skipped conditional arm (spec/pp.md
    /// "Preprocessing record", WP-5217).
    ///
    /// Returns `Some(...)` for every skipped arm (`NotTaken`, `NotEvaluated`,
    /// or a non-`#endif` `Dead` directive with an opener), and `None` for
    /// live (`Taken`), `#endif`, or stray rows.
    pub fn cond_scope_neutrality(&self, c: CondIx) -> Option<ScopeNeutrality> {
        let x = self.conds.get(c.index())?;
        if !x.is_skipped_arm() {
            return None;
        }
        match self.cond_scope_non_neutral.binary_search_by_key(&c.0, |&(i, _)| i) {
            Ok(pos) => Some(self.cond_scope_non_neutral[pos].1),
            Err(_) => Some(ScopeNeutrality::Neutral),
        }
    }

    /// Scope neutrality across every unread arm of the conditional chain
    /// containing `c` (spec/pp.md "Preprocessing record", WP-5217).
    ///
    /// Returns [`ScopeNeutrality::Neutral`] when every unread arm of the chain
    /// is proven neutral, or the first non-neutral arm's neutrality
    /// ([`ScopeNeutrality::ChangesScope`] or [`ScopeNeutrality::Unknown`]).
    /// Returns [`ScopeNeutrality::Unknown`] for a stray directive with no
    /// opener or an unterminated chain.
    pub fn chain_scope_neutrality(&self, c: CondIx) -> ScopeNeutrality {
        let Some(opener) = self.conds.get(c.index()).and_then(Conditional::opener) else {
            return ScopeNeutrality::Unknown;
        };
        self.first_non_neutral_arm(opener).map_or(ScopeNeutrality::Neutral, |(_, n)| n)
    }

    /// Like [`Self::chain_scope_neutrality`], also returning the [`CondIx`] of
    /// the first non-neutral unread arm in the chain (`None` when every unread
    /// arm is [`ScopeNeutrality::Neutral`] and the chain is terminated).
    pub fn first_non_neutral_arm(&self, c: CondIx) -> Option<(CondIx, ScopeNeutrality)> {
        let opener = self.conds.get(c.index())?.opener()?;
        let mut cur = Some(opener);
        while let Some(arm) = cur {
            let row = &self.conds[arm.index()];
            if row.is_skipped_arm() {
                let n = self.cond_scope_neutrality(arm).unwrap_or(ScopeNeutrality::Unknown);
                if n != ScopeNeutrality::Neutral {
                    return Some((arm, n));
                }
            }
            cur = row.next();
        }
        if self.conds[opener.index()].is_unterminated() {
            return Some((opener, ScopeNeutrality::Unknown));
        }
        None
    }

    /// Live macro expansions (and live mentions of skipped scope-macro
    /// definitions) whose expansion can change enclosing namespace or
    /// linkage-specification scope across macro configurations (WP-5217).
    pub fn scope_macro_hazards(&self) -> &[ScopeMacroHazard] {
        &self.scope_macro_hazards
    }

    /// First [`ScopeMacroHazard`] whose `use_loc` lies in `[span.lo, span.hi)`
    /// (`O(log n)` via cached sorted index; `O(1)` when no hazards were
    /// recorded; WP-5217).
    pub fn first_scope_macro_hazard_in(&self, span: Span) -> Option<ScopeMacroHazard> {
        if self.scope_macro_hazards.is_empty() || span.lo >= span.hi {
            return None;
        }
        let ix = self.scope_hazard_index.get(self.scope_macro_hazards.len(), || {
            let mut v = self.scope_macro_hazards.clone();
            v.sort_unstable();
            v
        });
        let pos = ix.partition_point(|h| h.use_loc < span.lo);
        ix.get(pos).copied().filter(|h| h.use_loc < span.hi)
    }

    /// Every entered inclusion (`IncOutcome::Entered { base }`) whose
    /// directive's expansion location lies in `[span.lo, span.hi)`, returning
    /// `(inc_loc, file, child_base)` in ascending `inc_loc` order (`O(log n + k)`
    /// via cached sorted index; WP-5217).
    pub fn entered_inclusions_in(
        &self,
        sm: &SourceManager,
        span: Span,
    ) -> Vec<(Loc, FileId, Loc)> {
        if self.incs.is_empty() || span.lo >= span.hi {
            return Vec::new();
        }
        let ix = self.entered_inc_index.get(self.incs.len(), || {
            let mut v: Vec<(Loc, u32)> = self
                .incs
                .iter()
                .enumerate()
                .filter_map(|(i, inc)| {
                    if !matches!(inc.outcome, IncOutcome::Entered { .. }) || inc.file.is_none() {
                        return None;
                    }
                    let loc = sm.expansion_loc(inc.hash);
                    loc.is_file().then_some((loc, i as u32))
                })
                .collect();
            v.sort_unstable();
            v
        });
        let lo = ix.partition_point(|&(loc, _)| loc < span.lo);
        let hi = ix.partition_point(|&(loc, _)| loc < span.hi);
        let mut out = Vec::new();
        for &(loc, idx) in &ix[lo..hi] {
            let inc = &self.incs[idx as usize];
            if let (Some(file), IncOutcome::Entered { base }) = (inc.file, inc.outcome) {
                out.push((loc, file, base));
            }
        }
        out
    }

    /// Prior main files replaced by
    /// [`crate::Preprocessor::enter_next_main_file`] (e.g. a snapshot-restored
    /// prefix file; WP-5217).
    pub fn prefix_main_files(&self) -> &[FileId] {
        &self.prefix_main_files
    }

    /// The primary source file of this record, if one was entered.
    pub fn main_file(&self) -> Option<FileId> {
        self.main_file
    }

    /// Every inclusion directive, in the order met.
    pub fn incs(&self) -> &[Inclusion] {
        &self.incs
    }

    /// Inclusion directive `i`.
    pub fn inc(&self, i: IncIx) -> &Inclusion {
        &self.incs[i.index()]
    }

    /// Records an inclusion directive met inside a skipped conditional group
    /// (WP-3728, WP-3865, WP-5183).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_skipped_inc(
        &mut self,
        kind: IncKind,
        hash: Loc,
        end: Loc,
        operand: Span,
        written: String,
        operand_kind: SkippedIncOperandKind,
        guarded_by_has_include: bool,
        resolution: SkippedIncResolution,
        cond: u32,
        parent: u32,
    ) {
        let Ok(i) = u32::try_from(self.skipped_inclusions.len()) else { return };
        if i >= IX_MASK {
            self.set_flag(RecordFlags::TRUNCATED);
            return;
        }
        self.skipped_inclusions.push(SkippedInclusion {
            hash,
            end,
            operand,
            written: written.into_boxed_str(),
            kind,
            operand_kind,
            guarded_by_has_include,
            resolution,
            cond,
            parent,
        });
    }

    /// Every inclusion directive (`#include`, `#include_next`, `#import`,
    /// `#embed`) met inside a skipped conditional group, in the order met
    /// (spec/pp.md "Preprocessing record", WP-3728).
    pub fn skipped_inclusions(&self) -> &[SkippedInclusion] {
        &self.skipped_inclusions
    }

    /// Skipped inclusion directive `i`.
    pub fn skipped_inclusion(&self, i: SkippedIncIx) -> &SkippedInclusion {
        &self.skipped_inclusions[i.index()]
    }

    /// The skipped inclusion directives whose `#` lies in the file range
    /// `span` (a scan).
    pub fn skipped_inclusions_in(&self, span: Span) -> impl Iterator<Item = SkippedIncIx> + '_ {
        self.skipped_inclusions
            .iter()
            .enumerate()
            .filter(move |(_, x)| span.lo <= x.hash && x.hash < span.hi)
            .map(|(i, _)| SkippedIncIx(i as u32))
    }

    /// Transitive provenance of skipped inclusion `i` (its enclosing skipped
    /// conditional's provenance; [`Provenance::EMPTY`] in
    /// [`PpRecordScope::Structure`] scope).
    pub fn skipped_inclusion_provenance(&self, i: SkippedIncIx) -> Provenance {
        self.skipped_inclusions
            .get(i.index())
            .and_then(SkippedInclusion::cond)
            .map_or(Provenance::EMPTY, |c| self.cond_provenance(c))
    }

    /// Records a `#define` or `#undef` directive met inside a skipped
    /// conditional group (WP-3970), and records skipped-directive provenance
    /// when the enclosing skipped conditional carries non-empty provenance
    /// (HIGH-1, WP-3963: always for skipped `#define`, and for skipped `#undef`
    /// when the macro is currently defined).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_skipped_macro(
        &mut self,
        kind: SkippedMacroKind,
        hash: Loc,
        end: Loc,
        name_span: Span,
        name: Option<String>,
        function_like: bool,
        cond: u32,
        parent: u32,
        base_prov: Provenance,
        is_defined: bool,
    ) {
        debug_assert!(self.is_full(), "push_skipped_macro called on a Structure record");
        if !self.is_full() {
            return;
        }
        if let Some(name_str) = name.as_deref()
            && (kind == SkippedMacroKind::Define || is_defined)
        {
            let prov = base_prov | self.cond_prov_of_raw(cond);
            let cur_sp = self.cur_scope_prov();
            debug_assert_eq!(cur_sp.as_provenance(), prov);
            if !prov.is_empty() {
                self.or_skipped_macro_prov_scoped(name_str, prov, cur_sp);
            }
        }
        let Ok(i) = u32::try_from(self.skipped_macros.len()) else { return };
        if i >= IX_MASK {
            self.set_flag(RecordFlags::TRUNCATED);
            return;
        }
        self.skipped_macros.push(SkippedMacro {
            hash,
            end,
            name_span,
            name: name.map(String::into_boxed_str),
            kind,
            function_like,
            cond,
            parent,
        });
    }

    /// Every `#define` and `#undef` directive met inside a skipped conditional
    /// group, in the order met (spec/pp.md "Preprocessing record", WP-3970).
    /// Always empty in [`PpRecordScope::Structure`] scope.
    pub fn skipped_macros(&self) -> &[SkippedMacro] {
        &self.skipped_macros
    }

    /// Skipped `#define` or `#undef` directive `i`.
    pub fn skipped_macro(&self, i: SkippedMacroIx) -> &SkippedMacro {
        &self.skipped_macros[i.index()]
    }

    /// The skipped `#define` and `#undef` directives whose `#` lies in the
    /// file range `span` (a scan).
    pub fn skipped_macros_in(&self, span: Span) -> impl Iterator<Item = SkippedMacroIx> + '_ {
        self.skipped_macros
            .iter()
            .enumerate()
            .filter(move |(_, x)| span.lo <= x.hash && x.hash < span.hi)
            .map(|(i, _)| SkippedMacroIx(i as u32))
    }

    /// Transitive provenance of skipped macro directive `i` (its enclosing
    /// skipped conditional's provenance; [`Provenance::EMPTY`] in
    /// [`PpRecordScope::Structure`] scope).
    pub fn skipped_macro_provenance(&self, i: SkippedMacroIx) -> Provenance {
        self.skipped_macros
            .get(i.index())
            .and_then(SkippedMacro::cond)
            .map_or(Provenance::EMPTY, |c| self.cond_provenance(c))
    }

    /// An `Embedded` row's resource: the path it was read from as the
    /// resolver spelled it (`None` for every other row, and for an
    /// `#embed` replayed from a module file, which logs the bytes alone).
    pub fn resource(&self, i: IncIx) -> Option<&str> {
        let at = self.resources.binary_search_by_key(&i.0, |r| r.0).ok()?;
        Some(&self.resources[at].1)
    }

    /// Row `i`'s resource ([`Self::resource`]).
    pub(crate) fn set_resource(&mut self, i: u32, path: &str) {
        if (i as usize) < self.incs.len() && self.resources.last().is_none_or(|r| r.0 < i) {
            self.resources.push((i, path.into()));
        }
    }

    /// The `#` of `#pragma once` or the `_Pragma` token of `_Pragma("once")`
    /// that took effect, in order. For a macro-produced `_Pragma("once")`, this
    /// is the `_Pragma` token's macro location (matching [`StackEvent::at`]),
    /// preserving both [`SourceManager::spelling_loc`] and
    /// [`SourceManager::expansion_loc`] (and [`Self::origin`] in `Full` scope).
    pub fn onces(&self) -> &[Loc] {
        &self.onces
    }

    /// Records a live `#line` directive or GNU line marker (WP-3893); returns
    /// its index (`NONE` once full).
    pub(crate) fn push_line_directive(&mut self, hash: Loc, end: Loc) -> u32 {
        let Ok(ix) = u32::try_from(self.line_directives.len()) else { return NONE };
        if ix >= IX_MASK {
            self.set_flag(RecordFlags::TRUNCATED);
            return NONE;
        }
        self.line_directives.push(LineDirective { hash, end });
        ix
    }

    /// Every live `#line` directive and GNU line marker, in source order
    /// (never rows inside skipped conditional groups; spec/pp.md
    /// "Preprocessing record", WP-3893). Use [`Self::inclusion_of`] on
    /// [`LineDirective::hash`] for the inclusion instance, and
    /// [`Self::reads`] with [`ReadOwner::Line`] for macro expansions entered
    /// while its operands were lexed.
    pub fn line_directives(&self) -> &[LineDirective] {
        &self.line_directives
    }

    /// The include context of `loc`: the entered inclusion whose range
    /// holds it. A macro location is resolved through its expansion
    /// location (the file position of the outermost invocation). After
    /// resolving the source location, the record lookup is logarithmic
    /// in the number of entered inclusions and indexed image files.
    pub fn inclusion_of(&self, sm: &SourceManager, loc: Loc) -> IncContext {
        let l = sm.expansion_loc(loc);
        let Some((f, off)) = sm.offset_of(l) else { return IncContext::Unknown };
        let base = Loc::from_raw(l.to_raw() - off);
        let at = self.inc_bases.partition_point(|&(b, _)| b < base);
        if let Some(&(b, i)) = self.inc_bases.get(at)
            && b == base
        {
            return IncContext::Inclusion(IncIx(i));
        }
        if self.main_file == Some(f) && sm.loc(f, 0) == base {
            IncContext::Main
        } else if sm.is_virtual(f) && sm.file_name(f) == "<built-in>" {
            IncContext::Builtin
        } else if let Some(image) = self.image_of_file(f) {
            IncContext::Imported { image }
        } else {
            IncContext::Unknown
        }
    }

    /// The imports whose unit was built from a declaration image, in
    /// order (spec/pp.md "Preprocessing record", stage 4).
    pub fn images(&self) -> &[ImageUnit] {
        &self.images
    }

    /// The image (the last one, if several share the buffer) whose file
    /// table holds `f`.
    fn image_of_file(&self, f: FileId) -> Option<u32> {
        u32::try_from(*self.image_by_file.get(&f)?).ok()
    }

    /// The include chain of instance `i`: `i`, its parent, and so on out
    /// to the main file (or the predefines). Its cross-TU key is the
    /// sequence of the rows' keys (spec/pp.md).
    pub fn context(&self, i: IncIx) -> impl Iterator<Item = IncIx> + '_ {
        // Parents come before their children, so the walk ends.
        std::iter::successors(Some(i), move |p| self.incs[p.index()].parent())
    }

    /// The instances of `file`, in order (a scan).
    pub fn instances_of(&self, file: FileId) -> impl Iterator<Item = IncIx> + '_ {
        (0..self.incs.len() as u32)
            .filter(move |&i| self.incs[i as usize].file == Some(file) && self.has_instance(i))
            .map(IncIx)
    }

    /// What the record does not cover (empty: complete).
    pub fn gaps(&self) -> RecordFlags {
        self.flags.get()
    }

    /// Why the record is [`RecordFlags::RESTORED`]: every cause met so
    /// far, empty exactly when it is not.
    pub fn restored_why(&self) -> RestoredWhy {
        self.why()
    }

    /// The record covers the whole translation unit.
    pub fn is_complete(&self) -> bool {
        self.flags.get().is_empty()
    }

    /// The bytes the record holds: its tables, and the definitions only it
    /// keeps alive.
    pub fn bytes(&self) -> usize {
        use std::mem::size_of;
        let mut n = self.defs.capacity() * size_of::<Definition>()
            + self.exps.capacity() * size_of::<Expansion>()
            + self.args.capacity() * size_of::<ArgRow>()
            + (self.arg_toks.capacity() + self.params.capacity()) * size_of::<Loc>()
            + self.entries.capacity() * size_of::<(Loc, u32)>()
            + self.undefs.capacity() * size_of::<Undef>()
            + self.by_ptr.capacity() * (size_of::<(usize, DefIx)>() + 1)
            + self.conds.capacity() * size_of::<Conditional>()
            + self.cond_scope_non_neutral.capacity() * size_of::<(u32, ScopeNeutrality)>()
            + self.cond_scope_macros.capacity() * size_of::<CondScopeMacro>()
            + self.cond_scope_macros.iter().map(|m| m.name.len()).sum::<usize>()
            + self.scope_macro_hazards.capacity() * size_of::<ScopeMacroHazard>()
            + self.prefix_main_files.capacity() * size_of::<FileId>()
            + self.scope_macro_index.bytes()
            + self.scope_hazard_index.built().map_or(0, |v| v.capacity() * size_of::<ScopeMacroHazard>())
            + self.entered_inc_index.built().map_or(0, |v| v.capacity() * size_of::<(Loc, u32)>())
            + self.incs.capacity() * size_of::<Inclusion>()
            + self.incs.iter().map(|x| x.written.len()).sum::<usize>()
            + self.skipped_inclusions.capacity() * size_of::<SkippedInclusion>()
            + self.skipped_inclusions.iter().map(|x| x.written.len()).sum::<usize>()
            + self.skipped_macros.capacity() * size_of::<SkippedMacro>()
            + self
                .skipped_macros
                .iter()
                .map(|x| x.name.as_deref().map_or(0, str::len))
                .sum::<usize>()
            + self.line_directives.capacity() * size_of::<LineDirective>()
            + self
                .resources
                .iter()
                .map(|r| size_of::<(u32, Box<str>)>() + r.1.len())
                .sum::<usize>()
            + self.aliases.capacity() * size_of::<(Arc<MacroDef>, DefIx)>()
            + self
                .images
                .iter()
                .map(|m| {
                    size_of::<ImageUnit>() + m.module.len() + m.files.len() * size_of::<FileId>()
                })
                .sum::<usize>()
            + self.image_by_file.len() * size_of::<(FileId, usize)>()
            + self.inc_bases.capacity() * size_of::<(Loc, u32)>()
            + self.onces.capacity() * size_of::<Loc>()
            + self.s3.bytes()
            + self.fates.bytes()
            + self.counter_at.capacity() * size_of::<Loc>()
            + self.dir_bytes.capacity() * size_of::<(Loc, Loc)>()
            + self.written.built().map_or(0, written::NameIndex::bytes)
            + self.arg_pos.get().map_or(0, ArgPosIndex::bytes)
            + self.shadow.as_deref().map_or(0, |s| {
                size_of::<RecShadow>() + s.rows.capacity() + s.exp_div.capacity() * 8
            });
        for d in &self.defs {
            if Arc::strong_count(&d.def) == 1 {
                let m = &d.def;
                n += size_of::<MacroDef>()
                    + m.body.len() * size_of::<crate::tok::PpTok>()
                    + m.rel.len() * size_of::<(u32, u32)>()
                    + m.params.len() * size_of::<Symbol>();
            }
        }
        n
    }

    /// The entry row of the Macro entry based at `base`.
    fn row(&self, base: Loc) -> Option<(EntryKind, Option<ExpIx>)> {
        let i = self.entries.binary_search_by_key(&base, |&(b, _)| b).ok()?;
        let v = self.entries[i].1;
        let e = v & IX_MASK;
        Some((EntryKind::from_bits(v >> 28), (e != IX_MASK).then_some(ExpIx(e))))
    }

    /// The index of the body token of `e`'s definition at `loc` in its
    /// replacement-list entry.
    fn body_tok(&self, e: ExpIx, loc: Loc) -> Option<u32> {
        let x = &self.exps[e.index()];
        let off = loc.to_raw().checked_sub(x.entry.to_raw())?;
        let rel = &self.defs[x.def.index()].def.rel;
        let i = rel.partition_point(|&(lo, _)| lo <= off).checked_sub(1)?;
        (off < rel[i].1.max(rel[i].0 + 1)).then(|| u32::try_from(i).unwrap_or(u32::MAX))
    }

    /// The body tokens of `e`'s definition that a made token's `from`
    /// covers, if it lies in `e`'s replacement-list entry. A paste's range
    /// ends at the start of its last operand, a stringization's at the end
    /// of its operand (`expand.rs` `paste`, `stringify`).
    fn body_range(
        &self,
        sm: &SourceManager,
        e: ExpIx,
        kind: MadeKind,
        span: Span,
    ) -> Option<(u32, u32)> {
        let x = &self.exps[e.index()];
        if !x.entry.is_valid() || sm.entry_bounds(span.lo)?.0 != x.entry {
            return None;
        }
        let lo = self.body_tok(e, span.lo)?;
        let rel = &self.defs[x.def.index()].def.rel;
        let off = span.hi.to_raw().checked_sub(x.entry.to_raw())?;
        let hi = match kind {
            MadeKind::Paste => rel.partition_point(|&(l, _)| l <= off),
            _ => rel.partition_point(|&(l, _)| l < off),
        };
        let hi = u32::try_from(hi.checked_sub(1)?).ok()?;
        Some((lo, hi.max(lo)))
    }

    /// Where the token at `loc` came from. O(log n).
    pub fn origin(&self, sm: &SourceManager, loc: Loc) -> Origin {
        match self.origin_seen::<true>(sm, loc) {
            Origin::Unknown if !self.images.is_empty() => {
                let at = sm.expansion_loc(loc);
                match sm.offset_of(at).and_then(|(f, _)| self.image_of_file(f)) {
                    Some(image) => Origin::Imported { image },
                    None => Origin::Unknown,
                }
            }
            o => o,
        }
    }

    /// Finds the source spelling of `loc` for a preprocessing client.
    /// Follows each argument substitution to its input, preserving the exact
    /// byte offset for spellings in source files and macro replacement lists.
    /// `Body` and `Made` require a definition seen in a source file.
    /// A recorded file buffer must match the disk file in path and
    /// content. The source manager verifies a provisional buffer once.
    /// Locations outside the record's source or unknown to `sm` are `Outside`.
    pub fn spelled_in(&self, sm: &SourceManager, loc: Loc) -> SpelledIn {
        let mut at = loc;
        loop {
            match self.origin_seen::<false>(sm, at) {
                // Spelling entries always refer to earlier locations.
                Origin::Arg { from, .. } => at = from,
                Origin::File(file)
                    if matches!(
                        self.inclusion_of(sm, file),
                        IncContext::Main | IncContext::Inclusion(_)
                    ) && self.spelling_has_current_source(sm, file) =>
                {
                    return if at == loc { SpelledIn::File(file) } else { SpelledIn::Arg(file) };
                }
                Origin::Body { exp, .. } => {
                    let def = self.exp(exp).def;
                    let definition = self.def(def);
                    if definition.source.is_file()
                        && self.spelling_has_current_source(sm, definition.hash)
                    {
                        return SpelledIn::Body(def, sm.spelling_loc(at));
                    }
                    return SpelledIn::Outside;
                }
                Origin::Made { exp: Some(exp), kind, .. } => {
                    let def = self.exp(exp).def;
                    let definition = self.def(def);
                    if definition.source.is_file()
                        && self.spelling_has_current_source(sm, definition.hash)
                    {
                        return SpelledIn::Made(def, kind);
                    }
                    return SpelledIn::Outside;
                }
                _ => return SpelledIn::Outside,
            }
        }
    }

    fn spelling_has_current_source(&self, sm: &SourceManager, loc: Loc) -> bool {
        if !sm.file_loc_has_current_text(loc) {
            return false;
        }
        // Capsule replay needs disk evidence even if its text matches a
        // source overlay.
        if sm.offset_of(loc).is_some_and(|(file, _)| sm.file_origin(file) == FileOrigin::Overlay)
            && let IncContext::Inclusion(i) = self.inclusion_of(sm, loc)
        {
            return self.context(i).all(|i| self.inc(i).outcome != IncOutcome::Imported);
        }
        true
    }

    /// Origin from the tables alone. Only the full query needs the
    /// substituted token's index among the original argument tokens.
    fn origin_seen<const ARG_INDEX: bool>(&self, sm: &SourceManager, loc: Loc) -> Origin {
        if !sm.is_macro_loc(loc) {
            return Origin::File(loc);
        }
        let Some(info) = sm.expansion_info(loc) else { return Origin::Unknown };
        match info.kind {
            ExpansionKind::Macro { .. } => {
                let Some((kind, e)) = self.row(info.base) else { return Origin::Unknown };
                match (kind.made(), e) {
                    (Some(kind), e) => {
                        let from = info.expansion;
                        let body = e.and_then(|e| self.body_range(sm, e, kind, from));
                        Origin::Made { exp: e, kind, from, body }
                    }
                    (None, Some(e)) if kind == EntryKind::Single => Origin::Body { exp: e, tok: 0 },
                    (None, Some(e)) => match self.body_tok(e, loc) {
                        Some(tok) => Origin::Body { exp: e, tok },
                        None => Origin::Unknown,
                    },
                    (None, None) => Origin::Unknown,
                }
            }
            ExpansionKind::MacroArg => {
                let param = info.expansion.lo;
                let Some(pi) = sm.expansion_info(param) else { return Origin::Unknown };
                let Some((EntryKind::Body, Some(e))) = self.row(pi.base) else {
                    return Origin::Unknown;
                };
                let Some(use_tok) = self.body_tok(e, param) else { return Origin::Unknown };
                let def = &self.defs[self.exps[e.index()].def.index()].def;
                let Some(arg) = def
                    .body
                    .get(use_tok as usize)
                    .and_then(crate::tok::PpTok::ident)
                    .and_then(|s| def.param_index(s))
                else {
                    return Origin::Unknown;
                };
                let from = sm.immediate_spelling_loc(loc);
                let index = if ARG_INDEX { self.arg_token_index(e, arg, from) } else { None };
                Origin::Arg {
                    exp: e,
                    arg: u32::try_from(arg).unwrap_or(u32::MAX),
                    use_tok,
                    from,
                    index,
                }
            }
            ExpansionKind::Embed => {
                Origin::Made { exp: None, kind: MadeKind::Embed, from: info.expansion, body: None }
            }
        }
    }

    /// Position of `from` in argument `arg` of expansion `e`, if present.
    /// O(log n) after the first miss on a long argument builds `arg_pos`.
    fn arg_token_index(&self, e: ExpIx, arg: usize, from: Loc) -> Option<u32> {
        let x = self.exps.get(e.index())?;
        let lo = x.args as usize;
        let hi = self.exps.get(e.index() + 1).map_or(self.args.len(), |n| n.args as usize);
        let row_ix = lo.checked_add(arg)?;
        if row_ix >= hi {
            return None;
        }
        let toks = self.arg_at(row_ix).toks;
        #[cfg(test)]
        ORIGIN_ARG_WORK.with(|n| n.set(n.get() + 1));
        if let Ok(i) = toks.binary_search(&from) {
            return u32::try_from(i).ok();
        }
        if toks.len() <= SMALL_ARG_SCAN {
            #[cfg(test)]
            ORIGIN_ARG_WORK.with(|n| n.set(n.get() + toks.len()));
            return toks.iter().position(|&t| t == from).and_then(|i| u32::try_from(i).ok());
        }
        let ix = self.arg_pos.get_or_init(|| {
            let mut ix = ArgPosIndex {
                indexed: 0,
                sorted: vec![0u64; self.args.len().div_ceil(64)],
                unsorted: Vec::new(),
            };
            for row in 0..self.args.len() {
                ix.push_row(row, self.arg_at(row).toks);
            }
            ix.unsorted.shrink_to_fit();
            ix
        });
        debug_assert_eq!(ix.indexed, self.args.len());
        if ix.is_sorted(row_ix) {
            return None;
        }
        let r = u32::try_from(row_ix).ok()?;
        ix.find_unsorted(r, from)
    }

    // ---- the dump ----

    /// The dump (spec/pp.md "Preprocessing record", `-fkiln-dump-pp-record`):
    /// one `tok` line per `(location, spelling)` of `tokens` at a macro
    /// location, then one line per entry.
    pub fn dump(
        &self,
        sm: &SourceManager,
        interner: &Interner,
        tokens: &[(Loc, String)],
    ) -> String {
        self.dump_with(sm, interner, tokens, DumpOptions::default())
    }

    /// [`Self::dump`] with `opts`.
    pub fn dump_with(
        &self,
        sm: &SourceManager,
        interner: &Interner,
        tokens: &[(Loc, String)],
        opts: DumpOptions,
    ) -> String {
        let mut d = Dumper::new(self, sm, interner);
        d.opts = opts;
        let mut out = String::new();
        if self.scope.is_full() {
            for (loc, sp) in tokens {
                if sm.is_macro_loc(*loc) {
                    let _ = writeln!(out, "tok {sp} {}", d.origin(*loc));
                }
            }
        }
        d.write(&mut out);
        out
    }
}

/// How [`PpRecord::dump_with`] prints (the default is [`PpRecord::dump`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DumpOptions {
    /// A condition's reads in source order: by the place in the
    /// directive's line each is at (its file location, through every
    /// expansion), entry order among reads at one place. By default they
    /// are in entry order, where an `expanded` read of a builtin
    /// (`__has_include(M)`) follows those of the macros its operand
    /// expanded (`-fkiln-dump-pp-record=source-order`).
    pub reads_in_source_order: bool,
}

/// Keys and formatting for [`PpRecord::dump`].
struct Dumper<'r, 's> {
    opts: DumpOptions,
    r: &'r PpRecord,
    sm: &'s SourceManager,
    interner: &'s Interner,
    /// Each expansion's key.
    exp_keys: Vec<String>,
    /// The source of each `#undef` by its `#`.
    undef_src: FxHashMap<Loc, DefSource>,
    /// Each inclusion's instance number (from 1, in order; 0: not
    /// entered), or for a `-include` line, its ordinal among them.
    inst: Vec<u32>,
    /// The key of each `pop_macro` event by its `at`.
    pop_keys: FxHashMap<Loc, String>,
}

impl<'r, 's> Dumper<'r, 's> {
    fn new(r: &'r PpRecord, sm: &'s SourceManager, interner: &'s Interner) -> Self {
        let undef_src = r.undefs.iter().map(|u| (u.hash, u.source)).collect();
        let mut n_inst = 0;
        let inst = (0..r.incs.len() as u32)
            .map(|i| {
                if r.has_instance(i) {
                    n_inst += 1;
                    n_inst
                } else {
                    0
                }
            })
            .collect();
        let mut dumper = Dumper {
            opts: DumpOptions::default(),
            r,
            sm,
            interner,
            exp_keys: Vec::with_capacity(r.exps.len()),
            undef_src,
            inst,
            pop_keys: FxHashMap::default(),
        };
        // The nearest ancestor (or self) whose name is in a file, and the
        // count of expansions keyed under each.
        let mut anchor: Vec<u32> = Vec::with_capacity(r.exps.len());
        let mut count: Vec<u32> = vec![0; r.exps.len()];
        for (i, x) in r.exps.iter().enumerate() {
            let e = ExpIx(i as u32);
            if !sm.is_macro_loc(x.name) {
                anchor.push(i as u32);
                dumper.exp_keys.push(dumper.file_loc(x.name));
                continue;
            }
            // A builtin is entered after its operands: its parent may come
            // later only if the record is inconsistent; guard anyway.
            let a = r.parent(e).and_then(|p| anchor.get(p.index()).copied()).unwrap_or(NONE);
            anchor.push(a);
            if a == NONE {
                dumper.exp_keys.push(format!("?{i}"));
            } else {
                count[a as usize] += 1;
                let k = format!("{}/{}", dumper.exp_keys[a as usize], count[a as usize]);
                dumper.exp_keys.push(k);
            }
        }
        for ev in r.stack_events() {
            if ev.kind() == StackKind::Pop {
                let k = dumper.stack_key(ev);
                dumper.pop_keys.insert(ev.at, k);
            }
        }
        dumper
    }

    /// `name:offset` of a file location.
    fn file_loc(&self, loc: Loc) -> String {
        match self.sm.offset_of(loc) {
            Some((f, off)) => {
                let n = self.sm.file_name(f);
                let n = n.rsplit(['/', '\\']).next().unwrap_or(n);
                format!("{n}:{off}")
            }
            None => "?".to_string(),
        }
    }

    fn def_key(&self, d: DefIx) -> String {
        let x = &self.r.defs[d.index()];
        let name = self.interner.as_str(x.def.name);
        match x.source {
            DefSource::File | DefSource::ForcedInclude => self.file_loc(x.def.name_span.lo),
            DefSource::Builtin => format!("builtin:{name}"),
            DefSource::Predefined => format!("predefined:{name}"),
            DefSource::CommandLine => format!("command-line:{name}"),
            DefSource::Restored => format!("restored:{name}"),
        }
    }

    fn write_prov_flags(out: &mut String, prov: Provenance) {
        if prov.contains(Provenance::CMDLINE) && prov.contains(Provenance::PREDEFINE) {
            out.push_str("cmdline,predefine");
        } else if prov.contains(Provenance::CMDLINE) {
            out.push_str("cmdline");
        } else if prov.contains(Provenance::PREDEFINE) {
            out.push_str("predefine");
        }
    }

    fn write_prov(out: &mut String, prov: Provenance) {
        if prov.is_empty() {
            return;
        }
        out.push_str(" prov ");
        Self::write_prov_flags(out, prov);
    }

    fn write_local_prov(out: &mut String, local: Provenance, ambient: Provenance) {
        if ambient.is_empty() {
            return;
        }
        out.push_str(" local-prov ");
        if local.is_empty() {
            out.push_str("none");
        } else {
            Self::write_prov_flags(out, local);
        }
    }

    /// A location: a file position, or the origin of a macro location.
    fn loc(&self, loc: Loc) -> String {
        if self.sm.is_macro_loc(loc) { self.origin(loc) } else { self.file_loc(loc) }
    }

    fn origin(&self, loc: Loc) -> String {
        let mut s = String::new();
        let mut loc = loc;
        // Each step is one entry closer to a file (bounded by the chain).
        for _ in 0..64 {
            match self.r.origin(self.sm, loc) {
                Origin::File(l) => {
                    s.push_str(&self.file_loc(l));
                    return s;
                }
                Origin::Body { exp, tok } => {
                    let _ = write!(s, "{}:b{tok}", self.exp_keys[exp.index()]);
                    return s;
                }
                Origin::Arg { exp, arg, use_tok, from, index } => {
                    let _ = write!(s, "{}:a{arg}@b{use_tok}", self.exp_keys[exp.index()]);
                    if let Some(i) = index {
                        let _ = write!(s, "[{i}]");
                    }
                    s.push('<');
                    loc = from;
                }
                Origin::Made { exp, kind, body, .. } => {
                    let k = match kind {
                        MadeKind::Paste => "paste",
                        MadeKind::Stringize => "str",
                        MadeKind::Builtin => "builtin",
                        MadeKind::PragmaText => "pragma",
                        MadeKind::HeaderName => "header-name",
                        MadeKind::InvalidPaste => "invalid-paste",
                        MadeKind::Embed => "embed",
                    };
                    match exp {
                        Some(e) => {
                            let _ = write!(s, "{}:{k}", self.exp_keys[e.index()]);
                            if let Some((a, b)) = body {
                                let _ = write!(s, "(b{a}..b{b})");
                            }
                        }
                        None => s.push_str(k),
                    }
                    return s;
                }
                Origin::Imported { image } => {
                    let m = self.r.images.get(image as usize).map_or("", |m| &*m.module);
                    let _ = write!(s, "imported:{m}");
                    return s;
                }
                Origin::Unknown => {
                    s.push('?');
                    return s;
                }
            }
        }
        s.push('?');
        s
    }

    fn tok_text(&self, t: &crate::tok::PpTok) -> String {
        let sp = self.sm.spelling_loc(t.tok.span.lo);
        let sh = self.sm.spelling_loc(t.tok.span.hi);
        if let Some(text) = self.sm.span_text(Span::new(sp, sh)) {
            return text.to_string();
        }
        match t.tok.kind {
            kiln_lex::TokKind::Identifier(s) => self.interner.as_str(s).to_string(),
            kiln_lex::TokKind::Punct(p) => p.as_str().to_string(),
            _ => "?".to_string(),
        }
    }

    fn write(&self, out: &mut String) {
        if self.r.scope.is_full() {
            self.write_defs(out);
            self.write_undefs(out);
            self.write_skipped_macros(out);
            self.write_stack(out);
            self.write_exps(out);
            self.write_mades(out);
            self.write_queries(out);
        }
        self.write_incs(out);
        self.write_skipped_incs(out);
        self.write_conds(out);
        self.write_scope_macro_hazards(out);
        self.write_lines(out);
        self.write_onces(out);
        self.write_images(out);
        self.r.write_shadow(out);
        self.write_gaps(out);
    }

    /// ` in i<n>` when `loc` lies in an entered inclusion (nothing for the
    /// main file and the predefines).
    fn ctx(&self, out: &mut String, loc: Loc) {
        if let IncContext::Inclusion(i) = self.r.inclusion_of(self.sm, loc)
            && let Some(&n) = self.inst.get(i.index())
            && n > 0
        {
            let _ = write!(out, " in i{n}");
        }
    }

    /// The last path component of a header name with its delimiters.
    fn short_name(w: &str) -> String {
        let (open, inner, close) = match w.len() {
            2.. => (&w[..1], &w[1..w.len() - 1], &w[w.len() - 1..]),
            _ => return w.to_string(),
        };
        let inner = inner.rsplit(['/', '\\']).next().unwrap_or(inner);
        format!("{open}{inner}{close}")
    }

    fn inc_key(&self, i: usize) -> String {
        let x = &self.r.incs[i];
        if x.source.is_file() {
            return self.file_loc(x.hash);
        }
        let n = self.r.incs[..=i].iter().filter(|y| y.source == x.source).count();
        match x.source {
            DefSource::CommandLine => format!("command-line:{n}"),
            _ => format!("predefined:{n}"),
        }
    }

    fn write_incs(&self, out: &mut String) {
        let r = self.r;
        for (i, x) in r.incs.iter().enumerate() {
            let in_file = x.source.is_file();
            let w = if in_file { x.written.to_string() } else { Self::short_name(&x.written) };
            let w = if w.is_empty() { "-" } else { &w };
            let _ = write!(out, "inc {} {} {w}", self.inc_key(i), x.kind.name());
            if let Some(e) = x.name_exp() {
                let _ = write!(out, " macro {}", self.exp_keys[e.index()]);
            }
            if in_file {
                let _ = write!(out, " name {}..{}", self.loc(x.name.lo), self.loc(x.name.hi));
            }
            let _ = write!(out, " {}", x.outcome.name());
            let res = r.resource(IncIx(i as u32));
            if let Some(n) = x.file.map(|f| self.sm.file_name(f)).or(res) {
                let _ = write!(out, " file {}", n.rsplit(['/', '\\']).next().unwrap_or(n));
            }
            if let Some(d) = x.lookup {
                let _ = write!(out, " dir {d}");
            }
            if let IncOutcome::SkippedGuard { def: Some(def) } = x.outcome {
                let _ = write!(out, " guard {}", self.def_key(def));
            }
            if r.scope.is_full() {
                Self::write_prov(out, x.provenance);
            }
            if let Some(&n) = self.inst.get(i)
                && n > 0
            {
                let _ = write!(out, " ctx i{n}");
            }
            if in_file {
                self.ctx(out, x.hash);
            }
            out.push('\n');
            if r.scope.is_full() {
                self.write_inc_reads(out, IncIx(i as u32), i);
            }
        }
    }

    fn write_skipped_incs(&self, out: &mut String) {
        let r = self.r;
        for (i, x) in r.skipped_inclusions.iter().enumerate() {
            if self.rec_builtin(x.hash) {
                continue;
            }
            let w = if x.written.is_empty() { "-" } else { &*x.written };
            let _ = write!(
                out,
                "skipped-inc {} {} {w} {} operand {}..{}",
                self.file_loc(x.hash),
                x.kind.name(),
                x.operand_kind.name(),
                self.file_loc(x.operand.lo),
                self.file_loc(x.operand.hi),
            );
            match x.resolution {
                SkippedIncResolution::Found(f) => {
                    let n = self.sm.file_name(f);
                    let _ = write!(out, " file {}", n.rsplit(['/', '\\']).next().unwrap_or(n));
                }
                SkippedIncResolution::NotFound => {
                    out.push_str(" not-found");
                }
                SkippedIncResolution::Unresolved => {}
            }
            if x.guarded_by_has_include {
                out.push_str(" has-include-guard");
            }
            if r.scope.is_full() {
                Self::write_prov(out, r.skipped_inclusion_provenance(SkippedIncIx(i as u32)));
            }
            if let Some(c) = x.cond() {
                let _ = write!(out, " cond {}", self.file_loc(r.conds[c.index()].hash));
            }
            self.ctx(out, x.hash);
            out.push('\n');
        }
    }

    fn write_conds(&self, out: &mut String) {
        let r = self.r;
        for (i, x) in r.conds.iter().enumerate() {
            // The predefines' own conditionals differ per clang version.
            if self.rec_builtin(x.hash) {
                continue;
            }
            let c = CondIx(i as u32);
            let _ = write!(
                out,
                "cond {} {} {}",
                self.file_loc(x.hash),
                x.kind().name(),
                x.outcome().name()
            );
            if x.is_guard() {
                out.push_str(" guard");
            }
            if x.is_unterminated() {
                out.push_str(" unterminated");
            }
            if r.scope.is_full() {
                Self::write_prov(out, r.cond_provenance(c));
                Self::write_local_prov(
                    out,
                    r.cond_local_provenance(c),
                    r.cond_ambient_provenance(c),
                );
            }
            if !x.kind().is_opener() {
                match x.opener() {
                    Some(o) => {
                        let _ = write!(out, " open {}", self.file_loc(r.conds[o.index()].hash));
                    }
                    None => out.push_str(" stray"),
                }
            }
            let _ = write!(out, " cond {}..{}", self.file_loc(x.cond), self.file_loc(x.end));
            if let Some(g) = r.group(self.sm, c) {
                let _ = write!(out, " group {}..{}", self.file_loc(g.lo), self.file_loc(g.hi));
            }
            if r.shadow.is_some() && r.influenced(c) {
                out.push_str(" influenced");
            }
            if let Some(n) = r.cond_scope_neutrality(c) {
                match n {
                    ScopeNeutrality::Neutral => {}
                    ScopeNeutrality::ChangesScope { opens, closes, at } => {
                        let _ = write!(
                            out,
                            " scope changes({opens},{closes})@{}..{}",
                            self.file_loc(at.lo),
                            self.file_loc(at.hi),
                        );
                    }
                    ScopeNeutrality::Unknown => out.push_str(" scope unknown"),
                }
            }
            self.ctx(out, x.hash);
            out.push('\n');
            if r.scope.is_full() {
                self.write_reads(out, c);
            }
        }
    }

    fn write_scope_macro_hazards(&self, out: &mut String) {
        let r = self.r;
        for h in &r.scope_macro_hazards {
            if self.rec_builtin(h.use_loc) {
                continue;
            }
            let chain_hash = r.conds[h.chain.index()].hash;
            let arm_hash = r.conds[h.arm.index()].hash;
            let _ = write!(
                out,
                "scope-macro-use {} chain {} arm {}",
                self.file_loc(h.use_loc),
                self.file_loc(chain_hash),
                self.file_loc(arm_hash),
            );
            self.ctx(out, h.use_loc);
            out.push('\n');
        }
    }

    fn write_lines(&self, out: &mut String) {
        let r = self.r;
        for (i, x) in r.line_directives.iter().enumerate() {
            if self.rec_builtin(x.hash) {
                continue;
            }
            let _ = write!(
                out,
                "line {} dir {}..{}",
                self.file_loc(x.hash),
                self.file_loc(x.hash),
                self.file_loc(x.end),
            );
            self.ctx(out, x.hash);
            out.push('\n');
            if r.scope.is_full() {
                self.write_line_reads(out, i as u32, x.hash);
            }
        }
    }

    fn write_onces(&self, out: &mut String) {
        for &at in &self.r.onces {
            if self.sm.is_macro_loc(at) {
                let exp = self.sm.expansion_loc(at);
                let sp = self.sm.spelling_loc(at);
                let sp_s =
                    if self.rec_builtin(sp) { "<built-in>".to_string() } else { self.file_loc(sp) };
                let _ = write!(out, "once {} spelling {sp_s}", self.file_loc(exp));
                if self.r.scope.is_full() {
                    let _ = write!(out, " at {}", self.loc(at));
                }
            } else {
                let _ = write!(out, "once {}", self.file_loc(at));
            }
            self.ctx(out, at);
            out.push('\n');
        }
    }

    /// `image <import> <module> files <main file>[ +<n>]`: an import built
    /// from its declaration image, and its buffers (the unit's main file
    /// and how many more).
    fn write_images(&self, out: &mut String) {
        for m in &self.r.images {
            let _ = write!(out, "image {} {}", self.file_loc(m.at), m.module);
            if let Some(&f) = m.files.first() {
                let n = self.sm.file_name(f);
                let _ = write!(out, " files {}", n.rsplit(['/', '\\']).next().unwrap_or(n));
            }
            if m.files.len() > 1 {
                let _ = write!(out, " +{}", m.files.len() - 1);
            }
            self.ctx(out, m.at);
            out.push('\n');
        }
    }

    /// `loc` is in the predefines buffer.
    fn rec_builtin(&self, loc: Loc) -> bool {
        self.r.inclusion_of(self.sm, loc) == IncContext::Builtin
    }

    fn write_defs(&self, out: &mut String) {
        let r = self.r;
        // Definitions not in a file: only when named (the driver adds
        // `-D`s of its own, per clang version).
        let mut named = vec![false; r.defs.len()];
        for x in &r.exps {
            named[x.def.index()] = true;
        }
        for u in &r.undefs {
            if let Some(d) = u.ended {
                named[d.index()] = true;
            }
        }
        for (i, x) in r.defs.iter().enumerate() {
            let d = DefIx(i as u32);
            let shown = x.source.is_file() || named[i];
            if !shown {
                continue;
            }
            let m = &x.def;
            let _ = write!(out, "def {} {}", self.def_key(d), self.interner.as_str(m.name));
            if m.function_like {
                out.push('(');
                for (k, &p) in m.params.iter().enumerate() {
                    if k > 0 {
                        out.push_str(", ");
                    }
                    if m.variadic && k + 1 == m.params.len() {
                        if m.named_variadic {
                            let _ = write!(out, "{}...", self.interner.as_str(p));
                        } else {
                            out.push_str("...");
                        }
                    } else {
                        out.push_str(self.interner.as_str(p));
                    }
                }
                out.push(')');
            }
            let src = match x.source {
                DefSource::File => "file",
                DefSource::Builtin => "builtin",
                DefSource::Predefined => "predefined",
                DefSource::CommandLine => "command-line",
                DefSource::ForcedInclude => "forced-include",
                DefSource::Restored => "restored",
            };
            let _ = write!(out, " {src}");
            Self::write_prov(out, x.provenance);
            if x.source.is_file() && x.hash.is_valid() {
                let _ = write!(out, " dir {}..{}", self.file_loc(x.hash), self.file_loc(x.end));
            }
            if m.builtin.is_none() {
                out.push_str(" =");
                for t in &m.body {
                    let _ = write!(out, " {}", self.tok_text(t));
                }
            }
            match x.ended {
                DefEnd::Live => {}
                DefEnd::Undef(at) => {
                    let _ = write!(out, " ended undef {}", self.undef_key(at, m.name));
                }
                DefEnd::Replaced(n) => {
                    let _ = write!(out, " ended replaced {}", self.def_key(n));
                }
                DefEnd::Popped(at) => {
                    let k = self.pop_keys.get(&at).cloned().unwrap_or_else(|| self.loc(at));
                    let _ = write!(out, " ended popped {k}");
                }
            }
            if x.source.is_file() {
                self.ctx(out, m.name_span.lo);
            }
            out.push('\n');
            self.write_params(out, d);
        }
    }

    fn write_params(&self, out: &mut String, d: DefIx) {
        let r = self.r;
        let m = &r.defs[d.index()].def;
        let uses = crate::expand::param_uses(m, r.va_opt);
        for (k, &p) in m.params.iter().enumerate() {
            let at = r.param_locs(d).get(k).copied().unwrap_or(Loc::INVALID);
            let at = if at.is_valid() { self.loc(at) } else { "-".to_string() };
            let _ =
                write!(out, "param {} {k} {} {at} uses", self.def_key(d), self.interner.as_str(p));
            let mut any = false;
            for (_, u) in uses.iter().filter(|(q, _)| *q as usize == k) {
                any = true;
                let kind = match u.kind {
                    ParamUse::Plain => "plain",
                    ParamUse::Stringized => "str",
                    ParamUse::PasteOperand => "paste",
                };
                let va = if u.in_va_opt { "/va-opt" } else { "" };
                let _ = write!(out, " b{}:{kind}{va}", u.tok);
            }
            if !any {
                out.push_str(" none");
            }
            out.push('\n');
        }
    }

    fn write_undefs(&self, out: &mut String) {
        for u in &self.r.undefs {
            if u.source == DefSource::Predefined {
                continue;
            }
            let name = self.interner.as_str(u.name);
            let _ = write!(out, "undef {} {name}", self.undef_key(u.hash, u.name));
            if u.source == DefSource::ForcedInclude {
                out.push_str(" forced-include");
            }
            Self::write_prov(out, u.provenance);
            out.push_str(" ends ");
            match u.ended {
                Some(d) => out.push_str(&self.def_key(d)),
                None => out.push_str("none"),
            }
            if u.source.is_file() {
                self.ctx(out, u.hash);
            }
            out.push('\n');
        }
    }

    fn write_skipped_macros(&self, out: &mut String) {
        let r = self.r;
        for (i, x) in r.skipped_macros.iter().enumerate() {
            if self.rec_builtin(x.hash) {
                continue;
            }
            let tag = match x.kind {
                SkippedMacroKind::Define => "skipped-def",
                SkippedMacroKind::Undef => "skipped-undef",
            };
            let name = x.name.as_deref().unwrap_or("-");
            let _ = write!(out, "{tag} {} {name}", self.file_loc(x.hash));
            if x.function_like {
                out.push_str(" fn");
            }
            Self::write_prov(out, r.skipped_macro_provenance(SkippedMacroIx(i as u32)));
            let _ = write!(out, " dir {}..{}", self.file_loc(x.hash), self.file_loc(x.end));
            if let Some(c) = x.cond() {
                let _ = write!(out, " cond {}", self.file_loc(r.conds[c.index()].hash));
            }
            self.ctx(out, x.hash);
            out.push('\n');
        }
    }

    fn write_exps(&self, out: &mut String) {
        let r = self.r;
        for (i, x) in r.exps.iter().enumerate() {
            let e = ExpIx(i as u32);
            let name = self.interner.as_str(r.defs[x.def.index()].def.name);
            let _ = write!(out, "exp {} {name} def {}", self.exp_keys[i], self.def_key(x.def));
            if self.sm.is_macro_loc(x.name) {
                let _ = write!(out, " name {}", self.origin(x.name));
            }
            if let Some(p) = r.parent(e) {
                let _ = write!(out, " parent {}", self.exp_keys[p.index()]);
            }
            let _ = write!(out, " end {}", self.loc(x.end));
            if !x.entry.is_valid() {
                out.push_str(" empty");
            }
            let f = r.flags(e);
            for (flag, s) in
                [(ExpFlags::IN_DIRECTIVE, " in-directive"), (ExpFlags::REGROUPED, " regrouped")]
            {
                if f.contains(flag) {
                    out.push_str(s);
                }
            }
            let args = r.args(e);
            if args.len() > 0 || f.contains(ExpFlags::VA_ELIDED) {
                out.push_str(" args");
                for (k, a) in args.enumerate() {
                    let _ = write!(
                        out,
                        " a{k}={}..{}/{}",
                        self.loc(a.span.lo),
                        self.loc(a.span.hi),
                        a.toks.len()
                    );
                }
                if f.contains(ExpFlags::VA_ELIDED) {
                    out.push_str(" elided");
                }
            }
            self.ctx(out, x.name);
            out.push('\n');
        }
    }

    fn write_gaps(&self, out: &mut String) {
        let g = self.r.gaps();
        if g.is_empty() {
            out.push_str("record complete\n");
        } else {
            out.push_str("record incomplete:");
            for (flag, s) in [
                (RecordFlags::RESTORED, " restored"),
                (RecordFlags::IMPORTED, " imported"),
                (RecordFlags::LOC_SPACE_EXHAUSTED, " loc-space-exhausted"),
                (RecordFlags::TRUNCATED, " truncated"),
                (RecordFlags::SHADOW_INCOMPLETE, " shadow-incomplete"),
            ] {
                if g.contains(flag) {
                    out.push_str(s);
                }
                if flag == RecordFlags::RESTORED && g.contains(flag) {
                    let names: Vec<&str> = self.r.why().names().collect();
                    let _ = write!(out, " ({})", names.join(", "));
                }
            }
            out.push('\n');
        }
    }

    fn undef_key(&self, hash: Loc, name: Symbol) -> String {
        match self.undef_src.get(&hash) {
            Some(DefSource::CommandLine) => format!("command-line:{}", self.interner.as_str(name)),
            Some(DefSource::Predefined) => format!("predefined:{}", self.interner.as_str(name)),
            _ => self.file_loc(hash),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ArgRow, Conditional, Definition, Expansion, Inclusion, LineDirective, Provenance, Read,
        ReadOwner, SkippedInclusion, SkippedMacro, StackEvent, Undef, stage3,
    };
    use kiln_source::Loc;
    use std::mem::size_of;

    /// Stage 4 (spec/pp.md "Preprocessing record"): every location of a
    /// module image's files, file or macro, answers `Imported`; a file
    /// the image does not list stays `Unknown`.
    #[test]
    fn image_locations_answer_imported() {
        use super::{IncContext, Origin, PpRecord, PpRecordScope, RecordFlags, SpelledIn};
        use kiln_source::{ExpansionKind, SourceManager, Span};
        let sm = SourceManager::new();
        let interner = kiln_lex::Interner::new();
        let m = sm.add_virtual("m.cppm", "export module M;\nexport int n = X;\n".into()).unwrap();
        let other = sm.add_virtual("o.h", "int o;\n".into()).unwrap();
        let scratch = sm.add_virtual("<scratch space>", "synthetic".into()).unwrap();
        for scope in [PpRecordScope::Full, PpRecordScope::Structure] {
            let mut r = PpRecord::new(interner.intern("__VA_OPT__"), scope);
            assert!(r.is_complete());
            r.image("M", sm.loc(other, 0), &[m]);
            assert!(r.gaps().contains(RecordFlags::IMPORTED));
            let at = sm.loc(m, 30);
            let name = Span::new(at, sm.loc(m, 31));
            let mac =
                sm.add_expansion(sm.loc(m, 0), 1, name, ExpansionKind::Macro { name }).unwrap();
            assert_eq!(r.inclusion_of(&sm, at), IncContext::Imported { image: 0 });
            assert_eq!(r.origin(&sm, mac), Origin::Imported { image: 0 });
            assert_eq!(r.inclusion_of(&sm, sm.loc(other, 2)), IncContext::Unknown);
            assert_eq!(r.images()[0].module.as_ref(), "M");
            for loc in [at, mac, sm.loc(other, 2), sm.loc(scratch, 0), Loc::INVALID] {
                assert_eq!(r.spelled_in(&sm, loc), SpelledIn::Outside);
            }
            for raw in [0x7fff_ffff, u32::MAX] {
                assert_eq!(r.spelled_in(&sm, Loc::from_raw(raw)), SpelledIn::Outside);
            }
        }
    }

    /// The PP record audit counts shared accessors at call time (WP-4489).
    #[test]
    fn audit_counts_shared_accessors() {
        use super::{IncContext, PpRecord, PpRecordScope};
        use kiln_snap::{Reader, Writer};
        use kiln_source::SourceManager;

        let va_opt = kiln_lex::Interner::new().intern("__VA_OPT__");
        let record = PpRecord::new(va_opt, PpRecordScope::Full);
        let sm = SourceManager::new();
        assert_eq!(record.audit_reads(), 0);
        assert_eq!(record.scope(), PpRecordScope::Full);
        assert!(record.defs().is_empty());
        assert_eq!(record.inclusion_of(&sm, Loc::INVALID), IncContext::Unknown);
        assert!(record.shadow().is_none());
        assert!(record.made_text(&sm, Loc::INVALID).is_none());
        let queries = record.queries();
        assert_eq!(record.audit_reads(), 6);
        assert_eq!(queries.count(), 0);
        assert_eq!(record.audit_reads(), 6);

        // Nested accessor calls count too, including on the miss path.
        assert!(record.made(&sm, Loc::INVALID).is_none());
        assert_eq!(record.audit_reads(), 8);
        assert_eq!(record.audit_reads(), 8);

        let mut writer = Writer::new();
        writer.put(&record);
        let bytes = writer.into_bytes();
        let copy: PpRecord = Reader::new(&bytes).get().unwrap();
        assert_eq!(record.audit_reads(), 8);
        assert_eq!(copy.audit_reads(), 0);
    }

    /// Declaration images use their latest matching file row before and
    /// after PCH carriage in both record scopes (spec/pp.md, WP-4501).
    #[test]
    fn image_index_keeps_latest_match_across_carriage() {
        use super::{IncContext, PpRecord, PpRecordScope, RecordCarry};
        use crate::{PpOptions, Preprocessor};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_snap::{Reader, Writer};
        use kiln_source::SourceManager;

        let sm = SourceManager::new();
        let interner = kiln_lex::Interner::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let va_opt = interner.intern("__VA_OPT__");
        let shared = sm.add_virtual("shared.h", " ".into()).unwrap();
        let outside = sm.add_virtual("outside.h", " ".into()).unwrap();
        let at = sm.loc(outside, 0);
        let files: Vec<_> = (0..1024)
            .map(|i| sm.add_virtual(&format!("image-{i}.h"), " ".into()).unwrap())
            .collect();
        let check = |record: &PpRecord| {
            for (i, &file) in files.iter().enumerate() {
                assert_eq!(
                    record.inclusion_of(&sm, sm.loc(file, 0)),
                    IncContext::Imported { image: u32::try_from(i).unwrap() }
                );
            }
            assert_eq!(
                record.inclusion_of(&sm, sm.loc(shared, 0)),
                IncContext::Imported { image: 1023 }
            );
            assert_eq!(record.inclusion_of(&sm, at), IncContext::Unknown);
        };

        for (scope, restored_scopes) in [
            (PpRecordScope::Full, &[PpRecordScope::Full, PpRecordScope::Structure][..]),
            (PpRecordScope::Structure, &[PpRecordScope::Structure][..]),
        ] {
            let mut record = PpRecord::new(va_opt, scope);
            for &file in &files {
                record.image("M", at, &[file, shared]);
            }
            check(&record);
            let mut writer = Writer::new();
            writer.put(&record);
            let bytes = writer.into_bytes();
            for &want in restored_scopes {
                let opts =
                    PpOptions { pp_record: true, pp_record_scope: want, ..PpOptions::default() };
                let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
                let mut reader = Reader::new(&bytes);
                assert_eq!(pp.snap_restore_record(&mut reader).unwrap(), RecordCarry::Restored);
                reader.finish().unwrap();
                check(pp.record().unwrap());
            }
        }
    }

    #[test]
    fn spelled_in_accepts_source_overlay_but_rejects_imported_overlay() {
        use super::{
            DefSource, IncContext, IncIx, IncKind, IncOutcome, NONE, PpRecord, PpRecordScope,
            SpelledIn,
        };
        use kiln_source::{FileOrigin, Overlay, SourceManager, Span};
        use std::sync::Arc;

        let sm = SourceManager::new();
        let path = std::env::temp_dir().join(format!("kiln-pp-wp4183-{}.h", std::process::id()));
        let mut overlay = Overlay::new();
        overlay.create(&path, Arc::from(b"int edited;\n".as_slice())).unwrap();
        sm.set_overlay(Arc::new(overlay));
        let header = sm.load_regular_file(&path).unwrap();
        assert_eq!(sm.file_origin(header), FileOrigin::Overlay);

        let main = sm.add_virtual("t.cpp", "#include \"h.h\"\nimport \"h.h\";\n".into()).unwrap();
        let interner = kiln_lex::Interner::new();
        let mut rec = PpRecord::new(interner.intern("__VA_OPT__"), PpRecordScope::Full);
        rec.main_file = Some(main);
        for (kind, start, name_offset) in
            [(IncKind::Include, 0, 9), (IncKind::HeaderImport, 15, 22)]
        {
            let at = sm.loc(main, start);
            let name = Span::new(sm.loc(main, name_offset), sm.loc(main, name_offset + 5));
            let base = sm.add_inclusion(header, at).unwrap();
            let index = rec.inclusion(
                kind,
                DefSource::File,
                at,
                name,
                "\"h.h\"",
                NONE,
                NONE,
                Provenance::EMPTY,
                NONE,
            );
            let (outcome, expected) = if kind == IncKind::HeaderImport {
                // Model a capsule replay instance without invoking the loader.
                rec.set_inc_base(index, base);
                (IncOutcome::Imported, SpelledIn::Outside)
            } else {
                (IncOutcome::Entered { base }, SpelledIn::File(base))
            };
            rec.set_inc_outcome(index, outcome, Some(header), None, &interner);
            assert_eq!(rec.inclusion_of(&sm, base), IncContext::Inclusion(IncIx(index)));
            assert!(sm.file_loc_has_current_text(base));
            assert_eq!(rec.spelled_in(&sm, base), expected);
        }
    }

    /// The per-entry costs spec/pp.md "Preprocessing record" states.
    #[test]
    fn entry_sizes() {
        assert_eq!(size_of::<Expansion>(), 24);
        assert_eq!(size_of::<ArgRow>(), 8);
        assert_eq!(size_of::<Loc>(), 4);
        assert_eq!(size_of::<Definition>(), 32);
        assert_eq!(size_of::<Undef>(), 24);
        assert_eq!(size_of::<(Loc, u32)>(), 8);
        assert_eq!(size_of::<Conditional>(), 20);
        assert_eq!(size_of::<Inclusion>(), 72);
        assert_eq!(size_of::<SkippedInclusion>(), 56);
        assert_eq!(size_of::<SkippedMacro>(), 48);
        assert_eq!(size_of::<Provenance>(), 1);
        assert_eq!(size_of::<stage3::CondProv>(), 1);
        assert_eq!(size_of::<LineDirective>(), 8);
        assert_eq!(size_of::<Read>(), 16);
        assert_eq!(size_of::<ReadOwner>(), 8);
        assert_eq!(size_of::<StackEvent>(), 24);
        assert_eq!(size_of::<stage3::QueryRow>(), 32);
        assert_eq!(size_of::<(u32, u32)>(), 8);
        assert_eq!(size_of::<(u32, u32, u32)>(), 12);
        assert_eq!(size_of::<(u32, Read)>(), 20);
    }

    fn run_full_record<R>(
        src: String,
        f: impl FnOnce(
            &kiln_source::SourceManager,
            &kiln_lex::Interner,
            &super::PpRecord,
            &[(Loc, kiln_source::Span)],
        ) -> R,
    ) -> R {
        use crate::{PpOptions, PpRecordScope, Preprocessor};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_lex::{Std, TokKind};
        use kiln_source::{SourceManager, symbol::Interner};

        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", src).unwrap();
        let interner = Interner::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
        pp.enter_main_file(file);
        let mut seen = Vec::new();
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            seen.push((t.span.lo, t.span));
        }
        f(&sm, &interner, pp.record().unwrap(), &seen)
    }

    /// WP-5034: `origin`, `dump`, `dump_fates`, `fates`, `carried`, and
    /// `written_range` scale linearly when many expansions run inside one
    /// macro argument's pre-expansion (4x input -> ~4x work).
    #[test]
    fn origin_and_fates_dump_scale_linearly_in_long_arg() {
        use super::ORIGIN_ARG_WORK;
        use super::fates::FATES_WALK_STEPS;
        use std::fmt::Write as _;

        let measure = |n: usize| -> (usize, usize) {
            let mut src = String::from("#define H(y) y\n#define F(x) x\nH(\n");
            for i in 1..=n {
                let _ = writeln!(src, "int v{i} = F({i});");
            }
            src.push_str(")\n");
            run_full_record(src, |sm, interner, rec, seen| {
                let locs: Vec<Loc> = seen.iter().map(|&(l, _)| l).collect();
                let toks: Vec<(Loc, String)> = locs
                    .iter()
                    .copied()
                    .filter(|&l| sm.is_macro_loc(l))
                    .map(|l| (l, "x".to_string()))
                    .collect();
                ORIGIN_ARG_WORK.with(|c| c.set(0));
                FATES_WALK_STEPS.with(|c| c.set(0));
                let _ = rec.dump(sm, interner, &toks);
                let _ = rec.dump_fates(sm, interner, &locs);
                let check = rec.check_fates(sm, &locs);
                assert!(check.mismatches.is_empty(), "{check:?}");
                assert_eq!(check.unrecorded, 0, "{check:?}");
                assert!(check.carried.mismatches.is_empty(), "{check:?}");
                assert_eq!(check.carried.forward_dangling, 0);
                assert_eq!(check.carried.forward_cycles, 0);
                // Placement (`written_range`) on individual tokens and whole
                // `int vI = F(I);` statements (5 tokens per line).
                for &(_, sp) in seen {
                    assert!(rec.written_range(sm, sp).is_ok());
                }
                for line in seen.chunks_exact(5) {
                    let stmt = kiln_source::Span::new(line[0].1.lo, line[4].1.hi);
                    assert!(rec.written_range(sm, stmt).is_ok());
                }
                (
                    ORIGIN_ARG_WORK.with(std::cell::Cell::get),
                    FATES_WALK_STEPS.with(std::cell::Cell::get),
                )
            })
        };

        let (orig_small, walk_small) = measure(500);
        let (orig_big, walk_big) = measure(2000);
        assert!(orig_small > 0 && walk_small > 0);
        assert!(
            orig_big <= orig_small * 5,
            "origin arg work must scale linearly: 500 -> {orig_small}, 2000 -> {orig_big}"
        );
        assert_eq!(
            walk_big,
            walk_small * 4,
            "fates walk steps must scale linearly: 500 -> {walk_small}, 2000 -> {walk_big}"
        );
    }

    /// WP-5034: an unsorted long argument (reordered through a forwarding
    /// macro on rescan) returns the exact `Origin::Arg::index` matching a
    /// linear scan, and scales linearly (4x input -> ~4x work).
    #[test]
    fn origin_unsorted_long_arg_matches_linear_and_scales_linearly() {
        use super::{ORIGIN_ARG_WORK, Origin};
        use std::fmt::Write as _;

        let measure = |n: usize| -> usize {
            let mut src =
                String::from("#define H(y) y\n#define F(x) x\n#define REV(a, b) H(b a)\nREV(\n");
            for i in 1..=n {
                let _ = writeln!(src, "int a{i} = F({i});");
            }
            src.push_str(",\n");
            for i in 1..=n {
                let _ = writeln!(src, "int b{i} = F({i});");
            }
            src.push_str(")\n");
            run_full_record(src, |sm, _, rec, seen| {
                ORIGIN_ARG_WORK.with(|c| c.set(0));
                let mut found_index = 0usize;
                let mut missing_index = 0usize;
                for &(l, _) in seen {
                    let mut cur = l;
                    for _ in 0..8 {
                        let Origin::Arg { exp, arg, from, index, .. } = rec.origin(sm, cur) else {
                            break;
                        };
                        let want = rec
                            .args(exp)
                            .nth(arg as usize)
                            .and_then(|a| a.toks.iter().position(|&t| t == from))
                            .and_then(|i| u32::try_from(i).ok());
                        assert_eq!(index, want, "origin index mismatch for {cur:?}");
                        if index.is_some() {
                            found_index += 1;
                        } else {
                            missing_index += 1;
                        }
                        cur = from;
                    }
                }
                assert!(found_index >= 8 * n, "found_index={found_index}");
                assert!(missing_index >= 2 * n, "missing_index={missing_index}");
                ORIGIN_ARG_WORK.with(std::cell::Cell::get)
            })
        };

        let small = measure(250);
        let big = measure(1000);
        assert!(small > 0);
        assert!(
            big <= small * 5,
            "unsorted arg origin work must scale linearly: 250 -> {small}, 1000 -> {big}"
        );
    }

    /// WP-5034: `fates()` and `carried()` inside a `#if` directive call
    /// `origin()` directly; a long argument with many pre-expansions in a
    /// directive must also scale linearly.
    #[test]
    fn directive_long_arg_fates_scale_linearly() {
        use super::ORIGIN_ARG_WORK;
        use std::fmt::Write as _;

        let measure = |n: usize| -> usize {
            let mut src = String::from("#define H(y) y\n#define F(x) x\n#if H(0");
            for i in 1..=n {
                let _ = write!(src, " + F({i})");
            }
            src.push_str(")\nint ok;\n#endif\n");
            run_full_record(src, |sm, _, rec, seen| {
                let locs: Vec<Loc> = seen.iter().map(|&(l, _)| l).collect();
                ORIGIN_ARG_WORK.with(|c| c.set(0));
                let check = rec.check_fates(sm, &locs);
                assert!(check.mismatches.is_empty(), "{check:?}");
                assert_eq!(check.unrecorded, 0, "{check:?}");
                assert!(check.carried.mismatches.is_empty(), "{check:?}");
                ORIGIN_ARG_WORK.with(std::cell::Cell::get)
            })
        };

        let small = measure(250);
        let big = measure(1000);
        assert!(small > 0);
        assert!(
            big <= small * 5,
            "directive long-arg origin work must scale linearly: 250 -> {small}, 1000 -> {big}"
        );
    }

    /// WP-5034: querying `origin()` per token while recording (`Preprocessor::record()`
    /// between tokens) extends `arg_pos` incrementally as new arguments append
    /// instead of discarding and rebuilding it, keeping work strictly linear
    /// (~2x per doubling across n = 1000 / 2000 / 4000).
    #[test]
    fn origin_live_recording_scales_linearly() {
        use super::{ORIGIN_ARG_WORK, Origin};
        use crate::{PpOptions, PpRecordScope, Preprocessor};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_lex::{Std, TokKind};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::fmt::Write as _;

        let measure = |n: usize| -> usize {
            let mut src = String::from("#define H(y) y\n#define F(x) x\n");
            for i in 1..=n {
                let _ = writeln!(src, "H(int v{i} = F({i}) + 1 + 2;)");
            }
            let interner = Interner::new();
            let sm = SourceManager::new();
            let file = sm.add_virtual("t.cpp", src).unwrap();
            let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let mut opts = PpOptions::new(Std::Cxx26);
            opts.pp_record = true;
            opts.pp_record_scope = PpRecordScope::Full;
            let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
            pp.enter_main_file(file);
            ORIGIN_ARG_WORK.with(|c| c.set(0));
            let mut args = 0usize;
            let mut indexed = 0usize;
            loop {
                let t = pp.next();
                if t.kind == TokKind::Eof {
                    break;
                }
                if let Origin::Arg { index, .. } = pp.record().unwrap().origin(&sm, t.span.lo) {
                    args += 1;
                    if index.is_some() {
                        indexed += 1;
                    }
                }
            }
            assert_eq!(args, 9 * n);
            assert_eq!(indexed, 8 * n);
            ORIGIN_ARG_WORK.with(std::cell::Cell::get)
        };

        let w1000 = measure(1000);
        let w2000 = measure(2000);
        let w4000 = measure(4000);
        assert!(w1000 > 0);
        assert_eq!(w2000, w1000 * 2, "live recording work must double: {w1000} -> {w2000}");
        assert_eq!(w4000, w2000 * 2, "live recording work must double: {w2000} -> {w4000}");
    }

    /// WP-5034: querying `origin()` while recording extends `arg_pos`
    /// incrementally across both sorted and unsorted subsequent expansions.
    #[test]
    fn origin_arg_index_extends_while_recording() {
        use super::Origin;
        use crate::{PpOptions, PpRecordScope, Preprocessor};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_lex::{Std, TokKind};
        use kiln_source::{SourceManager, symbol::Interner};
        use std::fmt::Write as _;

        let mut src = String::from("#define H(y) y\n#define F(x) x\n#define REV(a, b) H(b a)\n");
        for batch in 0..2 {
            src.push_str("H(\n");
            for i in 1..=12 {
                let _ = writeln!(src, "int v{batch}_{i} = F({i});");
            }
            src.push_str(")\n");
            src.push_str("REV(int p1 = F(1); int p2 = F(2);, int q1 = F(3); int q2 = F(4);)\n");
        }
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", src).unwrap();
        let interner = Interner::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx26);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Full;
        let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
        pp.enter_main_file(file);
        let mut checked = 0usize;
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            let rec = pp.record().unwrap();
            let mut cur = t.span.lo;
            for _ in 0..8 {
                let Origin::Arg { exp, arg, from, index, .. } = rec.origin(&sm, cur) else {
                    break;
                };
                let want = rec
                    .args(exp)
                    .nth(arg as usize)
                    .and_then(|a| a.toks.iter().position(|&x| x == from))
                    .and_then(|i| u32::try_from(i).ok());
                assert_eq!(index, want);
                checked += 1;
                cur = from;
            }
        }
        assert!(checked > 2 * 12 * 5);
    }

    /// WP-5182: `Stage3::scope_state` reclaims its transient side tables to 0
    /// bytes as soon as the outermost provenanced scope pops, preserves exact
    /// attribution for definitions/`#undef`s/skipped directives/`push_macro`
    /// frames from the closed scope via permanent fallbacks, and keeps LIFO
    /// `push_scoped` alignment across prune + re-open.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn scope_state_prunes_on_outermost_pop_and_keeps_push_lifo_alignment() {
        use super::{CondIx, CondKind, IncContext, Provenance};
        use crate::{CmdMacro, PpOptions, PredefConfig, Preprocessor, build_predefines};
        use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
        use kiln_lex::{Std, TokKind};
        use kiln_source::{SourceManager, symbol::Interner};

        let base = "#define _GNU_SOURCE 1\n";
        let src = "\
#define TO_UNDEF 1
#ifdef AMBIENT
  #define FROM_AMB 1
  #undef TO_UNDEF
  #ifndef LOCAL
    #define SKIP_M 1
  #endif
  #pragma push_macro(\"P\")
  #define P 1
  int inside_ambient_marker;
#endif
int after_ambient_marker;
#ifdef FROM_AMB
#endif
#ifdef TO_UNDEF
#endif
#ifdef SKIP_M
#endif
#ifdef _GNU_SOURCE
  #pragma push_macro(\"P\")
  #define P 2
  #pragma pop_macro(\"P\")
  #ifdef P
  #endif
  #pragma pop_macro(\"P\")
  #ifdef P
  #endif
#endif
int end_marker;
";
        let sm = SourceManager::new();
        let file = sm.add_virtual("prune.cpp", src.to_owned()).unwrap();
        let interner = Interner::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.predefines = build_predefines(
            base,
            &PredefConfig::new(true),
            &[CmdMacro::Define("AMBIENT=1".into()), CmdMacro::Define("LOCAL=1".into())],
        );
        opts.pp_record = true;
        let mut pp = Preprocessor::new(&sm, &diags, &interner, opts);
        pp.enter_main_file(file);

        let inside_sym = interner.intern("inside_ambient_marker");
        let after_sym = interner.intern("after_ambient_marker");
        let end_sym = interner.intern("end_marker");
        let mut saw_inside = false;
        let mut saw_after = false;
        let mut saw_end = false;
        loop {
            let t = pp.next();
            if t.kind == TokKind::Eof {
                break;
            }
            if let TokKind::Identifier(s) = t.kind {
                let rec = pp.record().unwrap();
                if s == inside_sym {
                    saw_inside = true;
                    assert!(!rec.s3.scope_state.is_empty());
                    assert!(rec.s3.scope_state.bytes() > 0);
                } else if s == after_sym {
                    saw_after = true;
                    assert!(rec.s3.scope_state.is_empty());
                    assert_eq!(rec.s3.scope_state.bytes(), 0);
                } else if s == end_sym {
                    saw_end = true;
                    assert!(rec.s3.scope_state.is_empty());
                    assert_eq!(rec.s3.scope_state.bytes(), 0);
                }
            }
        }
        assert!(saw_inside && saw_after && saw_end);
        assert_eq!(diags.error_count(), 0);

        let rec = pp.record().unwrap();
        let main_conds: Vec<(CondKind, Provenance, Provenance)> = rec
            .conds()
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.kind() != CondKind::Endif && rec.inclusion_of(&sm, c.hash) == IncContext::Main
            })
            .map(|(i, c)| {
                let ix = CondIx::from_index(i);
                (c.kind(), rec.cond_local_provenance(ix), rec.cond_ambient_provenance(ix))
            })
            .collect();
        assert_eq!(
            main_conds,
            vec![
                // #ifdef AMBIENT
                (CondKind::Ifdef, Provenance::CMDLINE, Provenance::EMPTY),
                // #ifndef LOCAL (inside AMBIENT)
                (CondKind::Ifndef, Provenance::CMDLINE, Provenance::CMDLINE),
                // After prune: #ifdef FROM_AMB, #ifdef TO_UNDEF, #ifdef SKIP_M
                (CondKind::Ifdef, Provenance::CMDLINE, Provenance::EMPTY),
                (CondKind::Ifdef, Provenance::CMDLINE, Provenance::EMPTY),
                (CondKind::Ifdef, Provenance::CMDLINE, Provenance::EMPTY),
                // #ifdef _GNU_SOURCE
                (CondKind::Ifdef, Provenance::PREDEFINE, Provenance::EMPTY),
                // First pop_macro("P") inside _GNU_SOURCE: restores P=1 (CMDLINE from closed AMBIENT),
                // excludes open _GNU_SOURCE PREDEFINE!
                (CondKind::Ifdef, Provenance::CMDLINE, Provenance::PREDEFINE),
                // Second pop_macro("P") inside _GNU_SOURCE: restores undefined P pushed inside closed
                // AMBIENT (CMDLINE via fallback), excludes open _GNU_SOURCE PREDEFINE!
                (CondKind::Ifdef, Provenance::CMDLINE, Provenance::PREDEFINE),
            ]
        );
    }
}
