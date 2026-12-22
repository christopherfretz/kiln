//! The preprocessor driver: the include / macro-expansion stack, the main
//! lexing loop ([cpp.pre], [cpp.rescan]) and the public API.

use kiln_source::fx::{FxHashMap, FxHashSet};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use kiln_diag::{Diag, DiagEngine, DiagId, SCRATCH_BUFFER_NAME};
use kiln_lex::{Interner, LexOptions, Lexer, Punct, Symbol, TokFlags, TokKind, Token};
use kiln_source::{FileId, Loc, SourceManager, Span};

use crate::builtin::{FeatureQueries, NoFeatures};
use crate::callbacks::{
    Chain, FileChange, NoCallbacks, PpCallbacks, PragmaIntroducer, PragmaMessageKind,
};
use crate::cond::IfEvaluator;
use crate::directive::Dir;
use crate::ifeval::IfEval;
use crate::include::{IncludeResolver, NoIncludes};
use crate::macros::{MacroDef, MacroTable, SymMap};
use crate::options::PpOptions;
use crate::tok::PpTok;

/// Kind of a preprocessor-observed `#` directive or `_Pragma(...)` operator
/// recorded when [`PpOptions::record_directives`] is enabled (WP-3994).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ObservedDirectiveKind {
    /// Null directive (`#`).
    Null,
    /// GNU line marker (`# 42 "foo.c"`).
    LineMarker,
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
    /// `#include`.
    Include,
    /// `#include_next`.
    IncludeNext,
    /// `#import`.
    Import,
    /// `#embed`.
    Embed,
    /// `#define`.
    Define,
    /// `#undef`.
    Undef,
    /// `#line`.
    Line,
    /// `#error`.
    Error,
    /// `#warning`.
    Warning,
    /// `#pragma`.
    Pragma,
    /// `#ident`.
    Ident,
    /// `#sccs`.
    Sccs,
    /// Internal `-imacros` (`#__include_macros`).
    IncludeMacros,
    /// Unrecognized `#...` directive.
    Invalid,
    /// `_Pragma("...")` operator (direct or macro-expanded).
    PragmaOp,
}

impl ObservedDirectiveKind {
    pub(crate) fn from_dir_token(
        name: &PpTok,
        dir: Option<Dir>,
        imacros: bool,
    ) -> ObservedDirectiveKind {
        match name.kind() {
            TokKind::Eod => ObservedDirectiveKind::Null,
            TokKind::PpNumber => ObservedDirectiveKind::LineMarker,
            _ => match dir {
                Some(Dir::If) => ObservedDirectiveKind::If,
                Some(Dir::Ifdef) => ObservedDirectiveKind::Ifdef,
                Some(Dir::Ifndef) => ObservedDirectiveKind::Ifndef,
                Some(Dir::Elif) => ObservedDirectiveKind::Elif,
                Some(Dir::Elifdef) => ObservedDirectiveKind::Elifdef,
                Some(Dir::Elifndef) => ObservedDirectiveKind::Elifndef,
                Some(Dir::Else) => ObservedDirectiveKind::Else,
                Some(Dir::Endif) => ObservedDirectiveKind::Endif,
                Some(Dir::Include) => ObservedDirectiveKind::Include,
                Some(Dir::IncludeNext) => ObservedDirectiveKind::IncludeNext,
                Some(Dir::Import) => ObservedDirectiveKind::Import,
                Some(Dir::Embed) => ObservedDirectiveKind::Embed,
                Some(Dir::Define) => ObservedDirectiveKind::Define,
                Some(Dir::Undef) => ObservedDirectiveKind::Undef,
                Some(Dir::Line) => ObservedDirectiveKind::Line,
                Some(Dir::Error) => ObservedDirectiveKind::Error,
                Some(Dir::Warning) => ObservedDirectiveKind::Warning,
                Some(Dir::Pragma) => ObservedDirectiveKind::Pragma,
                Some(Dir::Ident) => ObservedDirectiveKind::Ident,
                Some(Dir::Sccs) => ObservedDirectiveKind::Sccs,
                None if imacros => ObservedDirectiveKind::IncludeMacros,
                None => ObservedDirectiveKind::Invalid,
            },
        }
    }
}

/// One `#` directive (active or inside a skipped conditional group) or
/// `_Pragma(...)` operator actually observed by the preprocessor in execution
/// order when [`PpOptions::record_directives`] is enabled.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct ObservedDirective {
    /// Physical file buffer in [`SourceManager`] where the directive or
    /// `_Pragma` expansion occurred.
    pub file: FileId,
    /// File-local start byte offset (`#` / `%:` or expansion start of `_Pragma`).
    pub start: u32,
    /// File-local end byte offset (`Eod` for `#` directives, or expansion end
    /// of `_Pragma(...)`).
    pub end: u32,
    /// Directive or `_Pragma` kind.
    pub kind: ObservedDirectiveKind,
    /// `true` when executed in an active group (or entering/closing a skipped
    /// group, or an executed `_Pragma`); `false` when dead inside a skipped
    /// group.
    pub active: bool,
    /// For conditional directives: whether the conditional's branch was
    /// entered; for non-conditional directives: equals `active`.
    pub taken: bool,
    /// 128-bit FNV-1a digest of the directive's source text `[start, end)`
    /// (or the destringized `_Pragma` string payload).
    pub digest: u128,
}

/// Canonical digest of a macro definition, independent of source locations
/// (WP-3994 exact-path macro-environment check).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct MacroDefDigest {
    /// Whether the macro is function-like (`#define F(...)`).
    pub is_function_like: bool,
    /// 128-bit FNV-1a digest of the macro's canonical signature and body
    /// (function-like, variadic, named-variadic, parameter names, replacement
    /// token kinds + spellings + leading-space flags, or builtin kind).
    pub digest: u128,
}

/// One macro definition/undefinition event recorded in execution order when
/// [`PpOptions::record_directives`] is enabled (covers built-in macros,
/// `<built-in>` / `<command line>` `-D`/`-U`, `#define`, `#undef`,
/// `#pragma pop_macro`, and header-unit macro imports).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ObservedMacroEvent {
    /// File-level expansion location where the change took effect
    /// (`Loc::INVALID` for initial built-in registration before any source).
    pub loc: Loc,
    /// Interned macro identifier name.
    pub name: Symbol,
    /// Active definition digest after this event (`None` when undefined).
    pub def: Option<MacroDefDigest>,
    /// Physical/source `(FileId, byte_offset)` where the macro name was
    /// defined, if user-defined in a source buffer.
    pub def_loc: Option<(FileId, u32)>,
}

/// One macro mention/expansion recorded when [`PpOptions::record_directives`]
/// is enabled, mapped to its outermost file-level expansion site so transitive
/// expansions inside macro bodies are attributed to their call site.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ObservedMacroUse {
    /// Outermost file-level expansion location (`sm.expansion_loc`).
    pub exp_loc: Loc,
    /// File containing `exp_loc`.
    pub file: FileId,
    /// Byte offset of `exp_loc` in `file`.
    pub offset: u32,
    /// Interned macro identifier name.
    pub name: Symbol,
}

/// Which position- or state-dependent builtin macro expanded: the exact range
/// of [`crate::Builtin::position_class`] excluding `Constant` (Rule C-pp).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum ObservedBuiltinMacroKind {
    /// `__LINE__`.
    Line,
    /// `__FILE__`.
    File,
    /// `__FILE_NAME__`.
    FileName,
    /// `__BASE_FILE__`.
    BaseFile,
    /// `__INCLUDE_LEVEL__`.
    IncludeLevel,
    /// `__COUNTER__`.
    Counter,
    /// `__TIMESTAMP__`.
    Timestamp,
    /// `__DATE__`.
    Date,
    /// `__TIME__`.
    Time,
}

impl ObservedBuiltinMacroKind {
    /// Converts a non-constant [`crate::BuiltinPositionClass`] into its
    /// observed-use kind (`None` for `Constant`).
    #[must_use]
    pub const fn from_position_class(c: crate::BuiltinPositionClass) -> Option<Self> {
        use crate::{
            BuiltinPositionClass as C, CoordinateBuiltinKind as K, StatefulBuiltinKind as S,
        };
        match c {
            C::Constant => None,
            C::Coordinate(K::Line) => Some(Self::Line),
            C::Coordinate(K::File) => Some(Self::File),
            C::Coordinate(K::FileName) => Some(Self::FileName),
            C::Coordinate(K::BaseFile) => Some(Self::BaseFile),
            C::Coordinate(K::IncludeLevel) => Some(Self::IncludeLevel),
            C::Stateful(S::Counter) => Some(Self::Counter),
            C::Stateful(S::Timestamp) => Some(Self::Timestamp),
            C::Stateful(S::Date) => Some(Self::Date),
            C::Stateful(S::Time) => Some(Self::Time),
        }
    }
}

/// One expansion of a non-`Constant` builtin macro recorded centrally in the
/// dispatcher when [`PpOptions::record_directives`] is enabled, mapped to its
/// outermost file-level expansion site alongside a 64-bit value digest
/// (spec/ast.md §4.3.3, Rule C-pp).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ObservedBuiltinMacroUse {
    /// Outermost file-level expansion location (`sm.expansion_loc`).
    pub exp_loc: Loc,
    /// File containing `exp_loc`.
    pub file: FileId,
    /// Byte offset of `exp_loc` in `file`.
    pub offset: u32,
    /// Which builtin macro expanded.
    pub kind: ObservedBuiltinMacroKind,
    /// 64-bit FNV-1a digest of the expanded token spelling produced by the builtin.
    pub value_digest: u64,
}

pub(crate) fn fnv1a_64(bytes: &[u8]) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut h = OFFSET;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(PRIME);
    }
    h
}

fn fnv1a_128(bytes: &[u8]) -> u128 {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let mut h = OFFSET;
    for &b in bytes {
        h ^= u128::from(b);
        h = h.wrapping_mul(PRIME);
    }
    h
}

/// One item of the preprocessed stream: a token, or an out-of-band event
/// at that point of the stream.
#[derive(Clone, Debug)]
pub enum PpItem {
    /// A fully macro-expanded token (phase 4 output).
    Token(Token),
    /// An event between tokens (pragma, file change, ...).
    Marker(Marker),
}

/// An out-of-band event in the token stream (what clang's `-E` printer
/// learns through callbacks and annotation tokens).
#[derive(Clone, Debug)]
pub enum Marker {
    /// A pragma the core did not consume (passed through to phase 7, or
    /// printed by `-E`).
    Pragma {
        /// How it was written.
        introducer: PragmaIntroducer,
        /// The `pragma` / `_Pragma` token.
        span: Span,
        /// Where the pragma starts: the `#` of a directive, the `_Pragma`
        /// token of an operator (clang's `PragmaIntroducer::Loc`).
        start: Loc,
        /// The `Eod` token's location (where clang diagnoses a missing token at
        /// the end of the pragma line, even after macro expansion).
        eod: Loc,
        /// The tokens after `pragma`, without the `Eod`: unexpanded, but
        /// for those clang's handlers expand (`omp` under `-E` only; `pack`,
        /// `comment`, `unused`, `clang attribute`, `clang optimize`, and the
        /// loop hints under [`crate::PpOptions::parser_pragmas`]).
        tokens: Vec<Token>,
    },
    /// `#pragma message` / `GCC warning` / `GCC error` (already diagnosed).
    PragmaMessage {
        /// The `message` / `warning` / `error` token.
        span: Span,
        /// `Some("GCC")` for the GCC forms.
        namespace: Option<String>,
        /// Which pragma.
        kind: PragmaMessageKind,
        /// The message, escapes resolved.
        text: String,
    },
    /// `#ident "text"` / `#sccs "text"`.
    Ident {
        /// The directive name.
        span: Span,
        /// The string literal as written.
        text: String,
    },
    /// Lexing moved to another file.
    FileChange(FileChange),
    /// A `module` / `import` directive ([cpp.module], [cpp.import]) starts
    /// here; its tokens (macro-expanded, starting with the `export` /
    /// `module` / `import` keyword) follow, ending with `;`.
    Module {
        /// The first token of the directive.
        span: Span,
        /// Starts with `export`.
        export: bool,
        /// An `import` (else a `module`) directive.
        import: bool,
        /// With modules enabled ([`crate::ModuleOptions`]): the directive,
        /// whose tokens were consumed (spec/modules.md §3). `None`: its
        /// tokens follow as text.
        directive: Option<crate::ModuleDirective>,
    },
    /// The tokens of imported unit `key` follow (spec/modules.md §3),
    /// up to the matching [`Marker::UnitEnd`].
    UnitBegin {
        /// The unit's key ([`crate::DirectiveKind::Import`]).
        key: String,
        /// A header unit.
        header: bool,
        /// The import's module or header name.
        span: Span,
        /// The carried constant results of a kind-2 module file
        /// (spec/modules.md §11.11).
        carried: Option<Rc<crate::bmi::CarriedSection>>,
        /// The unit's declaration image (spec/modules.md §11.11 "Part
        /// 2a"): the unit has no tokens, and [`Marker::UnitEnd`] follows.
        image: Option<Rc<crate::bmi::ImageSection>>,
    },
    /// The tokens of imported unit `key` ended.
    UnitEnd {
        /// The unit's key.
        key: String,
        /// The unit's declaration image, built after its preamble's
        /// tokens (S6, spec/modules.md §11.11 "Imports, partitions and
        /// using-declarations"), and the import's span.
        image: Option<(Rc<crate::bmi::ImageSection>, Span)>,
    },
    /// An `#embed` directive ([cpp.embed]) produced the tokens that follow:
    /// its `prefix`, the bytes (see [`Preprocessor::is_embed_byte`]) and its
    /// `suffix` (or its `if_empty` tokens).
    Embed {
        /// The `embed` directive-name token.
        span: Span,
    },
    /// `-dD` ([`crate::PpOptions::dump_defines`]): a macro was defined
    /// (by `#define`, including the predefines buffer's).
    Define {
        /// The macro.
        def: Arc<MacroDef>,
    },
    /// `-dD`: `#undef` of `name`.
    Undef {
        /// The macro name token.
        span: Span,
        /// Its name.
        name: Symbol,
    },
    /// `-dI` ([`crate::PpOptions::dump_includes`]): an inclusion
    /// directive, queued before the included file's tokens (also when
    /// the file is skipped or not found).
    Include {
        /// The directive-name token (`include`, `include_next`, `import`).
        span: Span,
        /// The directive name.
        directive: &'static str,
        /// The header name without its delimiters.
        name: String,
        /// `<...>` (else `"..."`).
        angled: bool,
    },
}

/// One open `#if` group.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cond {
    /// The `#if` / `#ifdef` / `#ifndef` directive name.
    pub(crate) span: Span,
    /// Some group of this conditional was (or is being) included.
    pub(crate) found_non_skip: bool,
    /// `#else` was seen.
    pub(crate) found_else: bool,
    /// The whole conditional is inside a skipped group.
    pub(crate) was_skipping: bool,
    /// While recording: the conditional's latest row in the preprocessing
    /// record (`u32::MAX`: none).
    pub(crate) rec: u32,
    /// While recording in `Full` scope: active provenance scope ID pushed by
    /// this conditional branch (`0`: none, WP-5182).
    pub(crate) scope: u32,
}

/// One positive `__has_include` / `__has_include_next` check with a literal
/// header-name operand and its exact search start (WP-5183).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IncludeGuardAtom {
    /// `true` for `__has_include_next`, `false` for `__has_include`.
    pub(crate) next: bool,
    /// Exact spelled header-name operand with delimiters (`<...>` or `"..."`).
    pub(crate) written: Box<str>,
    /// Physical file containing the check ([`Preprocessor::includer`]).
    pub(crate) includer: Option<FileId>,
    /// For `__has_include_next`: the includer file's search-directory index
    /// ([`FileFrame::lookup`]). `None` for `__has_include` or primary/relative.
    pub(crate) lookup_from: Option<u32>,
}

/// Local Boolean `__has_include*` guard requirements carried by one open
/// conditional directive in a file (WP-5183).
#[derive(Clone, Debug, Default)]
pub(crate) struct CondGuards {
    /// Atoms proven required for all earlier branches of this conditional to
    /// evaluate false (`Union_{j < k} F(E_j)`).
    pub(crate) prior_false: Vec<IncludeGuardAtom>,
    /// Atoms proven required for the current branch's condition to evaluate
    /// true (`T(E_k)`).
    pub(crate) current_required: Vec<IncludeGuardAtom>,
    /// Atoms proven required for the current branch's condition to evaluate
    /// false (`F(E_k)`), folded into `prior_false` when advancing to
    /// `#elif`/`#else`.
    pub(crate) current_false: Vec<IncludeGuardAtom>,
}

impl CondGuards {
    pub(crate) fn from_parts(
        prior_false: Vec<IncludeGuardAtom>,
        current_required: Vec<IncludeGuardAtom>,
        current_false: Vec<IncludeGuardAtom>,
    ) -> Option<Box<Self>> {
        if prior_false.is_empty() && current_required.is_empty() && current_false.is_empty() {
            None
        } else {
            Some(Box::new(Self { prior_false, current_required, current_false }))
        }
    }
}

/// The include-guard detector of one file (clang `MultipleIncludeOpt`):
/// a file whose only tokens are inside a top-level `#ifndef X` /
/// `#if !defined(X)` group is skipped when re-included while `X` is
/// defined.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MiOpt {
    /// Tokens were read outside the candidate guard.
    pub(crate) read_any: bool,
    /// The candidate controlling macro.
    pub(crate) the_macro: Option<Symbol>,
    /// While recording: the preprocessing record's row of the candidate's
    /// opener (meaningful while `the_macro` is set).
    pub(crate) the_cond: u32,
}

impl MiOpt {
    /// Any token (directive tokens included) was lexed.
    pub(crate) fn read_token(&mut self) {
        self.read_any = true;
    }

    /// A conditional other than the guard at the top level.
    pub(crate) fn invalidate(&mut self) {
        self.read_any = true;
        self.the_macro = None;
    }

    /// A top-level `#ifndef m` with nothing before it; `rec` its row in
    /// the preprocessing record.
    pub(crate) fn enter_ifndef(&mut self, m: Symbol, rec: u32) {
        self.read_any = true;
        if self.the_macro.is_some() {
            self.invalidate();
        } else {
            self.the_macro = Some(m);
            self.the_cond = rec;
        }
    }

    /// The top-level `#endif`.
    pub(crate) fn exit_top_level(&mut self) {
        if self.the_macro.is_some() {
            self.read_any = false;
        } else {
            self.invalidate();
        }
    }

    /// The controlling macro, at the end of the file.
    pub(crate) fn controlling_macro(self) -> Option<Symbol> {
        if self.read_any { None } else { self.the_macro }
    }
}

/// Where to start an `#include_next` lookup in a header replay's log.
#[derive(Clone, Copy)]
pub(crate) enum ReplayLookup {
    Live,
    Recorded(Option<u32>),
}

/// A buffer being lexed.
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct FileFrame<'a> {
    pub(crate) lx: Lexer<'a>,
    pub(crate) file: FileId,
    /// Location of byte 0 of this inclusion of `file`: the buffer's own
    /// range for the main file and virtual buffers, a fresh
    /// `SourceManager::add_inclusion` range for an `#include`d file.
    pub(crate) base: Loc,
    /// Tokens lexed ahead (by the `(` lookahead), last = next.
    pub(crate) back: Vec<Token>,
    /// Start-of-line / leading-space flags propagated from an ended macro
    /// expansion, `ORed` into the next token.
    pub(crate) pend: TokFlags,
    pub(crate) conds: Vec<Cond>,
    /// Local Boolean `__has_include*` guard sets, in lockstep with `conds`
    /// (`None` when the conditional carries no proven guard; WP-5183).
    pub(crate) cond_guards: Vec<Option<Box<CondGuards>>>,
    /// Search-path index the file was found at (for `#include_next`).
    pub(crate) lookup: Option<u32>,
    /// The producer's index for the same include in its recorded unit.
    pub(crate) replay_lookup: ReplayLookup,
    pub(crate) system: bool,
    /// An `extern "C"` system header (implies `system`).
    pub(crate) extern_c: bool,
    /// Line markers with flag 1 not yet closed by flag 2 in this file
    /// (clang's presumed include stack, as far as it is checked).
    pub(crate) marker_depth: u32,
    /// Include-guard detection.
    pub(crate) mi: MiOpt,
    /// The file of an imported unit: the importer's saved state.
    pub(crate) unit: Option<Box<crate::modules::UnitSave>>,
    /// An `#include`d file whose `-ftime-trace` `Source` span is open
    /// (ended when the frame pops; spec/driver.md "Time trace").
    pub(crate) traced: bool,
    /// An imported unit's main file read only up to its declaration
    /// image's preamble (spec/modules.md §11.11 "Imports, partitions and
    /// using-declarations"): decided at the preamble's end.
    pub(crate) image_stop: Option<Box<crate::modules::ImageStop>>,
    /// The image the unit ends with, once the preamble's end accepted it.
    pub(crate) image_done: Option<(Rc<crate::bmi::ImageSection>, Span)>,
    /// While recording: this inclusion's row in the preprocessing record
    /// (`u32::MAX`: the main file, the predefines, not recording).
    pub(crate) rec_inc: u32,
    /// Entered via `-include` or `-imacros`, or transitively `#include`d
    /// from one (WP-3971). Controls [`crate::DefSource::ForcedInclude`].
    pub(crate) forced_include: bool,
    /// Base provenance inherited by every directive, conditional, inclusion,
    /// `#pragma once`, `push_macro`/`pop_macro`, and skipped macro inside this
    /// file (HIGH-B, WP-3963/WP-3971): `CMDLINE` inside `-include`/`-imacros`
    /// files, and the entering `#include`'s transitive provenance for any
    /// included file (e.g. `#include "g.h"` inside `#ifdef CMD` propagates
    /// `CMDLINE` into `g.h` and transitively into files `g.h` includes).
    pub(crate) base_prov: crate::record::Provenance,
    /// While recording in `Full` scope: active provenance scope ID pushed when
    /// entering this file frame (`0`: none, WP-5182).
    pub(crate) scope: u32,
    /// Shadow preprocessing's instance bits (`crate::shadow::F_*`; 0
    /// when off).
    pub(crate) sh: u8,
}

/// A macro expansion or a token stream being read.
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct MacroFrame {
    pub(crate) toks: Vec<PpTok>,
    pub(crate) idx: usize,
    /// The macro (`None` for a token stream: pre-expanded argument, pushed
    /// back tokens).
    pub(crate) def: Option<Arc<MacroDef>>,
    pub(crate) at_sol: bool,
    pub(crate) has_ls: bool,
    /// The expansion ended with an empty argument preceded by whitespace.
    pub(crate) next_gets_space: bool,
    /// Base of the expansion entry of the replacement list.
    pub(crate) exp_base: Option<Loc>,
    /// The invocation range.
    pub(crate) exp: Span,
    /// The macro-name token of the invocation.
    pub(crate) name_span: Span,
    /// Identifiers from this stream are never macro-expanded.
    pub(crate) no_expand: bool,
    /// While recording in `Full` scope: this macro frame holds a reference on
    /// `Preprocessor::rec_scratch_depth` (WP-3894).
    pub(crate) rec_scratch: bool,
    /// The preprocessing record's expansion this frame holds the result
    /// (or a pre-expanded argument) of (`u32::MAX`: none or not recording).
    pub(crate) rec: u32,
}

pub(crate) enum Frame<'a> {
    File(Box<FileFrame<'a>>),
    Macro(MacroFrame),
}

/// Pre-interned identifiers.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Syms {
    pub(crate) defined: Symbol,
    pub(crate) va_args: Symbol,
    pub(crate) va_opt: Symbol,
    pub(crate) module: Symbol,
    pub(crate) import: Symbol,
    pub(crate) export: Symbol,
}

/// The preprocessor (translation phase 4, [cpp]).
///
/// Produces fully macro-expanded tokens with [`Preprocessor::next`]. Token
/// spans of expanded tokens are macro locations: the source manager maps
/// them to their spelling (in the `#define`, the argument, or the scratch
/// buffer) and to their expansion (the invocation).
#[allow(clippy::struct_excessive_bools)]
pub struct Preprocessor<'a, 'd> {
    pub(crate) sm: &'a SourceManager,
    pub(crate) diags: &'d DiagEngine<'a>,
    pub(crate) interner: &'a Interner,
    pub(crate) opts: PpOptions,
    pub(crate) lex_opts: LexOptions,
    pub(crate) macros: MacroTable,
    pub(crate) frames: Vec<Frame<'a>>,
    pub(crate) resolver: Box<dyn IncludeResolver + 'd>,
    pub(crate) evaluator: Option<Box<dyn IfEvaluator + 'd>>,
    /// The evaluator of an expression nested in one `evaluator` is
    /// running ([`IfEvaluator::nested`]).
    pub(crate) nested_eval: IfEval,
    pub(crate) features: Box<dyn FeatureQueries + 'd>,
    pub(crate) callbacks: Box<dyn PpCallbacks + 'd>,
    /// How many observers `callbacks` holds (0: [`NoCallbacks`]; 2 or
    /// more: a [`Chain`]).
    pub(crate) observers: u32,
    pub(crate) markers: VecDeque<Marker>,
    /// A token lexed while markers were queued (returned after them).
    pub(crate) pending: Option<Token>,
    /// Scratch buffers: one virtual buffer per distinct string.
    pub(crate) scratch: FxHashMap<Box<str>, FileId>,
    /// Recycled token buffers.
    pub(crate) pool: Vec<Vec<PpTok>>,
    /// Spare `bounds` / `pre` vectors of macro arguments (see `read_args`).
    pub(crate) arg_pool: Vec<crate::expand::ArgVecs>,
    pub(crate) syms: Syms,
    /// Directive-name classification by symbol.
    pub(crate) dirs: crate::directive::DirTable,
    /// The `#pragma clang fp eval_method` whose scope the parser is in
    /// (clang `Preprocessor::getLastFPEvalPragmaLocation`): set and
    /// restored by the parser; `__FLT_EVAL_METHOD__` is an error there.
    pub(crate) fp_eval_pragma: Option<Loc>,
    pub(crate) counter: u32,
    pub(crate) once_files: FxHashSet<FileId>,
    /// Files with a detected include guard, and its macro.
    pub(crate) guards: FxHashMap<FileId, Symbol>,
    /// The `X` of a `#if !defined(X)` just evaluated by `eval_if`.
    pub(crate) if_ndef: Option<Symbol>,
    /// Monotonic count of macro/builtin expansions in this run, used to detect
    /// macro-form operands inside `__has_include*` regardless of record scope
    /// (WP-5183).
    pub(crate) macro_exp_count: u64,
    /// Distinct literal-operand `__has_include*` atoms seen during the active
    /// `eval_if` (capped at 64; empty outside `eval_if`; WP-5183).
    pub(crate) if_guard_atoms: Vec<IncludeGuardAtom>,
    /// Maps each builtin result token `Loc` produced by `__has_include*` during
    /// the active `eval_if` to its bit index in `if_guard_atoms` (WP-5183).
    pub(crate) if_guard_locs: Vec<(Loc, u8)>,
    /// `(must_true, must_false)` guard atoms proven by the `eval_if` that just
    /// finished; taken immediately by `do_if` / `skipped_elif` (WP-5183).
    pub(crate) if_guard_result: Option<(Vec<IncludeGuardAtom>, Vec<IncludeGuardAtom>)>,
    pub(crate) poisoned: SymMap<Span>,
    pub(crate) pushed: SymMap<Vec<Option<Arc<MacroDef>>>>,
    pub(crate) entered: FxHashSet<FileId>,
    /// Files entered in the current translation unit (and any imported header
    /// units, but isolated from named modules): consulted by `#import` so that
    /// named-module isolation does not alter [`Self::was_entered`] (WP-3863).
    pub(crate) import_entered: FxHashSet<FileId>,
    /// `-fkiln-source-path-style=gcc`: whether each directory a header was
    /// looked up relative to its includer in is a system one, by its GCC
    /// spelling (libcpp `make_cpp_dir`'s `dir_hash`: the first lookup in a
    /// directory fixes it; `directive.rs` `record_gcc_file_name`).
    pub(crate) gcc_dirs: FxHashMap<Box<str>, bool>,
    pub(crate) include_depth: u32,
    /// An `#include` hit the depth limit (clang
    /// `HasReachedMaxIncludeDepth`): from then on a file already entered
    /// is not re-entered, so an include cycle with two back edges ends
    /// instead of walking every path to the limit.
    pub(crate) include_limit_reached: bool,
    /// An `-imacros` file is being read (`#__include_macros`): every
    /// token up to the next `##` is discarded, and so are the pragmas the
    /// parser would see (clang `HandleIncludeMacrosDirective`).
    pub(crate) imacros_discard: bool,
    /// The first directive's `#` in the current unit's own file, and
    /// whether a directive that P3868R1 does not allow before a module
    /// directive was seen there (`note_unit_directive`).
    pub(crate) unit_first_hash: Option<Loc>,
    pub(crate) unit_pre_directive: bool,
    pub(crate) main_file: Option<FileId>,
    /// Lex without macro expansion (clang `DisableMacroExpansion`).
    pub(crate) disable_expand: bool,
    /// Reading the arguments of this macro (name, name token).
    pub(crate) in_args: Option<(Symbol, Span)>,
    /// Pre-expanding a macro argument ([cpp.subst]/1).
    pub(crate) arg_preexpand: u32,
    /// Evaluating a `#if` / `#elif` expression.
    pub(crate) parsing_if: bool,
    /// `__VA_ARGS__` / `__VA_OPT__` are allowed (variadic `#define` body).
    pub(crate) va_scope: bool,
    pub(crate) date_time: Option<(String, String)>,
    /// The zone of `__TIMESTAMP__`, read at its first use.
    pub(crate) time_zone: Option<crate::localtime::TimeZone>,
    /// Files in which `__TIMESTAMP__` was expanded during this run, along with
    /// the unquoted spelling emitted (deduplicated).
    pub(crate) timestamp_expansions: Vec<(FileId, String)>,
    /// Preprocessor-observed `#` directives (active and skipped) and
    /// `_Pragma(...)` operators in execution order when
    /// [`PpOptions::record_directives`] is enabled.
    pub(crate) observed_directives: Vec<ObservedDirective>,
    /// Pending `#` directive currently being read (`(hash_loc, kind, active)`),
    /// finalized in [`Self::finish_directive`].
    pub(crate) pending_dir_obs: Option<(Loc, ObservedDirectiveKind, bool)>,
    /// Optional expanded-token digest override for pragmas whose operands are
    /// macro-expanded (`#pragma clang attribute`, `#pragma omp`, loop hints).
    pub(crate) pending_dir_digest_override: Option<u128>,
    /// Macro definition/undefinition events recorded in execution order when
    /// [`PpOptions::record_directives`] is enabled (WP-3994).
    pub(crate) observed_macro_events: Vec<ObservedMacroEvent>,
    /// Macro mention/expansion uses (direct + transitive) recorded when
    /// [`PpOptions::record_directives`] is enabled (WP-3994).
    pub(crate) observed_macro_uses: Vec<ObservedMacroUse>,
    /// `__COUNTER__`, `__LINE__`, `__FILE__`, and `__BASE_FILE__` expansions
    /// recorded in execution order when [`PpOptions::record_directives`] is
    /// enabled (WP-3994).
    pub(crate) observed_builtin_uses: Vec<ObservedBuiltinMacroUse>,
    /// Reused buffer for token pasting.
    pub(crate) paste_buf: String,
    /// A directive line is being read (the lexer yields `Eod`).
    pub(crate) in_directive: bool,
    /// The directive's `Eod`, once read: returned again for every
    /// further read until the directive is finished.
    pub(crate) dir_eod: Option<Token>,
    /// Lexer diagnostics are dropped (skipped groups).
    pub(crate) quiet_lex: bool,
    /// The `#` of the directive being handled: where a group skipped
    /// by it starts ([`crate::PpCallbacks::source_range_skipped`]).
    pub(crate) dir_hash: Loc,
    /// While recording (`Full`): kind of the active `#`-directive line (`None`
    /// for skipped-group directives, asm passthroughs, and module directives).
    pub(crate) dir_kind: Option<crate::record::DirLineKind>,
    /// While recording (`Full`): the directive line held text that was parsed
    /// and not used (discarded left-over tokens, or `#pragma clang
    /// deprecated`/`final`/`restrict_expansion`).
    pub(crate) dir_unused_text: bool,
    /// While recording (`Full`): `#if` / `#elif` / `#embed` parsed an operand
    /// without evaluating or using it.
    pub(crate) dir_unevaluated: bool,
    /// While recording (`Full`): disposition of the current `#pragma` or
    /// `_Pragma(...)`.
    pub(crate) dir_pragma_disp: crate::record::PragmaDisposition,
    /// While recording (`Full`): treat any non-comment token left unread before
    /// `Eod` as unused text (`push_macro`, `pop_macro`, `diagnostic`, ...).
    pub(crate) dir_check_trailing: bool,
    /// While recording (`Full`): first token of the module/import directive
    /// being read when its tokens are not delivered in `runs` (`INVALID`: none).
    pub(crate) mod_dir_start: Loc,
    /// While recording (`Full`): tokens between the module/header name and `;`
    /// were skipped unparsed.
    pub(crate) mod_dir_has_attrs: bool,
    /// Depth of `#pragma GCC/clang diagnostic push` (for "cannot pop").
    pub(crate) diag_pushes: u32,
    /// Scratch buffers holding `#embed` byte spellings.
    pub(crate) embed_bufs: FxHashSet<FileId>,
    /// Attribute-macro definition history (see [`crate::AttrMacro`]).
    pub(crate) attr_macros: Vec<crate::AttrMacro>,
    /// Index into `attr_macros` of each macro whose attribute-macro
    /// definition is in effect (its `end` is invalid), so a `#define` or
    /// `#undef` finds it in O(1) instead of scanning the history (WP-487).
    pub(crate) attr_live: SymMap<usize>,
    pub(crate) attr_macro_gen: u32,
    /// clang's `CommentHandler` ([`Preprocessor::set_comment_handler`]).
    pub(crate) comment_handler: Option<Box<dyn FnMut(Span) + 'd>>,
    /// Modules enabled ([`PpOptions::modules`]).
    pub(crate) modules: Option<Box<crate::modules::ModState>>,
    /// The main file has a line starting with `module`, `import` or
    /// `export` ([`Preprocessor::module_lines`]).
    pub(crate) module_lines: bool,
    /// With the declaration image on (`-fkiln-bmi-image`): the
    /// identifiers that reached the parser at global namespace scope, for
    /// the image gate (spec/modules.md §11.11, "ODR merging").
    pub(crate) name_gate: Option<Box<crate::name_gate::NameGate>>,
    /// The main file's predefines buffer (`<built-in>`).
    pub(crate) predef_file: Option<FileId>,
    /// The preprocessor-state record's hooks (spec/pp.md §13).
    pub(crate) state_hooks: Option<Box<crate::state::StateHooks>>,
    /// The preprocessing record ([`PpOptions::pp_record`], spec/pp.md
    /// "Preprocessing record").
    pub(crate) record: Option<Box<crate::record::PpRecord>>,
    /// Directive starts for namespace-view text checks, enabled before
    /// parsing a fresh unit. This index is transient.
    pub(crate) directive_sites: Option<Vec<Loc>>,
    /// Macro-state and expansion evidence for namespace views.
    pub(crate) macro_history: Option<Box<crate::macro_history::Recorder>>,
    /// While recording: the expansion whose tokens are being made (pasted,
    /// stringized, a builtin's result), `u32::MAX` for none.
    pub(crate) rec_cur: u32,
    /// While recording: a builtin being expanded and its parent, entered
    /// when it produces its result.
    pub(crate) rec_builtin: Option<(Arc<MacroDef>, u32)>,
    /// While recording: the `_Pragma` expansion whose pragma runs
    /// (`u32::MAX`: a `#pragma`, or none).
    pub(crate) rec_pragma: u32,
    /// While recording in `Full` scope: active nesting depth of outermost
    /// macro expansions / `#pragma push_macro`/`pop_macro` scopes sharing
    /// `Stage3::scratch_left` / `Stage3::scratch_active` (0 when recording is
    /// off or outside any such scope; WP-3894).
    pub(crate) rec_scratch_depth: u32,
    /// The `Eod` location of the directive finished last (its logical
    /// line's newline, or the end of the file).
    pub(crate) dir_end: Loc,
    /// While recording (`Full`): the start of the line of the directive
    /// being read, recorded with its end when it finishes (invalid: none).
    pub(crate) rec_dir_start: Loc,
    /// While recording: the inclusion row of the directive being read,
    /// whose end is set when it finishes (`u32::MAX`: none), and the
    /// expansion count before its operand was expanded (`u32::MAX`: none or
    /// `Structure` scope).
    pub(crate) rec_inc: u32,
    pub(crate) rec_inc_exp0: u32,
    /// While recording: the first token of the module or import directive
    /// being read, and the header-unit import row it made (`u32::MAX`).
    pub(crate) rec_import_at: Loc,
    pub(crate) rec_hu: u32,
    /// The builtin-macro literal table ([`PpOptions::builtin_literals`],
    /// WP-2821): the macro location of each token a builtin macro made
    /// (or `##` or `#` made from one), with the builtin. `None` when off.
    pub(crate) builtin_lits: Option<Box<FxHashMap<Loc, crate::Builtin>>>,
    /// Shadow preprocessing's state ([`PpOptions::shadow`]; `None` when
    /// off).
    pub(crate) shadow: Option<Box<crate::shadow::ShadowState>>,
}

impl std::fmt::Debug for Preprocessor<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Preprocessor")
            .field("macros", &self.macros.len())
            .field("depth", &self.frames.len())
            .finish_non_exhaustive()
    }
}

impl<'a, 'd> Preprocessor<'a, 'd> {
    /// A preprocessor with no main file yet. Builtin macros are defined
    /// now; predefines and `-D` / `-U` are applied by
    /// [`enter_main_file`](Self::enter_main_file).
    #[allow(clippy::too_many_lines)]
    pub fn new(
        sm: &'a SourceManager,
        diags: &'d DiagEngine<'a>,
        interner: &'a Interner,
        opts: PpOptions,
    ) -> Self {
        let lex_opts = opts.lex_options();
        let mut pp = Preprocessor {
            sm,
            diags,
            interner,
            opts,
            lex_opts,
            macros: MacroTable::default(),
            frames: Vec::new(),
            resolver: Box::new(NoIncludes),
            evaluator: Some(Box::new(IfEval::default())),
            nested_eval: IfEval::default(),
            features: Box::new(NoFeatures),
            callbacks: Box::new(NoCallbacks),
            observers: 0,
            markers: VecDeque::new(),
            pending: None,
            scratch: FxHashMap::default(),
            pool: Vec::new(),
            arg_pool: Vec::new(),
            syms: Syms {
                defined: interner.intern("defined"),
                va_args: interner.intern("__VA_ARGS__"),
                va_opt: interner.intern("__VA_OPT__"),
                module: interner.intern("module"),
                import: interner.intern("import"),
                export: interner.intern("export"),
            },
            dirs: crate::directive::DirTable::new(interner),
            counter: 0,
            fp_eval_pragma: None,
            once_files: FxHashSet::default(),
            guards: FxHashMap::default(),
            if_ndef: None,
            macro_exp_count: 0,
            if_guard_atoms: Vec::new(),
            if_guard_locs: Vec::new(),
            if_guard_result: None,
            poisoned: SymMap::default(),
            pushed: SymMap::default(),
            entered: FxHashSet::default(),
            import_entered: FxHashSet::default(),
            gcc_dirs: FxHashMap::default(),
            include_depth: 0,
            include_limit_reached: false,
            imacros_discard: false,
            unit_first_hash: None,
            unit_pre_directive: false,
            main_file: None,
            disable_expand: false,
            in_args: None,
            arg_preexpand: 0,
            parsing_if: false,
            va_scope: false,
            date_time: None,
            time_zone: None,
            timestamp_expansions: Vec::new(),
            observed_directives: Vec::new(),
            pending_dir_obs: None,
            pending_dir_digest_override: None,
            observed_macro_events: Vec::new(),
            observed_macro_uses: Vec::new(),
            observed_builtin_uses: Vec::new(),
            paste_buf: String::new(),
            in_directive: false,
            dir_eod: None,
            quiet_lex: false,
            dir_hash: Loc::default(),
            dir_kind: None,
            dir_unused_text: false,
            dir_unevaluated: false,
            dir_pragma_disp: crate::record::PragmaDisposition::None,
            dir_check_trailing: false,
            mod_dir_start: Loc::INVALID,
            mod_dir_has_attrs: false,
            diag_pushes: 0,
            embed_bufs: FxHashSet::default(),
            attr_macros: Vec::new(),
            attr_live: SymMap::default(),
            attr_macro_gen: 0,
            comment_handler: None,
            modules: None,
            module_lines: false,
            name_gate: None,
            predef_file: None,
            state_hooks: None,
            record: None,
            directive_sites: None,
            macro_history: None,
            rec_cur: u32::MAX,
            rec_builtin: None,
            rec_pragma: u32::MAX,
            rec_scratch_depth: 0,
            dir_end: Loc::INVALID,
            rec_dir_start: Loc::INVALID,
            rec_inc: u32::MAX,
            rec_inc_exp0: u32::MAX,
            rec_import_at: Loc::INVALID,
            rec_hu: u32::MAX,
            builtin_lits: None,
            shadow: None,
        };
        crate::shadow::force_record(&mut pp.opts);
        if pp.opts.builtin_literals {
            pp.builtin_lits = Some(Box::default());
        }
        if pp.opts.pp_record {
            pp.record = Some(Box::new(crate::record::PpRecord::new(
                pp.syms.va_opt,
                pp.opts.pp_record_scope,
            )));
        }
        pp.modules = pp.opts.modules.clone().map(|o| Box::new(crate::modules::ModState::new(o)));
        if pp.modules.as_ref().is_some_and(|m| m.opts.image) {
            pp.name_gate = Some(Box::new(crate::name_gate::NameGate::new(pp.interner)));
        }
        pp.define_builtins();
        pp.shadow_start();
        pp
    }

    /// Installs the `#include` / `#embed` / `__has_include` resolver
    /// (default: [`NoIncludes`]).
    pub fn set_include_resolver(&mut self, r: Box<dyn IncludeResolver + 'd>) {
        if let Some(rec) = self.record.as_deref_mut() {
            rec.set_skipped_include_lookup(r.skipped_include_lookup());
        }
        self.resolver = r;
    }

    /// Collects preprocessing directive sites for namespace-view text
    /// checks, including skipped directives and executed pragma operators.
    #[doc(hidden)]
    pub fn record_directive_sites(&mut self) {
        self.directive_sites = Some(Vec::new());
        self.record_macro_history();
    }

    /// Takes the recorded directive sites. They are not snapshot data.
    #[doc(hidden)]
    pub fn take_directive_sites(&mut self) -> Option<Vec<Loc>> {
        self.directive_sites.take()
    }

    /// The lookups the resolver recorded so far, if it records them
    /// (WP-1403, spec/pp.md "Lookup log").
    pub fn take_lookup_log(&mut self) -> Option<crate::LookupLog> {
        self.resolver.take_lookup_log()
    }

    /// Installs the `#if` evaluator (default: [`IfEval::default`], the
    /// x86-64 Linux character types).
    pub fn set_if_evaluator(&mut self, e: Box<dyn IfEvaluator + 'd>) {
        self.nested_eval = e.nested();
        self.evaluator = Some(e);
    }

    /// Installs the feature-query hook (default: [`NoFeatures`]).
    pub fn set_feature_queries(&mut self, f: Box<dyn FeatureQueries + 'd>) {
        self.features = f;
    }

    /// Installs a comment handler (clang `Preprocessor::addCommentHandler`,
    /// the hook `-verify` reads its directives through): it is called with
    /// the span of every comment the preprocessor lexes in normal mode, in
    /// source order, including comments on directive lines and in
    /// included files, but not comments in skipped conditional groups or
    /// in the discarded text of `#error` / `#warning` (clang lexes those
    /// raw). Applies to files already entered.
    pub fn set_comment_handler(&mut self, h: Box<dyn FnMut(Span) + 'd>) {
        self.comment_handler = Some(h);
        for f in &mut self.frames {
            if let Frame::File(f) = f {
                f.lx.set_record_comments(true);
            }
        }
    }

    /// Installs observer callbacks (default: [`NoCallbacks`]), replacing
    /// every observer installed before.
    pub fn set_callbacks(&mut self, c: Box<dyn PpCallbacks + 'd>) {
        self.callbacks = c;
        self.observers = 1;
    }

    /// Adds an observer after those installed: every event goes to each
    /// observer in registration order (spec/pp.md "`PpCallbacks`"). With
    /// one observer the preprocessor calls it directly, as
    /// [`Self::set_callbacks`] does.
    pub fn add_callbacks(&mut self, c: Box<dyn PpCallbacks + 'd>) {
        self.callbacks = if self.observers == 0 {
            c
        } else {
            let prev = std::mem::replace(&mut self.callbacks, Box::new(NoCallbacks));
            Box::new(Chain(prev, c))
        };
        self.observers += 1;
    }

    /// The installed callbacks (all observers, called in order).
    pub fn callbacks(&mut self) -> &mut dyn PpCallbacks {
        &mut *self.callbacks
    }

    /// The macro table.
    pub fn macros(&self) -> &MacroTable {
        &self.macros
    }

    /// The operand of the first active poison pragma for this identifier.
    pub fn poisoned_at(&self, name: Symbol) -> Option<Loc> {
        self.poisoned.get(&name).map(|span| span.lo)
    }

    /// Active poison pragmas by identifier and first operand location.
    pub fn poisoned_identifiers(&self) -> impl Iterator<Item = (Symbol, Loc)> + '_ {
        self.poisoned.iter().map(|(&name, span)| (name, span.lo))
    }

    /// The source manager.
    pub fn source_manager(&self) -> &'a SourceManager {
        self.sm
    }

    /// The `#pragma clang fp eval_method` in effect, if any
    /// ([`Self::set_fp_eval_pragma`]).
    pub fn fp_eval_pragma(&self) -> Option<Loc> {
        self.fp_eval_pragma
    }

    /// Enters (`Some`: the pragma's location) or leaves the scope of a
    /// `#pragma clang fp eval_method` (clang
    /// `Preprocessor::setCurrentFPEvalMethod`, called by sema).
    pub fn set_fp_eval_pragma(&mut self, at: Option<Loc>) {
        self.fp_eval_pragma = at;
    }

    /// The identifier interner.
    pub fn interner(&self) -> &'a Interner {
        self.interner
    }

    /// The options.
    pub fn options(&self) -> &PpOptions {
        &self.opts
    }

    /// The lexer options derived from the options.
    pub fn lex_options(&self) -> &LexOptions {
        &self.lex_opts
    }

    /// The predefines buffer (`<built-in>`), once the main file is
    /// entered.
    #[must_use]
    pub fn predefines_file(&self) -> Option<FileId> {
        self.predef_file
    }

    /// Whether `file` was entered (lexed as the main file, an `-include`,
    /// or by an `#include` / `#import` / `import` of a header): a file
    /// that header search only found, for `__has_include`, was not.
    pub fn was_entered(&self, file: FileId) -> bool {
        self.entered.contains(&file)
    }

    /// The main source file, once entered.
    pub fn main_file(&self) -> Option<FileId> {
        self.main_file
    }

    /// The preprocessing record, if [`PpOptions::pp_record`] is set
    /// (spec/pp.md "Preprocessing record").
    pub fn record(&self) -> Option<&crate::record::PpRecord> {
        self.record.as_deref()
    }

    /// Notes in the record that the consumer stopped reading tokens before
    /// the end of the input ([`PpRecord::stopped_early`](crate::record::PpRecord::stopped_early);
    /// the parser calls it when a fatal error ends its token stream,
    /// WP-5422). Nothing without a record.
    pub fn note_stopped_early(&self) {
        if let Some(r) = self.record.as_deref() {
            r.mark_stopped_early();
        }
    }

    /// Notes in the record that the consumer discarded one or more delivered
    /// tokens ([`PpRecord::client_discarded`](crate::record::PpRecord::client_discarded),
    /// WP-5533). Nothing without a record.
    pub fn note_client_discarded(&self) {
        if let Some(r) = self.record.as_deref() {
            r.note_client_discarded();
        }
    }

    /// Records a bounded file byte range `[lo, end)` of delivered tokens that
    /// the consumer skipped unparsed on valid code
    /// ([`PpRecord::client_skipped`](crate::record::PpRecord::client_skipped),
    /// WP-5533). Nothing without a full record.
    pub fn note_client_skipped(&mut self, lo: Loc, end: Loc) {
        if let Some(r) = self.record.as_deref_mut() {
            r.note_client_skipped(lo, end);
        }
    }

    /// Takes the preprocessing record out of the preprocessor, for a
    /// client that keeps it after the preprocessor is gone (to answer
    /// `written_range` and the other queries). Recording stops: from then
    /// on [`Self::record`] is `None` and nothing more is recorded. `None`
    /// when recording was off or the record was already taken.
    pub fn take_record(&mut self) -> Option<Box<crate::record::PpRecord>> {
        self.record.take()
    }

    /// True when recording in [`crate::PpRecordScope::Full`] scope (macro and
    /// stage-3 tables active).
    #[inline]
    pub(crate) fn rec_full(&self) -> bool {
        self.record.as_deref().is_some_and(crate::record::PpRecord::is_full)
    }

    /// The `(__DATE__, __TIME__)` spellings observed during this run, if either
    /// builtin was expanded (or `None` if neither was expanded).
    pub fn date_time(&self) -> Option<&(String, String)> {
        self.date_time.as_ref()
    }

    /// Files in which `__TIMESTAMP__` was expanded during this run, paired with
    /// the unquoted spelling emitted (deduplicated).
    pub fn timestamp_expansions(&self) -> &[(FileId, String)] {
        &self.timestamp_expansions
    }

    /// Preprocessor-observed `#` directives (both active and inside skipped
    /// conditional groups) and `_Pragma(...)` operators in execution order,
    /// recorded when [`PpOptions::record_directives`] is enabled.
    pub fn observed_directives(&self) -> &[ObservedDirective] {
        &self.observed_directives
    }

    /// Macro definition/undefinition events in execution order, recorded when
    /// [`PpOptions::record_directives`] is enabled.
    pub fn observed_macro_events(&self) -> &[ObservedMacroEvent] {
        &self.observed_macro_events
    }

    /// Direct and transitive macro mentions/expansions, recorded when
    /// [`PpOptions::record_directives`] is enabled.
    pub fn observed_macro_uses(&self) -> &[ObservedMacroUse] {
        &self.observed_macro_uses
    }

    /// `__COUNTER__`, `__LINE__`, `__FILE__`, and `__BASE_FILE__` expansions
    /// in execution order, recorded when [`PpOptions::record_directives`] is
    /// enabled.
    pub fn observed_builtin_uses(&self) -> &[ObservedBuiltinMacroUse] {
        &self.observed_builtin_uses
    }

    /// Spelling of an interned preprocessor symbol.
    pub fn symbol_str(&self, s: Symbol) -> &str {
        self.interner.as_str(s)
    }

    pub(crate) fn digest_macro_def(&self, def: &MacroDef) -> MacroDefDigest {
        const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
        const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
        let mut h = OFFSET;
        let mut feed = |bytes: &[u8]| {
            for &b in bytes {
                h ^= u128::from(b);
                h = h.wrapping_mul(PRIME);
            }
        };
        if let Some(b) = def.builtin {
            feed(b"builtin\0");
            feed(&[b as u8]);
            return MacroDefDigest { is_function_like: false, digest: h };
        }
        feed(b"user\0");
        feed(&[u8::from(def.function_like), u8::from(def.variadic), u8::from(def.named_variadic)]);
        feed(&(def.params.len() as u64).to_le_bytes());
        for &p in &def.params {
            let ps = self.interner.as_str(p).as_bytes();
            feed(&(ps.len() as u64).to_le_bytes());
            feed(ps);
        }
        feed(&(def.body.len() as u64).to_le_bytes());
        for t in &def.body {
            let ls = u8::from(t.tok.flags.contains(TokFlags::LEADING_SPACE));
            let tag: u8 = match t.tok.kind {
                TokKind::Identifier(_) => 1,
                TokKind::PpNumber => 2,
                TokKind::StringLit(_) => 3,
                TokKind::RawStringLit(_) => 4,
                TokKind::CharLit(_) => 5,
                TokKind::Punct(_) => 6,
                TokKind::HeaderName => 7,
                TokKind::Other(_) => 8,
                TokKind::Unknown => 9,
                TokKind::Comment => 10,
                TokKind::Eod => 11,
                TokKind::Eof => 12,
            };
            feed(&[ls, tag]);
            let sp = self.spelling(&t.tok);
            feed(&(sp.len() as u64).to_le_bytes());
            feed(sp.as_bytes());
        }
        MacroDefDigest { is_function_like: def.function_like, digest: h }
    }

    pub(crate) fn record_macro_event(&mut self, name: Symbol, def: Option<&MacroDef>, at: Loc) {
        if !self.opts.record_directives
            || self.modules.as_ref().is_some_and(|m| !m.building.is_empty())
        {
            return;
        }
        let loc = if at.is_valid() {
            let exp = self.sm.expansion_loc(at);
            if exp.is_file() { exp } else { at }
        } else {
            Loc::INVALID
        };
        let (digest, def_loc) = match def {
            Some(d) => {
                let dl = if d.name_span.is_valid() {
                    let de = self.sm.expansion_loc(d.name_span.lo);
                    let dl_loc = if de.is_file() { de } else { d.name_span.lo };
                    self.sm.offset_of(dl_loc)
                } else {
                    None
                };
                (Some(self.digest_macro_def(d)), dl)
            }
            None => (None, None),
        };
        self.observed_macro_events.push(ObservedMacroEvent { loc, name, def: digest, def_loc });
    }

    pub(crate) fn record_macro_use(&mut self, name: Symbol, at: Loc) {
        if !self.opts.record_directives || !at.is_valid() {
            return;
        }
        let exp = self.sm.expansion_loc(at);
        let site = if exp.is_file() { exp } else { at };
        let Some((file, offset)) = self.sm.offset_of(site) else {
            return;
        };
        if !self.sm.is_virtual(file) {
            self.observed_macro_uses.push(ObservedMacroUse { exp_loc: site, file, offset, name });
        }
    }

    pub(crate) fn record_builtin_use(
        &mut self,
        at: Loc,
        kind: ObservedBuiltinMacroKind,
        value_digest: u64,
    ) {
        if !self.opts.record_directives || !at.is_valid() {
            return;
        }
        let exp = self.sm.expansion_loc(at);
        let site = if exp.is_file() { exp } else { at };
        let Some((file, offset)) = self.sm.offset_of(site) else {
            return;
        };
        if !self.sm.is_virtual(file) {
            self.observed_builtin_uses.push(ObservedBuiltinMacroUse {
                exp_loc: site,
                file,
                offset,
                kind,
                value_digest,
            });
        }
    }

    pub(crate) fn digest_tokens(&self, toks: &[Token]) -> u128 {
        const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
        const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
        let mut h = OFFSET;
        let mut feed = |bytes: &[u8]| {
            for &b in bytes {
                h ^= u128::from(b);
                h = h.wrapping_mul(PRIME);
            }
        };
        // Domain separator so expanded-token digests cannot collide with raw text.
        feed(b"exp-toks\0");
        for t in toks {
            let tag: u8 = match t.kind {
                TokKind::Identifier(_) => 1,
                TokKind::PpNumber => 2,
                TokKind::StringLit(_) => 3,
                TokKind::RawStringLit(_) => 4,
                TokKind::CharLit(_) => 5,
                TokKind::Punct(_) => 6,
                TokKind::HeaderName => 7,
                TokKind::Other(_) => 8,
                TokKind::Unknown => 9,
                TokKind::Comment => 10,
                TokKind::Eod => 11,
                TokKind::Eof => 12,
            };
            feed(&[tag]);
            let sp = self.spelling(t);
            feed(sp.as_bytes());
            feed(&[0xff]);
        }
        h
    }

    pub(crate) fn record_observed_directive(
        &mut self,
        hash_loc: Loc,
        end_loc: Loc,
        kind: ObservedDirectiveKind,
        active: bool,
        digest_override: Option<u128>,
    ) {
        let Some((file, start)) = self.sm.offset_of(hash_loc) else {
            return;
        };
        let end = self
            .sm
            .offset_of(end_loc)
            .filter(|(f, _)| *f == file)
            .map_or(start, |(_, e)| e.max(start));
        let digest = digest_override.unwrap_or_else(|| {
            let bytes =
                self.sm.text(file).as_bytes().get(start as usize..end as usize).unwrap_or(&[]);
            fnv1a_128(bytes)
        });
        self.observed_directives.push(ObservedDirective {
            file,
            start,
            end,
            kind,
            active,
            taken: active,
            digest,
        });
    }

    pub(crate) fn record_observed_pragma_op(&mut self, at: Span, rp: Span, destringized: &str) {
        if !self.opts.record_directives {
            return;
        }
        let lo = if at.lo.is_macro() { self.sm.expansion_span(at.lo).lo } else { at.lo };
        let hi = if rp.hi.is_macro() { self.sm.expansion_span(rp.lo).hi } else { rp.hi };
        let Some((file, start)) = self.sm.offset_of(lo) else {
            return;
        };
        let end =
            self.sm.offset_of(hi).filter(|(f, _)| *f == file).map_or(start, |(_, e)| e.max(start));
        let digest = fnv1a_128(destringized.as_bytes());
        self.observed_directives.push(ObservedDirective {
            file,
            start,
            end,
            kind: ObservedDirectiveKind::PragmaOp,
            active: true,
            taken: true,
            digest,
        });
    }

    /// Whether the builtin-macro literal table is kept
    /// ([`PpOptions::builtin_literals`]).
    pub fn builtin_literals_on(&self) -> bool {
        self.builtin_lits.is_some()
    }

    /// The builtin macro that made the token at `loc` (a location as the
    /// token was delivered), if the table is kept and the token is a
    /// builtin's result (`__LINE__`, `__FILE__`, ...: spec/pp.md "Builtin
    /// macros"), or was pasted (`##`) or stringized (`#`) from operands
    /// one of which was (the first such operand's builtin). Follows the
    /// token's spelling chain, so a result substituted for a macro
    /// parameter is found too.
    pub fn builtin_literal_of(&self, loc: Loc) -> Option<crate::Builtin> {
        let t = self.builtin_lits.as_deref()?;
        if t.is_empty() {
            return None;
        }
        let mut loc = loc;
        while loc.is_macro() {
            if let Some(&b) = t.get(&loc) {
                return Some(b);
            }
            let next = self.sm.immediate_spelling_loc(loc);
            if next == loc {
                break;
            }
            loc = next;
        }
        None
    }

    /// The number of entries of the builtin-macro literal table (0 when
    /// off).
    pub fn builtin_literal_count(&self) -> usize {
        self.builtin_lits.as_deref().map_or(0, FxHashMap::len)
    }

    /// Enters `made`, a token made from operands `ops` (by `##` or `#`),
    /// in the builtin-macro literal table when one of them is in it.
    pub(crate) fn inherit_builtin_literal(&mut self, made: Loc, ops: &[Loc]) {
        if self.builtin_lits.is_none() || !made.is_macro() {
            return;
        }
        if let Some(b) = ops.iter().find_map(|&l| self.builtin_literal_of(l))
            && let Some(t) = self.builtin_lits.as_deref_mut()
        {
            t.insert(made, b);
        }
    }

    /// Enters `file` as the main source file: pushes it, then the
    /// predefines buffer (`<built-in>`: [`PpOptions::predefines`], then
    /// `-D` / `-U`) on top of it, so that the predefines are read first.
    pub fn enter_main_file(&mut self, file: FileId) {
        use std::fmt::Write as _;
        self.main_file = Some(file);
        if let Some(r) = self.record.as_deref_mut() {
            r.set_main_file(file);
        }
        self.push_file(file, None, None, None, false, false);
        let mut text = self.opts.predefines.clone();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        let tail = u32::try_from(text.len()).unwrap_or(u32::MAX);
        for (name, value) in &self.opts.defines {
            let _ = writeln!(text, "#define {name} {}", value.as_deref().unwrap_or("1"));
        }
        for name in &self.opts.undefines {
            let _ = writeln!(text, "#undef {name}");
        }
        if let Ok(b) = self.sm.add_virtual("<built-in>", text) {
            self.push_file(b, None, None, None, false, false);
            self.predef_file = Some(b);
            if let Some(r) = self.record.as_deref_mut() {
                r.predef_tail = Some((b, tail));
            }
            if let Some(m) = &mut self.modules {
                m.builtin_file = Some(b);
            }
        }
        if let Some(m) = &mut self.modules {
            if let Some(rec) = m.record.as_mut() {
                // The main file is file 0 of a module file.
                rec.file(file);
            }
            self.module_lines = crate::modules::has_module_lines(self.sm.text(file));
        }
    }

    /// Modules are enabled and the main file has a line starting with
    /// `module`, `import` or `export` (an upper bound for "contains a
    /// module or import directive"; spec/modules.md §2).
    pub fn module_lines(&self) -> bool {
        self.module_lines
    }

    /// Pushes a file frame for `file` (reporting its invalid UTF-8 once).
    /// `inc` is the location of the header name of the `#include` that
    /// enters it (clang's include position); the frame then lexes in a
    /// fresh location range remembering it ([cpp.include]).
    pub(crate) fn push_file(
        &mut self,
        file: FileId,
        from: Option<Loc>,
        inc: Option<Loc>,
        lookup: Option<u32>,
        system: bool,
        extern_c: bool,
    ) {
        self.push_file_as(file, from, inc, lookup, (system, extern_c), None);
    }

    pub(crate) fn push_file_as(
        &mut self,
        file: FileId,
        from: Option<Loc>,
        inc: Option<Loc>,
        lookup: Option<u32>,
        (system, extern_c): (bool, bool),
        spelling: Option<&crate::modules::RecordedHeaderSpelling>,
    ) {
        self.suspend_macro_history();
        crate::profile::count!(files_entered);
        if self.entered.contains(&file) {
            crate::profile::count!(file_reentries);
        }
        // clang: the include position of a macro-expanded header name is
        // the end of its expansion. If location space is exhausted the
        // inclusion lexes in the buffer's own range (no include stack in
        // its diagnostics) rather than failing.
        let name = spelling.map(|s| (s.name.as_str(), s.gcc_name.as_deref()));
        let base = if inc.is_some() || name.is_some() {
            let at = inc.map_or(Loc::INVALID, |at| self.sm.expansion_loc(at));
            self.sm.add_inclusion_as(file, at, name).ok()
        } else {
            None
        };
        let base = base.unwrap_or_else(|| {
            if inc.is_some()
                && let Some(r) = self.record.as_deref_mut()
            {
                r.set_flag(crate::record::RecordFlags::LOC_SPACE_EXHAUSTED);
            }
            self.sm.loc(file, 0)
        });
        if system {
            self.sm.set_file_kind(base, file_kind(system, extern_c));
        }
        self.entered.insert(file);
        self.import_entered.insert(file);
        // Invalid UTF-8 is accepted in a comment (clang: `-Winvalid-utf8`,
        // off by default, WP-803), warned about in an ordinary literal when
        // it is evaluated, and an error elsewhere: the lexer and the
        // literal decoders report it (WP-1267).
        // `-ftime-trace`: clang's `Source` span covers each `#include`d
        // file, the parse of its declarations included (the parser pulls
        // tokens as it goes).
        let traced = inc.is_some() && kiln_source::trace::enabled();
        if traced {
            kiln_source::trace::source_begin(|| self.sm.file_name(file).to_owned());
        }
        let mut lx = Lexer::new(self.sm, self.interner, file, base, self.lex_opts);
        if self.comment_handler.is_some() {
            lx.set_record_comments(true);
        }
        let sh = self.shadow_enter(file, system);
        self.frames.push(Frame::File(Box::new(FileFrame {
            lx,
            file,
            base,
            back: Vec::new(),
            pend: TokFlags::empty(),
            conds: Vec::new(),
            cond_guards: Vec::new(),
            lookup,
            replay_lookup: spelling
                .map_or(ReplayLookup::Live, |s| ReplayLookup::Recorded(s.lookup_index)),
            system,
            extern_c,
            marker_depth: 0,
            mi: MiOpt::default(),
            unit: None,
            traced,
            image_stop: None,
            image_done: None,
            rec_inc: u32::MAX,
            forced_include: false,
            base_prov: crate::record::Provenance::EMPTY,
            scope: 0,
            sh,
        })));
        self.file_change(FileChange::Enter { file, from, system, extern_c });
        self.resume_macro_history(None);
    }

    /// Whether warnings located in system headers are dropped (no
    /// `-Wsystem-headers`): checks done only to warn can be skipped there.
    pub(crate) fn suppress_system_warnings(&self) -> bool {
        self.diags.suppress_system_warnings()
    }

    /// Records a file change (callback and marker).
    pub(crate) fn file_change(&mut self, c: FileChange) {
        self.callbacks.file_changed(c);
        self.markers.push_back(Marker::FileChange(c));
    }

    /// The next fully macro-expanded token; markers are dropped. Returns
    /// `Eof` (repeatedly) at the end of the main file.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Token {
        loop {
            if let PpItem::Token(t) = self.next_item() {
                return t;
            }
        }
    }

    /// The next token or marker. Markers come before the token that
    /// follows them in the source.
    pub fn next_item(&mut self) -> PpItem {
        loop {
            let item = self.next_item_kept();
            if !self.imacros_discard {
                if let PpItem::Token(t) = &item
                    && t.kind != TokKind::Eof
                    && let Some(r) = self.record.as_deref_mut()
                {
                    r.fate_delivered(self.sm, t.span.lo, t.span.hi);
                }
                return item;
            }
            // An `-imacros` file: its tokens and the `##` after it go; its
            // file changes stay (clang's `-E` marks them), and so do its
            // pragmas under `-E`, which prints them as it reads them.
            match item {
                PpItem::Token(t) if t.kind == TokKind::Eof => return PpItem::Token(t),
                PpItem::Token(t) => {
                    if t.kind == TokKind::Punct(Punct::HashHash) {
                        self.imacros_discard = false;
                    }
                }
                PpItem::Marker(Marker::Pragma { .. }) if self.opts.parser_pragmas => {}
                m @ PpItem::Marker(_) => return m,
            }
        }
    }

    /// [`Self::next_item`] before `-imacros` discards.
    fn next_item_kept(&mut self) -> PpItem {
        if let Some(m) = self.markers.pop_front() {
            self.marker_out(&m);
            return PpItem::Marker(m);
        }
        if let Some(t) = self.pending.take() {
            return PpItem::Token(t);
        }
        let Some(t) = self.lex_inner(true).map(|pt| pt.tok) else {
            let m = self.markers.pop_front().expect("yield_markers returned without a marker");
            self.marker_out(&m);
            return PpItem::Marker(m);
        };
        if self.record.is_some() && t.span.lo.is_macro() && t.kind != TokKind::Eof {
            self.sm.record_macro_output(t.span.lo);
        }
        if self.macro_history.is_some()
            && t.span.lo.is_macro()
            && let TokKind::Identifier(name) = t.kind
        {
            self.macro_history_name(t.span.lo, name);
        }
        if let Some(g) = &mut self.name_gate {
            g.token(&t);
        }
        if let Some(m) = self.markers.pop_front() {
            self.pending = Some(t);
            self.marker_out(&m);
            return PpItem::Marker(m);
        }
        PpItem::Token(t)
    }

    /// A pragma's tokens reach the parser too: their identifiers count as
    /// seen for the image gate, wherever the pragma is.
    fn marker_out(&mut self, m: &Marker) {
        if let Some(g) = &mut self.name_gate
            && let Marker::Pragma { tokens, .. } = m
        {
            for t in tokens {
                if let TokKind::Identifier(s) = t.kind {
                    g.see(s);
                }
            }
        }
    }

    pub(crate) fn emit(&self, d: Diag) {
        let default_error = d.id().is_some_and(DiagId::is_default_error);
        let before = self.diags.error_count();
        d.emit(self.diags);
        if (self.diags.error_count() > before || (self.diags.has_fatal() && default_error))
            && let Some(r) = self.record.as_deref()
        {
            r.mark_preprocessing_error();
        }
    }

    pub(crate) fn enabled(&self, id: DiagId) -> bool {
        self.diags.is_enabled(id)
    }

    /// The top file frame.
    pub(crate) fn cur_file(&mut self) -> Option<&mut FileFrame<'a>> {
        self.frames.iter_mut().rev().find_map(|f| match f {
            Frame::File(f) => Some(&mut **f),
            Frame::Macro(_) => None,
        })
    }

    /// The top file frame (shared).
    pub(crate) fn cur_file_ref(&self) -> Option<&FileFrame<'a>> {
        self.frames.iter().rev().find_map(|f| match f {
            Frame::File(f) => Some(&**f),
            Frame::Macro(_) => None,
        })
    }

    /// Lexes one token from the top file frame (pushed-back tokens first),
    /// applying propagated flags and reporting lexer diagnostics. Comments
    /// are returned. Identifiers are checked for poisoning.
    ///
    /// Also returns whether the token physically starts its line (before
    /// propagated flags are applied): only such a `#` introduces a
    /// directive (clang `IsAtPhysicalStartOfLine`).
    pub(crate) fn lex_file_tok_phys(&mut self) -> (Token, bool) {
        let top = self.frames.len().wrapping_sub(1);
        if !matches!(self.frames.last(), Some(Frame::File(_))) {
            return (eof_tok(Span::INVALID), false);
        }
        let mut t = self.lex_raw_from(top);
        let phys = t.has(TokFlags::START_OF_LINE);
        let Some(Frame::File(f)) = self.frames.last_mut() else { unreachable!("top is a file") };
        if !f.pend.is_empty() && !matches!(t.kind, TokKind::Eod | TokKind::Eof) {
            t.flags |= f.pend;
            f.pend = TokFlags::empty();
        }
        if let TokKind::Identifier(s) = t.kind {
            self.check_poison(s, t.span);
        }
        (t, phys)
    }

    /// The next token of file frame `i` (pushed-back tokens first),
    /// reporting lexer diagnostics; no flags are applied.
    pub(crate) fn lex_raw_from(&mut self, i: usize) -> Token {
        if self.in_directive
            && let Some(e) = self.dir_eod
        {
            return e;
        }
        let Frame::File(f) = &mut self.frames[i] else { unreachable!("i is a file") };
        let t = if let Some(t) = f.back.pop() {
            t
        } else {
            crate::profile::count!(raw_tokens);
            let t = f.lx.next();
            let comments = if f.lx.has_comments() { f.lx.take_comments() } else { Vec::new() };
            if !f.lx.diagnostics().is_empty() {
                let ds = f.lx.take_diagnostics();
                if !self.quiet_lex {
                    for d in &ds {
                        if let Some(diag) = crate::diag_map::lex_diag(self.sm, d, &self.lex_opts) {
                            self.emit(diag);
                        }
                    }
                }
            }
            if !comments.is_empty()
                && !self.quiet_lex
                && let Some(h) = &mut self.comment_handler
            {
                for c in comments {
                    h(c);
                }
            }
            t
        };
        if self.in_directive && t.kind == TokKind::Eod {
            self.dir_eod = Some(t);
        }
        t
    }

    /// Starts reading a directive line in the top file frame (after its
    /// first token at `at`, the `#`): the lexer yields `Eod` at the end of
    /// the line; comments are not returned.
    pub(crate) fn start_directive(&mut self, at: Loc) {
        self.rec_dir_start = self.rec_line_start(at);
        if let Some(Frame::File(f)) = self.frames.last_mut() {
            f.lx.set_in_directive(true);
            f.lx.set_keep_comments(false);
        }
        self.in_directive = true;
        self.dir_eod = None;
        if self.record.is_some() {
            self.dir_unused_text = false;
            self.dir_pragma_disp = crate::record::PragmaDisposition::None;
            self.dir_check_trailing = false;
            self.mod_dir_start = Loc::INVALID;
            self.mod_dir_has_attrs = false;
        }
        self.shadow_directive();
    }

    /// Discards the rest of the directive line and ends the directive;
    /// returns its `Eod` (clang `DiscardUntilEndOfDirective`). A no-op
    /// returning `Eod` at an invalid span when no directive is active.
    pub(crate) fn finish_directive(&mut self) -> Token {
        if !self.in_directive {
            return Token { kind: TokKind::Eod, span: Span::INVALID, flags: TokFlags::empty() };
        }
        // In a skipped group (no diagnostics), a plain rest of the line is
        // discarded without forming its tokens.
        if self.quiet_lex
            && !self.dir_check_trailing
            && self.dir_eod.is_none()
            && let Some(Frame::File(f)) = self.frames.last_mut()
            && f.back.is_empty()
            && f.lx.skip_plain_line_rest()
        {
            f.mi.read_token();
        }
        let eod = loop {
            if let Some(e) = self.dir_eod {
                break e;
            }
            let t = self.lex_unexpanded();
            if t.tok.kind == TokKind::Eod {
                break t.tok;
            }
            if t.tok.kind == TokKind::Eof {
                break Token { kind: TokKind::Eod, span: t.tok.span, flags: TokFlags::empty() };
            }
            if self.dir_check_trailing && t.tok.kind != TokKind::Comment {
                self.dir_unused_text = true;
            }
        };
        // Macro frames pushed while reading the directive have ended.
        while matches!(self.frames.last(), Some(Frame::Macro(_))) {
            self.pop_macro();
        }
        self.in_directive = false;
        self.dir_eod = None;
        self.dir_end = eod.span.lo;
        if let Some(r) = self.record.as_deref_mut() {
            let dir_kind = self.dir_kind.take();
            let dir_unused_text = std::mem::take(&mut self.dir_unused_text);
            let dir_unevaluated = std::mem::take(&mut self.dir_unevaluated);
            let dir_pragma_disp = std::mem::take(&mut self.dir_pragma_disp);
            self.dir_check_trailing = false;
            let mod_start = std::mem::replace(&mut self.mod_dir_start, Loc::INVALID);
            let mod_attrs = std::mem::take(&mut self.mod_dir_has_attrs);
            if let Some(kind) = dir_kind
                && self.sm.same_entry_distance(self.dir_hash, eod.span.lo).is_some()
            {
                let info = crate::record::encode_dir_info(
                    kind,
                    dir_unused_text,
                    dir_unevaluated,
                    dir_pragma_disp,
                );
                r.fate_directive(self.dir_hash, eod.span.lo, info);
            } else if mod_start.is_valid()
                && self.sm.same_entry_distance(mod_start, eod.span.lo).is_some()
            {
                let flags = if mod_attrs { crate::record::MOD_DIR_HAS_ATTRS } else { 0 };
                r.fate_mod_directive(mod_start, eod.span.lo, flags);
            }
        }
        self.rec_directive_end(eod.span.lo, true);
        let digest_override = self.pending_dir_digest_override.take();
        if let Some((hash_loc, kind, active)) = self.pending_dir_obs.take() {
            self.record_observed_directive(hash_loc, eod.span.lo, kind, active, digest_override);
        }
        let keep = self.lex_opts.keep_comments;
        if let Some(Frame::File(f)) = self.frames.last_mut() {
            f.lx.set_in_directive(false);
            f.lx.set_mode(kiln_lex::LexMode::Normal);
            f.lx.set_keep_comments(keep);
            f.pend = TokFlags::empty();
        }
        eod
    }

    /// Ends a module or import directive after its `;` without
    /// discarding the rest of the line (spec/modules.md §3): what follows
    /// the `;` on the same line is ordinary text, as clang lexes it
    /// (`import M; int x;` declares `x`). When the line already ended
    /// (a missing `;`), this is [`Self::finish_directive`].
    pub(crate) fn end_directive_at_semi(&mut self) {
        if !self.in_directive || self.dir_eod.is_some() {
            self.finish_directive();
            return;
        }
        while matches!(self.frames.last(), Some(Frame::Macro(_))) {
            self.pop_macro();
        }
        self.in_directive = false;
        let keep = self.lex_opts.keep_comments;
        let mut end = Loc::INVALID;
        if let Some(Frame::File(f)) = self.frames.last_mut() {
            f.lx.set_in_directive(false);
            f.lx.set_mode(kiln_lex::LexMode::Normal);
            f.lx.set_keep_comments(keep);
            end = f.base.with_offset(f.lx.offset());
        }
        if let Some(r) = self.record.as_deref_mut() {
            self.dir_kind = None;
            self.dir_unused_text = false;
            self.dir_unevaluated = false;
            self.dir_pragma_disp = crate::record::PragmaDisposition::None;
            self.dir_check_trailing = false;
            let mod_start = std::mem::replace(&mut self.mod_dir_start, Loc::INVALID);
            let mod_attrs = std::mem::take(&mut self.mod_dir_has_attrs);
            if mod_start.is_valid() && self.sm.same_entry_distance(mod_start, end).is_some() {
                let flags = if mod_attrs { crate::record::MOD_DIR_HAS_ATTRS } else { 0 };
                r.fate_mod_directive(mod_start, end, flags);
            }
        }
        self.rec_directive_end(end, false);
    }

    /// While recording (`Full`): the start of the line holding the first
    /// token of a directive at `at`, lexed from the top file frame (spec/pp.md
    /// "Written ranges"); `at` itself when the lexer has gone past its line.
    fn rec_line_start(&self, at: Loc) -> Loc {
        if !self.rec_full() || !at.is_file() {
            return Loc::INVALID;
        }
        match self.cur_file_ref() {
            Some(f) if self.sm.same_entry_distance(f.base, at).is_some() => {
                match at.to_raw().checked_sub(f.base.to_raw()) {
                    Some(off) => f.base.with_offset(f.lx.line_start().min(off)),
                    None => at,
                }
            }
            _ => at,
        }
    }

    /// While recording: the directive being read ends at `end`, its `Eod`
    /// (`nl`: the line terminator there is the directive's too) or the end
    /// of a module directive. Its bytes from its line's start are recorded.
    fn rec_directive_end(&mut self, end: Loc, nl: bool) {
        let start = std::mem::replace(&mut self.rec_dir_start, Loc::INVALID);
        if start.is_valid() {
            let end = self.dir_line_end(start, end, nl);
            if let Some(r) = self.record.as_deref_mut() {
                r.push_directive_bytes(start, end);
            }
        }
    }

    /// A `_Pragma` at `at` ran (`pragma`), or a `__COUNTER__` at `at` was
    /// expanded. Every file location where it is written or taken in is kept
    /// on the source manager (for `editable_range` / `editable_file_range`,
    /// spec/source.md "Editable file ranges") and, while recording (`Full`),
    /// on the preprocessing record (for `written_range`, spec/pp.md "Written
    /// ranges", W2): stepping out of a replacement list to its invocation's
    /// name, out of an argument both to where it is written and to its
    /// parameter's use, and the outermost invocation.
    pub(crate) fn rec_volatile(&mut self, at: Loc, pragma: bool) {
        if !at.is_valid() {
            return;
        }
        let sm = self.sm;
        if at.is_file() {
            sm.record_volatile_locs(&[at]);
            if self.rec_full()
                && let Some(r) = self.record.as_deref_mut()
            {
                r.push_volatile(&[at], pragma);
            }
            return;
        }
        let mut points = vec![sm.expansion_loc(at)];
        let mut stack = vec![at];
        let mut seen = FxHashSet::default();
        let mut budget = 4096u32;
        while let Some(l) = stack.pop() {
            if l.is_file() {
                points.push(l);
                continue;
            }
            if !seen.insert(l) {
                continue;
            }
            if budget == 0 {
                break;
            }
            budget -= 1;
            let Some(info) = sm.expansion_info(l) else { continue };
            if info.kind == kiln_source::ExpansionKind::MacroArg {
                stack.push(sm.immediate_spelling_loc(l));
            }
            if info.expansion.lo.is_valid() {
                stack.push(info.expansion.lo);
            }
        }
        sm.record_volatile_locs(&points);
        if self.rec_full()
            && let Some(r) = self.record.as_deref_mut()
        {
            r.push_volatile(&points, pragma);
        }
    }

    /// The end of directive bytes from `start` to `end` in one file: past
    /// the line terminator at `end` when `nl`; when `end` is not in
    /// `start`'s entry, that entry's end.
    pub(crate) fn dir_line_end(&self, start: Loc, end: Loc, nl: bool) -> Loc {
        if !end.is_valid() || self.sm.same_entry_distance(start, end).is_none() {
            return self.sm.entry_bounds(start).map_or(start, |(_, last)| last);
        }
        let Some((file, off)) = self.sm.offset_of(end).filter(|_| nl) else { return end };
        let t = self.sm.text(file).as_bytes();
        let off = off as usize;
        let n = match (t.get(off), t.get(off + 1)) {
            (Some(b'\r'), Some(b'\n')) => 2,
            (Some(b'\n' | b'\r'), _) => 1,
            _ => 0,
        };
        end.with_offset(n)
    }

    /// Pushes `t` back onto the top file frame.
    pub(crate) fn unlex_file_tok(&mut self, t: Token) {
        if let Some(Frame::File(f)) = self.frames.last_mut() {
            f.back.push(t);
        }
    }

    /// `#pragma poison` and `__VA_ARGS__` / `__VA_OPT__` outside a
    /// variadic definition (clang `HandlePoisonedIdentifier`).
    pub(crate) fn check_poison(&mut self, s: Symbol, span: Span) {
        if self.va_scope || self.quiet_lex {
            return;
        }
        if s == self.syms.va_args {
            self.emit(Diag::new(DiagId::pp_va_args_misuse, span));
        } else if s == self.syms.va_opt {
            self.emit(Diag::new(DiagId::pp_va_opt_misuse, span));
        } else if !self.poisoned.is_empty() && self.poisoned.contains_key(&s) {
            self.emit(Diag::new(DiagId::pp_poisoned_identifier, span));
        }
    }

    /// The main loop: the next token, macro-expanded unless
    /// `disable_expand`, with directives executed.
    pub(crate) fn lex(&mut self) -> PpTok {
        self.lex_inner(false).expect("lex_inner(false) always yields a token")
    }

    /// Core of [`Self::lex`]. When `yield_markers` is true (only at the top
    /// level of [`Self::next_item_kept`]), returns `None` as soon as a
    /// directive, `_Pragma`, or file exit queues a marker, so pragma
    /// diagnostics run before subsequent directives are lexed.
    fn lex_inner(&mut self, yield_markers: bool) -> Option<PpTok> {
        loop {
            if yield_markers && self.pragma_marker_queued() {
                return None;
            }
            if self.in_directive
                && let Some(e) = self.dir_eod
            {
                return Some(PpTok::new(e));
            }
            match self.frames.last_mut() {
                None => return Some(PpTok::new(eof_tok(Span::INVALID))),
                Some(Frame::Macro(m)) => {
                    if m.idx >= m.toks.len() {
                        self.pop_macro();
                        continue;
                    }
                    let t = self.macro_next();
                    if t.tok.kind == TokKind::Eod {
                        // The end of a `_Pragma` string (see `pragma.rs`).
                        if self.in_directive {
                            self.dir_eod = Some(t.tok);
                        }
                        return Some(t);
                    }
                    if let Some(s) = t.ident() {
                        let no_expand = match self.frames.last() {
                            Some(Frame::Macro(m)) => m.no_expand,
                            _ => false,
                        };
                        if !self.disable_expand && !no_expand {
                            if self.macro_history.is_some() && !self.in_directive {
                                self.macro_history_name(t.tok.span.lo, s);
                            }
                            if !t.pf.contains(crate::tok::PpFlags::NO_EXPAND) {
                                self.note_header_macro_read(s, true);
                            }
                            if self.macros.is_defined(s) {
                                match self.handle_identifier(t) {
                                    Some(t) => return Some(t),
                                    None => continue,
                                }
                            } else if self.rec_scratch_depth > 0
                                && !t.pf.contains(crate::tok::PpFlags::NO_EXPAND)
                            {
                                self.rec_scratch_left(t.tok.span.lo, s, None);
                            }
                            self.shadow_mention(s, t.tok.span.lo);
                        }
                    }
                    return Some(t);
                }
                Some(Frame::File(_)) => {
                    let (t, phys_sol) = self.lex_file_tok_phys();
                    if (!phys_sol || t.kind != TokKind::Punct(Punct::Hash))
                        && !matches!(t.kind, TokKind::Comment | TokKind::Eod | TokKind::Eof)
                        && let Some(Frame::File(f)) = self.frames.last_mut()
                    {
                        f.mi.read_token();
                    }
                    match t.kind {
                        TokKind::Punct(Punct::Hash) if phys_sol => {
                            self.handle_directive(t);
                        }
                        TokKind::Eof => {
                            if self.end_of_file(t) {
                                return Some(PpTok::new(t));
                            }
                        }
                        TokKind::Identifier(s) => {
                            if !self.disable_expand {
                                self.note_header_macro_read(s, true);
                            }
                            if phys_sol
                                && self.may_start_module_directive(s)
                                && self.maybe_module_directive(t, s)
                            {
                                continue;
                            }
                            if !self.disable_expand {
                                if self.macro_history.is_some() && !self.in_directive {
                                    self.macro_history_name(t.span.lo, s);
                                }
                                if self.macros.is_defined(s) {
                                    match self.handle_identifier(PpTok::new(t)) {
                                        Some(t) => return Some(t),
                                        None => continue,
                                    }
                                } else if self.rec_scratch_depth > 0 {
                                    self.rec_scratch_left(t.span.lo, s, None);
                                }
                                self.shadow_mention(s, t.span.lo);
                            }
                            return Some(PpTok::new(t));
                        }
                        _ => return Some(PpTok::new(t)),
                    }
                }
            }
        }
    }

    /// Whether a `#pragma` marker is queued for the parser (with
    /// `PpOptions::parser_pragmas`), so [`Self::lex_inner`] yields it first.
    fn pragma_marker_queued(&self) -> bool {
        self.opts.parser_pragmas && self.markers.iter().any(|m| matches!(m, Marker::Pragma { .. }))
    }

    /// Whether identifier `s` at the start of a line can begin a C++20
    /// `module`, `import` or `export` directive here.
    fn may_start_module_directive(&self, s: Symbol) -> bool {
        (s == self.syms.module || s == self.syms.import || s == self.syms.export)
            && !self.disable_expand
            && self.opts.c.is_none()
            && self.opts.cxx20()
    }

    /// Lexes with macro expansion disabled (clang `LexUnexpandedToken`).
    pub(crate) fn lex_unexpanded(&mut self) -> PpTok {
        let old = std::mem::replace(&mut self.disable_expand, true);
        let t = self.lex();
        self.disable_expand = old;
        t
    }

    /// The next token of the top macro frame (clang `TokenLexer::Lex`
    /// without the identifier handling): pastes, then applies the frame's
    /// start-of-line / leading-space flags.
    fn macro_next(&mut self) -> PpTok {
        let Some(Frame::Macro(m)) = self.frames.last_mut() else { unreachable!("top is a macro") };
        let first = m.idx == 0;
        let mut t = m.toks[m.idx];
        m.idx += 1;
        let paste = m.def.is_some() && m.toks.get(m.idx).is_some_and(PpTok::is_paste_op);
        if paste {
            t = self.paste_in_frame(t);
        }
        let Some(Frame::Macro(m)) = self.frames.last_mut() else { unreachable!("top is a macro") };
        if first {
            t.set_flag(TokFlags::START_OF_LINE, m.at_sol);
            t.set_flag(TokFlags::LEADING_SPACE, m.has_ls);
        } else {
            if m.at_sol {
                t.set_flag(TokFlags::START_OF_LINE, true);
            }
            if m.has_ls {
                t.set_flag(TokFlags::LEADING_SPACE, true);
            }
        }
        m.at_sol = false;
        m.has_ls = false;
        if paste && let Some(s) = t.ident() {
            self.check_poison(s, t.tok.span);
        }
        t
    }

    /// Pops the ended top macro frame, re-enabling its macro and
    /// propagating its line-start / leading-space state to what is below
    /// (clang `HandleEndOfTokenLexer` + `PropagateLineStartLeadingSpaceInfo`).
    pub(crate) fn pop_macro(&mut self) {
        let Some(Frame::Macro(m)) = self.frames.pop() else { unreachable!("top is a macro") };
        if let Some(d) = &m.def {
            d.enabled.set(true);
        }
        let sol = m.at_sol;
        let ls = m.has_ls || m.next_gets_space;
        let rec_scratch = m.rec_scratch;
        self.give_buf(m.toks);
        self.propagate(sol, ls);
        if rec_scratch {
            self.rec_scratch_leave();
        }
    }

    /// Enters a scope sharing the `Full` record's per-outermost-expansion read
    /// scratch buffer (WP-3894). No-op when recording is off or `Structure`.
    #[inline]
    pub(crate) fn rec_scratch_enter(&mut self) {
        if self.rec_full() {
            if self.rec_scratch_depth == 0
                && let Some(r) = self.record.as_deref_mut()
            {
                r.scratch_begin();
            }
            self.rec_scratch_depth += 1;
        }
    }

    /// Leaves a scope entered by [`Self::rec_scratch_enter`]; clears the
    /// scratch buffer (retaining capacity) when depth returns to 0.
    #[inline]
    pub(crate) fn rec_scratch_leave(&mut self) {
        if self.rec_scratch_depth > 0 {
            self.rec_scratch_depth -= 1;
            if self.rec_scratch_depth == 0
                && let Some(r) = self.record.as_deref_mut()
            {
                r.scratch_clear();
            }
        }
    }

    /// Logs an unbound identifier (or uninvoked function-like macro with `def`)
    /// into the scratch read buffer while `rec_scratch_depth > 0`.
    #[inline]
    pub(crate) fn rec_scratch_left(&mut self, at: Loc, name: Symbol, def: Option<&Arc<MacroDef>>) {
        if let Some(r) = self.record.as_deref_mut() {
            r.scratch_left(at, name, def);
        }
    }

    /// Gives the next token lexed from the top frame these flags.
    pub(crate) fn propagate(&mut self, sol: bool, ls: bool) {
        match self.frames.last_mut() {
            Some(Frame::Macro(m)) => {
                m.at_sol = sol;
                m.has_ls = ls;
            }
            Some(Frame::File(f)) => {
                if sol {
                    f.pend.insert(TokFlags::START_OF_LINE);
                }
                if ls {
                    f.pend.insert(TokFlags::LEADING_SPACE);
                }
            }
            None => {}
        }
    }

    /// Is the next token `(`? (clang `isNextPPTokenLParen`.) Looks through
    /// ended macro frames; a file frame is read one token ahead (the token
    /// is pushed back). The end of a file is never looked through.
    pub(crate) fn peek_lparen(&mut self) -> bool {
        for i in (0..self.frames.len()).rev() {
            match &self.frames[i] {
                Frame::Macro(m) => {
                    if let Some(t) = m.toks.get(m.idx) {
                        return t.is_punct(Punct::LParen);
                    }
                }
                Frame::File(_) => {
                    let first = self.lex_raw_from(i);
                    let mut t = first;
                    let mut seen: Vec<Token> = Vec::new();
                    while t.kind == TokKind::Comment && !self.opts.keep_macro_comments {
                        seen.push(t);
                        t = self.lex_raw_from(i);
                    }
                    let Frame::File(f) = &mut self.frames[i] else { unreachable!("i is a file") };
                    if seen.is_empty() {
                        f.back.push(first);
                    } else {
                        f.back.push(t);
                        f.back.extend(seen.into_iter().rev());
                    }
                    return t.kind == TokKind::Punct(Punct::LParen);
                }
            }
        }
        false
    }

    /// The file frame on top reached `Eof`. Reports unterminated
    /// conditionals; returns true if this is the end of the main file
    /// (`t` is returned), else pops the file and returns false.
    fn end_of_file(&mut self, t: Token) -> bool {
        // S6: an imported unit's main file cut at its image's preamble
        // either ends the unit here or goes on as a replay.
        let cut = matches!(self.frames.last(), Some(Frame::File(f)) if f.image_stop.is_some());
        let image = if cut {
            if !self.image_stop_reached() {
                return false;
            }
            match self.frames.last_mut() {
                Some(Frame::File(f)) => f.image_done.take(),
                _ => None,
            }
        } else {
            None
        };
        let conds = match self.frames.last_mut() {
            Some(Frame::File(f)) => {
                f.cond_guards.clear();
                std::mem::take(&mut f.conds)
            }
            _ => Vec::new(),
        };
        for c in conds.iter().rev() {
            self.emit(Diag::new(DiagId::pp_unterminated_conditional, c.span));
        }
        if let Some(r) = self.record.as_deref_mut() {
            for c in conds.iter().rev() {
                r.set_unterminated(c.rec);
                r.pop_scope(c.scope);
            }
        }
        if self.frames.len() <= 1 {
            let _ = t;
            return true;
        }
        if self.state_hooks.is_some() && self.in_predefines() {
            self.state_point(t.span.lo);
        }
        self.suspend_macro_history();
        let Some(Frame::File(mut f)) = self.frames.pop() else { unreachable!("top is a file") };
        if f.scope != 0
            && let Some(r) = self.record.as_deref_mut()
        {
            r.pop_scope(f.scope);
        }
        if f.traced {
            kiln_source::trace::source_end();
        }
        let exited = f.file;
        let imaged = image.is_some();
        if let Some(save) = f.unit.take() {
            self.end_unit(exited, save, image);
        }
        let guard = if conds.is_empty() && !imaged { f.mi.controlling_macro() } else { None };
        self.shadow_guard(exited, f.sh, guard.is_some());
        if let Some(m) = guard {
            let main_dir = self.main_file.map(|m| crate::search::parent_dir(self.sm.file_name(m)));
            if let Some(h) = self.resolver.suggest_include(self.sm, exited, main_dir) {
                self.sm.mark_include_guarded(exited, h.into());
            }
            self.guards.insert(exited, m);
            if let Some(r) = self.record.as_deref_mut() {
                r.set_guard(f.mi.the_cond);
            }
        }
        self.include_depth = self.include_depth.saturating_sub(1);
        if let Some(Frame::File(below)) = self.frames.last() {
            let (file, base, system, extern_c) =
                (below.file, below.base, below.system, below.extern_c);
            // The includer resumes after the newline ending the `#include`
            // (clang's lexer has consumed it with the `eod`).
            let mut off = below.lx.offset();
            let rest = self.sm.text(file).as_bytes().get(off as usize..).unwrap_or_default();
            if rest.starts_with(b"\r\n") {
                off += 2;
            } else if rest.starts_with(b"\n") || rest.starts_with(b"\r") {
                off += 1;
            }
            let resume = base.with_offset(off);
            self.diags.pragma_file_exit(resume);
            self.file_change(FileChange::Exit { file, exited, resume, system, extern_c });
            self.resume_macro_history(Some(resume));
        }
        false
    }

    /// A pooled, empty token buffer.
    pub(crate) fn take_buf(&mut self) -> Vec<PpTok> {
        self.pool.pop().unwrap_or_else(|| {
            crate::profile::count!(buf_new);
            Vec::new()
        })
    }

    /// Returns a token buffer to the pool.
    pub(crate) fn give_buf(&mut self, mut v: Vec<PpTok>) {
        v.clear();
        if self.pool.len() < 64 {
            self.pool.push(v);
        } else {
            crate::profile::count!(buf_dropped);
        }
    }

    /// Pushes a token stream (no macro; clang `EnterTokenStream`).
    pub(crate) fn push_stream(&mut self, toks: Vec<PpTok>, no_expand: bool) {
        let (at_sol, has_ls) = match toks.first() {
            Some(t) => (t.has(TokFlags::START_OF_LINE), t.has(TokFlags::LEADING_SPACE)),
            None => (false, false),
        };
        self.frames.push(Frame::Macro(MacroFrame {
            toks,
            idx: 0,
            def: None,
            at_sol,
            has_ls,
            next_gets_space: false,
            exp_base: None,
            exp: Span::INVALID,
            name_span: Span::INVALID,
            no_expand,
            rec_scratch: false,
            // Pushed-back and re-read tokens belong to what they came from.
            rec: match self.frames.last() {
                Some(Frame::Macro(m)) => m.rec,
                _ => u32::MAX,
            },
        }));
    }

    /// The location of a copy of `text` in a scratch buffer (one buffer
    /// per distinct string, named `<scratch space>`).
    pub(crate) fn scratch_loc(&mut self, text: &str) -> Option<(FileId, Loc)> {
        if let Some(&f) = self.scratch.get(text) {
            return Some((f, self.sm.loc(f, 0)));
        }
        let mut buf = String::with_capacity(text.len() + 1);
        buf.push_str(text);
        buf.push('\n');
        let f = self.sm.add_virtual(SCRATCH_BUFFER_NAME, buf).ok()?;
        self.scratch.insert(text.into(), f);
        Some((f, self.sm.loc(f, 0)))
    }

    /// The base location of the source-manager entry containing `loc`.
    pub(crate) fn entry_of(&self, loc: Loc) -> Option<Loc> {
        crate::profile::count!(entry_of);
        self.sm.entry_bounds(loc).map(|(base, _)| base)
    }

    /// The distance between the spellings of `lo` and `hi` when their
    /// spelling chains end in the same file at the same depth (`None`
    /// otherwise). O(1) when both are in the same entry.
    pub(crate) fn loc_diff(&self, lo: Loc, hi: Loc) -> Option<u32> {
        crate::profile::count!(loc_diff);
        if let Some(d) = self.sm.same_entry_distance(lo, hi) {
            return Some(d);
        }
        crate::profile::count!(loc_diff_slow);
        self.loc_diff_slow(lo, hi)
    }

    /// [`loc_diff`](Self::loc_diff) without the same-entry fast path:
    /// walks both spelling chains in lockstep down to a file (linear in
    /// the expansion depth). Kept for locations in different entries and
    /// as the reference the fast path is tested against.
    pub(crate) fn loc_diff_slow(&self, lo: Loc, hi: Loc) -> Option<u32> {
        let (mut a, mut b) = (lo, hi);
        while a.is_macro() && b.is_macro() {
            crate::profile::count!(loc_diff_steps);
            a = self.sm.immediate_spelling_loc(a);
            b = self.sm.immediate_spelling_loc(b);
        }
        if a.is_macro() || b.is_macro() {
            return None;
        }
        let (fa, oa) = self.sm.offset_of(a)?;
        let (fb, ob) = self.sm.offset_of(b)?;
        (fa == fb && ob >= oa).then(|| ob - oa)
    }

    /// The spelling of a token (`""` for `Eod` / `Eof`).
    pub(crate) fn spelling(&self, t: &Token) -> std::borrow::Cow<'a, str> {
        if let TokKind::Identifier(s) = t.kind
            && !t.flags.contains(TokFlags::NEEDS_CLEANING)
            && !t.flags.contains(TokFlags::HAS_UCN)
        {
            return std::borrow::Cow::Borrowed(self.interner.as_str(s));
        }
        // A punctuator not spelled as a digraph and without splices or
        // trigraphs is spelled exactly as its primary spelling
        // ([lex.operators]): no source lookup needed.
        if let TokKind::Punct(p) = t.kind
            && !t.flags.contains(TokFlags::NEEDS_CLEANING)
            && !t.flags.contains(TokFlags::DIGRAPH)
        {
            #[cfg(debug_assertions)]
            if let Some(text) = self.sm.span_text(t.span)
                && !text.is_empty()
            {
                debug_assert_eq!(text, p.as_str(), "punctuator spelling");
            }
            return std::borrow::Cow::Borrowed(p.as_str());
        }
        crate::profile::count!(spelling_slow);
        kiln_lex::spelling(self.sm, t, &self.lex_opts)
    }

    /// True if `t` is one of the integer literals or commas an `#embed`
    /// directive produced for the resource's bytes (clang prints these as
    /// one `annot_embed` token).
    pub fn is_embed_byte(&self, t: &Token) -> bool {
        let at = self.sm.spelling_loc(t.span.lo);
        self.sm.offset_of(at).is_some_and(|(f, _)| self.embed_bufs.contains(&f))
    }

    /// True if the top frame is a file frame.
    pub(crate) fn in_file(&self) -> bool {
        matches!(self.frames.last(), Some(Frame::File(_)))
    }

    /// The directive-level lookahead: true if a `Marker` for a message
    /// pragma etc. should be queued (always).
    pub(crate) fn queue(&mut self, m: Marker) {
        self.markers.push_back(m);
    }
}

/// An `Eof` token at `span`.
pub(crate) fn eof_tok(span: Span) -> Token {
    Token { kind: TokKind::Eof, span, flags: TokFlags::empty() }
}

/// Re-export for the other modules.
pub(crate) type Def = Arc<MacroDef>;

/// The source manager's kind for a frame's `system` / `extern_c` flags.
pub(crate) fn file_kind(system: bool, extern_c: bool) -> kiln_source::FileKind {
    match (system, extern_c) {
        (_, true) => kiln_source::FileKind::ExternCSystem,
        (true, false) => kiln_source::FileKind::System,
        (false, false) => kiln_source::FileKind::User,
    }
}

#[cfg(test)]
mod observed_directive_tests {
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_lex::{Interner, Std, TokKind};
    use kiln_source::SourceManager;

    use super::*;

    #[test]
    fn observed_directives_cover_active_skipped_pragma_op_and_ignore_comments_strings() {
        let src = concat!(
            "#define PACK1 _Pragma(\"pack(1)\")\n",
            "%:define DIG 1\n",
            "// comment with splice \\\n",
            "#pragma pack(1)\n",
            "/* block comment\n",
            "#define HIDDEN 1\n",
            "*/\n",
            "const char* s1 = \"#define IN_STR 1\";\n",
            "const char* s2 = R\"(#pragma IN_RAW)\";\n",
            "#if 0\n",
            "#define DEAD_DEF 1\n",
            "#pragma dead_pragma\n",
            "#endif\n",
            "_Pragma(\"pack(2)\")\n",
            "PACK1\n",
        );
        let sm = SourceManager::new();
        let fid = sm.add_virtual("main.cpp", src.to_owned()).unwrap();
        let interner = Interner::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.record_directives = true;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(fid);
        while !matches!(pp.next_item(), PpItem::Token(t) if t.kind == TokKind::Eof) {}
        let obs = pp.observed_directives();
        let summary: Vec<(ObservedDirectiveKind, bool, bool, &str)> = obs
            .iter()
            .filter(|e| e.file == fid)
            .map(|e| (e.kind, e.active, e.taken, &src[e.start as usize..e.end as usize]))
            .collect();
        assert_eq!(
            summary,
            vec![
                (ObservedDirectiveKind::Define, true, true, "#define PACK1 _Pragma(\"pack(1)\")"),
                (ObservedDirectiveKind::Define, true, true, "%:define DIG 1"),
                (ObservedDirectiveKind::If, true, false, "#if 0"),
                (ObservedDirectiveKind::Define, false, false, "#define DEAD_DEF 1"),
                (ObservedDirectiveKind::Pragma, false, false, "#pragma dead_pragma"),
                (ObservedDirectiveKind::Endif, true, true, "#endif"),
                (ObservedDirectiveKind::PragmaOp, true, true, "_Pragma(\"pack(2)\")"),
                (ObservedDirectiveKind::PragmaOp, true, true, "PACK1"),
            ]
        );
        // Verify direct `_Pragma("pack(2)")` and macro-expanded `PACK1` (`pack(1)`)
        // have distinct payload digests!
        let pragmas: Vec<&ObservedDirective> =
            obs.iter().filter(|e| e.kind == ObservedDirectiveKind::PragmaOp).collect();
        assert_eq!(pragmas.len(), 2);
        assert_ne!(pragmas[0].digest, pragmas[1].digest);
    }

    #[test]
    fn observed_directives_expanded_pragma_digests_and_embedded_inactive() {
        let run = |src: &str, parser_pragmas: bool| -> Vec<ObservedDirective> {
            let sm = SourceManager::new();
            let fid = sm.add_virtual("main.cpp", src.to_owned()).unwrap();
            let interner = Interner::new();
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let mut opts = PpOptions::new(Std::Cxx20);
            opts.record_directives = true;
            opts.parser_pragmas = parser_pragmas;
            let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
            pp.enter_main_file(fid);
            while !matches!(pp.next_item(), PpItem::Token(t) if t.kind == TokKind::Eof) {}
            pp.observed_directives().iter().filter(|e| e.file == fid).copied().collect()
        };

        // LOW-1 + WP-4111: shifting line number changes expanded `__LINE__`
        // inside pragmas that macro-expand under compilation (`clang attribute`,
        // `clang loop`, `pack`), while `#pragma omp` is NOT macro-expanded under
        // compilation without `-fopenmp` (so its digest stays equal there, and
        // differs under `-E` / `parser_pragmas = false`).
        let body = concat!(
            "#define STR1(x) #x\n",
            "#define STR(x) STR1(x)\n",
            "#pragma clang attribute push(__attribute__((annotate(STR(__LINE__)))), apply_to = function)\n",
            "#pragma clang attribute pop\n",
            "#pragma omp parallel num_threads(__LINE__)\n",
            "#pragma clang loop unroll_count(__LINE__)\n",
            "#pragma pack(push, __LINE__)\n",
            "#pragma pack(pop)\n",
        );
        let a = run(body, true);
        let b = run(&format!("\n\n{body}"), true);
        let a_pragmas: Vec<u128> = a
            .iter()
            .filter(|e| e.kind == ObservedDirectiveKind::Pragma)
            .map(|e| e.digest)
            .collect();
        let b_pragmas: Vec<u128> = b
            .iter()
            .filter(|e| e.kind == ObservedDirectiveKind::Pragma)
            .map(|e| e.digest)
            .collect();
        assert_eq!(a_pragmas.len(), 6);
        assert_eq!(b_pragmas.len(), 6);
        assert_ne!(a_pragmas[0], b_pragmas[0], "clang attribute __LINE__ digest must differ");
        assert_eq!(a_pragmas[1], b_pragmas[1], "clang attribute pop digest must stay equal");
        assert_eq!(
            a_pragmas[2], b_pragmas[2],
            "omp without -fopenmp is not macro-expanded under parser_pragmas (WP-4111)"
        );
        assert_ne!(a_pragmas[3], b_pragmas[3], "clang loop __LINE__ digest must differ");
        assert_ne!(a_pragmas[4], b_pragmas[4], "pack __LINE__ digest must differ");
        assert_eq!(a_pragmas[5], b_pragmas[5], "pack pop digest must stay equal");

        // Under `-E` (`parser_pragmas = false`), `#pragma omp` IS macro-expanded
        // (WP-4111), so shifting `__LINE__` changes its digest.
        let e_a = run("#pragma omp parallel num_threads(__LINE__)\n", false);
        let e_b = run("\n\n#pragma omp parallel num_threads(__LINE__)\n", false);
        assert_ne!(e_a[0].digest, e_b[0].digest, "omp __LINE__ digest must differ under -E");

        // MED-2a: `#pragma pack(1)` embedded inside macro arguments (`IGN(...)`)
        // hits `pp_embedded_directive` and MUST be recorded with `active == false`.
        let emb = run(concat!("#define IGN(x)\n", "IGN(\n", "#pragma pack(1)\n", ")\n",), true);
        let p = emb
            .iter()
            .find(|e| e.kind == ObservedDirectiveKind::Pragma)
            .expect("embedded pragma recorded");
        assert!(!p.active, "embedded directive dropped by pp_embedded_directive must be inactive");
        assert!(!p.taken, "embedded directive dropped by pp_embedded_directive must not be taken");
    }
}
