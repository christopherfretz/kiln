//! Kiln's front end as a library call (WP-2120 for tooling clients, KF1): one
//! translation unit parsed exactly as `kiln -fsyntax-only` parses it, and
//! a closure called with the parsed unit while everything it borrows is
//! still alive. See `spec/driver.md` "Front-end library entry".
//!
//! The command line goes through the driver's own parser, checks,
//! toolchain, PCH probe and job ([`crate::syntax_cmd::SyntaxJob`]); the
//! entry adds only what a library needs: no file written (no `-o`, no
//! dependency file, no module file, no statistics log, no
//! `-fconstexpr-report=`), diagnostics counted and the first error kept,
//! and a panic returned as [`FrontEndError::Panicked`].
use std::cell::{Cell, RefCell};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

pub use kiln_abi::startup::{
    STATIC_INIT_FACTS_VERSION, StartEmission, StartEntry, StartPhase, StartupRefusal,
    StaticInitFacts, VariableStartup,
};
use kiln_ast::Ast;
use kiln_diag::{Diag, DiagEngine, DiagId, DiagOptions, DiagSink, Diagnostic, Level};
pub use kiln_diag::{
    DiagRecord, EvalFrames, FrameChain, InclusionEnd, InstPhase, InstantiationFrame, MacroChain,
    NoteKind, Physical, PhysicalLoc, PrimaryRange, RecordLocation, SiteLoc, Spelling, Subject,
    SubjectRole, SubjectSite, TokenSite,
};
use kiln_parse::{ParseOptions, ParsedTu, TokenTable};
use kiln_pp::{LookupLog, Preprocessor, SearchEvent};
pub use kiln_pp::{
    SkippedDroppedDirReason, SkippedOpaqueReason, SkippedProbeEntry, SkippedProbeOrigin,
    SkippedProbeOutcome,
};
use kiln_sema::Oven;
use kiln_sema::stack_guard::StackGuard;
use kiln_sema::target::Target;
use kiln_source::symbol::Interner;
use kiln_source::{FileId, Loc, Overlay, SourceManager, Span, WorkDir};

use crate::args::{Action, Args, ModuleHeaderJob};
use crate::compiler_identity::CommandProgram;
use crate::env::Environment;
use crate::gcc_selection::GccSelection;
use crate::pp_cmd::Job;
use crate::syntax_cmd::SyntaxJob;
use crate::toolchain::LangStd;
use crate::{Engines, EntryRules, SharedWriter};

mod parsed_unit;
pub use parsed_unit::ParsedUnit;

/// How one run behaves. `Default` is: diagnostics discarded, no lookup
/// log, a thread of its own, the PCH probe on, the process environment,
/// no preprocessing record, no written-reference table, no declaration-extent
/// table (the namespace layout recorded when both are on), no static-initialization facts, no builtin-macro
/// literal table, no token table, the process's working directory (read
/// once), no overlay, the command line's error limit, the closure not
/// called on a unit cut short.
#[non_exhaustive]
#[derive(Clone)]
#[allow(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct FrontEndOptions {
    /// Diagnostics are also rendered here, as text or JSON as the command
    /// line says, followed by the summary line as `kiln` prints it.
    /// `None` renders nothing.
    pub stderr: Option<SharedWriter>,
    /// Record the header lookups ([`LookupLog`]).
    pub record_lookups: bool,
    /// Run on a new thread whose stack is the command line's
    /// `-fkiln-stack-size=` (else Kiln's default), with the stack guard
    /// installed, as the `kiln` executable does. `false`: run on the
    /// calling thread, which has done both.
    pub own_thread: bool,
    /// clang's PCH probe: `-include <h>` with `<h>.pch` (or `.gch`) next
    /// to it becomes `-include-pch`, which the entry refuses. `false`:
    /// no probe, the header is included as written.
    pub pch_probe: bool,
    /// Expand GNU `@file` response files in the command line, as the `kiln`
    /// executable does (spec/driver.md "Response files"). `false`: the
    /// words are taken as given, an `@x` word is an ordinary word (an
    /// input named `@x`), so every option that reaches the driver is one
    /// of the words the caller passed (WP-2411). A caller that reads the
    /// files itself (from an edited tree, or to learn which it read)
    /// expands them with [`crate::rsp::expand_with`] and turns this off.
    /// With expansion off, a surviving `@word` leaves compiler identity
    /// unable to prove the effective Clang mode.
    pub response_files: bool,
    /// Where the driver reads its environment variables (`KILN_*`,
    /// `PATH`, `SOURCE_DATE_EPOCH`, `HOME`, `XDG_CACHE_HOME`): the
    /// process's, or a fixed set ([`Environment::fixed`]), which the
    /// process environment then never adds to.
    pub environment: Environment,
    /// Keep the preprocessing record (`PpOptions::pp_record`, spec/pp.md
    /// "Preprocessing record"): the closure reads it as
    /// `fe.pp.record()`. Off by default (WP-2110).
    pub pp_record: bool,
    /// Scope of the preprocessing record (`PpOptions::pp_record_scope`,
    /// spec/pp.md "Preprocessing record", WP-3729). Default:
    /// [`kiln_pp::PpRecordScope::Full`].
    pub pp_record_scope: kiln_pp::PpRecordScope,
    /// Shadow preprocessing (`PpOptions::shadow`, spec/pp.md "Shadow
    /// preprocessing", WP-3906): the record's reads say whether they may
    /// differ without the volatile files' directives. Implies the full
    /// record. Default: off.
    pub pp_shadow: Option<kiln_pp::Shadow>,
    /// Resolve header-name operands of skipped-group inclusion directives
    /// (`PpOptions::pp_record_resolve_skipped`, spec/pp.md "Preprocessing
    /// record", WP-3865); implies `pp_record`. Off by default.
    pub pp_record_resolve_skipped: bool,
    /// Record the written-reference table (`ParseOptions::written_refs`,
    /// spec/ast.md §18), as `-fkiln-written-refs` on the command line
    /// does, and print nothing: the closure reads it as
    /// `fe.ast.written_refs`, with the content `-fkiln-dump-written-refs`
    /// prints for the same input. Off by default (WP-2320).
    pub written_refs: bool,
    /// Record the table's substitution keys too
    /// (`ParseOptions::written_ref_keys`, spec/ast.md §18.14), as
    /// `-fkiln-written-ref-keys` on the command line does; implies
    /// `written_refs`. Off by default (WP-3540).
    pub written_ref_keys: bool,
    /// Record the table's lookup-time marks and directive index too
    /// (`ParseOptions::written_ref_marks`, spec/ast.md §18.17), as
    /// `-fkiln-written-ref-marks` on the command line does; implies
    /// `written_refs`. Off by default (WP-3918).
    pub written_ref_marks: bool,
    /// Record discarded-only marks on substitution keys
    /// (`ParseOptions::discard_check`, spec/ast.md §18.14.14), as
    /// `-fkiln-discard-marks=on|off` on the command line does (WP-5473).
    /// `None` (the default) follows the command line (on by default when
    /// substitution keys are recorded). `Some(false)` turns marks off even
    /// when the command line omits the flag or passes `=on`; `Some(true)`
    /// turns marks on even when the command line passes `=off`. An explicit
    /// `Some(_)` replaces whatever the command line selected, the two hidden
    /// two-pass switches (`-fkiln-discard-trials-log=` and
    /// `-fkiln-discard-trials-skip=`) included. Has no
    /// effect when substitution keys are not recorded, and no effect in
    /// [`run_preprocess`] (no semantic analysis).
    pub discard_marks: Option<bool>,
    /// Record the declaration-extent table (`ParseOptions::decl_extents`,
    /// spec/ast.md §19), as `-fkiln-decl-extents` on the command line does,
    /// and print nothing: the closure reads it as `fe.ast.decl_extents`.
    /// Off by default (WP-3694).
    pub decl_extents: bool,
    /// Record the namespace layout (`ParseOptions::ns_layout`, spec/ast.md
    /// §4.3.1), the source evidence of the namespace views, when
    /// `written_refs` and `decl_extents` are both on: on by default. Off
    /// declines it (WP-5457): every other table is recorded as before,
    /// nothing of the layout is, and every namespace view and
    /// requalification query on the unit refuses with its
    /// `LayoutNotRecorded` error (`fe.ast.written_refs.ns_layout_declined()`).
    /// No command-line flag.
    pub ns_layout: bool,
    /// Record the clause-extent table (`ParseOptions::clause_extents`,
    /// spec/ast.md §27), as `-fkiln-clause-extents` on the command line does:
    /// the closure reads it through `kiln_parse::clause_extent::ClauseExtents`
    /// / `fe.ast.clause_extents`. Off by default (WP-3703).
    pub clause_extents: bool,
    /// Record each static variable's static-initialization fact
    /// (`ParseOptions::static_init_facts`, spec/ast.md §25), as
    /// `-fkiln-static-init-facts` on the command line does: the closure
    /// reads it as `fe.ast.static_init_fact(d)`. Off by default
    /// (WP-3650).
    pub static_init_facts: bool,
    /// Record the function-name span table (`ParseOptions::fn_names`,
    /// spec/ast.md §24), as `-fkiln-fn-names` on the command line does,
    /// and print nothing: the closure reads it as `fe.ast.fn_names`
    /// (WP-3280). Off by default.
    pub fn_names: bool,
    /// Record the per-entity odr-use records (`ParseOptions::odr_uses`,
    /// spec/ast.md §29.6), as `-fkiln-odr-uses` on the command line does:
    /// the closure asks `fe.ast.odr_use(d)` (WP-5133). Off by default.
    pub odr_uses: bool,
    /// Record, for each instantiation queued for the end of the unit, the
    /// chain of frames that requested it (`ParseOptions::drain_inst_chains`),
    /// so a diagnostic in the end-of-unit drain carries its
    /// `DiagRecord::instantiation` frames out to the outermost use
    /// (spec/diag.md §10.6, WP-5447). Off by default: such a record's
    /// `instantiation_chain` is then `FrameChain::Partial`.
    pub drain_inst_chains: bool,
    /// Record which builtin macro each literal came from (the
    /// builtin-macro literal table, spec/ast.md §22), as
    /// `-fkiln-builtin-literals` on the command line does: the closure
    /// reads it as `fe.ast.literal_builtin(e)`. Off by default (WP-2821).
    pub builtin_literals: bool,
    /// Record the token table (`ParseOptions::token_table`, spec/parse.md
    /// §2.6): every token the preprocessor delivered to the parser, a
    /// split `>>` as its two `>`s, and the query "does a token start
    /// here" per file. The closure reads it as `fe.token_table`. No
    /// command-line flag sets it. Off by default (WP-2825).
    pub token_table: bool,
    /// Keep the shared bytes each [`Consulted`] entry read
    /// (`Consulted::bytes`, spec/driver.md "Front-end library entry",
    /// WP-3692), without copying or re-reading the file. Off by default:
    /// when off, every `Consulted::bytes` is `None` and no extra
    /// allocation or copy is made.
    pub consulted_bytes: bool,
    /// The directory every relative path of the run opens against (the
    /// main input, `-I` and the other search directories, `-include`,
    /// `#embed`, module files, `@file`s), as clang's `-working-directory`
    /// (spec/driver.md "Working directory"): a value of the run, the
    /// process's current directory is never changed, so runs in different
    /// directories may run at the same time. `None`: the process's current
    /// directory, read once when the run starts. A relative directory is
    /// relative to the process's. A `-working-directory` of the command
    /// line wins, a relative one relative to this one. Names as written
    /// (`__FILE__`, diagnostics, `#line`) stay relative.
    pub working_directory: Option<PathBuf>,
    /// Replacement contents for files of the run (spec/source.md
    /// "Overlay", WP-2390): every read of an overlaid file (the main
    /// input, `#include` by any spelling, `-include`, `#embed`) gets the
    /// overlay's bytes, the run seeing what the same command sees over a
    /// tree in which those files hold them. The source manager reports
    /// such a buffer as `FileOrigin::Overlay`. A run whose overlay
    /// replaces an input of a module file the command line names is
    /// refused (`drv_front_end_overlay_input`). `None` (or an empty
    /// overlay): the disk.
    pub overlay: Option<Arc<Overlay>>,
    /// The unit's error limit (spec/driver.md "Front-end library entry",
    /// WP-5444): `None` keeps the command line's `-ferror-limit=` (else
    /// the driver's default, 19); `Some(0)` is no limit; `Some(n)` stops
    /// the unit at its `n + 1`th error, as `-ferror-limit=n`. When set it
    /// wins over a `-ferror-limit=` of the command line. Whether the unit
    /// was cut short is [`FrontEndReport::unit_end`].
    pub error_limit: Option<u32>,
    /// Call the closure on a unit that was cut short too (spec/driver.md
    /// "Front-end library entry", WP-5444). Off (the default): the closure
    /// is called only on a [`UnitEnd::Complete`] unit, and the report's
    /// `value` is `Some` exactly then. On: it is also called on a unit cut
    /// short, with [`FrontEnd::unit_end`] saying so, and its value is kept;
    /// nothing is promised about the tables it shows beyond the
    /// preprocessing record's stopped-early answers (WP-5422).
    pub call_on_cut_short: bool,
}

impl Default for FrontEndOptions {
    fn default() -> FrontEndOptions {
        FrontEndOptions {
            stderr: None,
            record_lookups: false,
            own_thread: true,
            pch_probe: true,
            response_files: true,
            environment: Environment::process(),
            pp_record: false,
            pp_record_scope: kiln_pp::PpRecordScope::Full,
            pp_shadow: None,
            pp_record_resolve_skipped: false,
            written_refs: false,
            written_ref_keys: false,
            written_ref_marks: false,
            discard_marks: None,
            decl_extents: false,
            ns_layout: true,
            clause_extents: false,
            static_init_facts: false,
            fn_names: false,
            odr_uses: false,
            drain_inst_chains: false,
            builtin_literals: false,
            token_table: false,
            consulted_bytes: false,
            working_directory: None,
            overlay: None,
            error_limit: None,
            call_on_cut_short: false,
        }
    }
}

impl std::fmt::Debug for FrontEndOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrontEndOptions")
            .field("stderr", &self.stderr.is_some())
            .field("record_lookups", &self.record_lookups)
            .field("own_thread", &self.own_thread)
            .field("pch_probe", &self.pch_probe)
            .field("response_files", &self.response_files)
            .field("environment", &self.environment)
            .field("pp_record", &self.pp_record)
            .field("pp_record_scope", &self.pp_record_scope)
            .field("pp_shadow", &self.pp_shadow)
            .field("pp_record_resolve_skipped", &self.pp_record_resolve_skipped)
            .field("written_refs", &self.written_refs)
            .field("written_ref_keys", &self.written_ref_keys)
            .field("written_ref_marks", &self.written_ref_marks)
            .field("discard_marks", &self.discard_marks)
            .field("decl_extents", &self.decl_extents)
            .field("ns_layout", &self.ns_layout)
            .field("clause_extents", &self.clause_extents)
            .field("static_init_facts", &self.static_init_facts)
            .field("fn_names", &self.fn_names)
            .field("odr_uses", &self.odr_uses)
            .field("drain_inst_chains", &self.drain_inst_chains)
            .field("builtin_literals", &self.builtin_literals)
            .field("token_table", &self.token_table)
            .field("consulted_bytes", &self.consulted_bytes)
            .field("working_directory", &self.working_directory)
            .field("overlay", &self.overlay)
            .field("error_limit", &self.error_limit)
            .field("call_on_cut_short", &self.call_on_cut_short)
            .finish()
    }
}

/// What the closure sees: the state of one translation unit when its AST
/// is final. References only, valid inside the call.
#[non_exhaustive]
pub struct FrontEnd<'r, 'sm> {
    /// The unit's source manager: every file read, every macro expansion.
    pub sm: &'sm SourceManager,
    /// The interner of the unit's identifiers.
    pub interner: &'r Arc<Interner>,
    /// The job's diagnostics engine (what it reported so far; more may be
    /// emitted through it).
    pub diags: &'r DiagEngine<'sm>,
    /// The AST.
    pub ast: &'r Ast,
    pub(crate) sema: Option<&'r kiln_sema::FinishedSema<'r, 'sm>>,
    /// The constant evaluator's state.
    pub oven: &'r Oven,
    /// The preprocessor at the end of the unit (its macro table, the
    /// files it entered).
    pub pp: &'r Preprocessor<'sm, 'r>,
    /// The target.
    pub target: &'r Target,
    /// The language standard of the input.
    pub lang: &'r LangStd,
    /// The parser's options, as the job set them.
    pub parse_options: &'r ParseOptions,
    /// The main file, once entered.
    pub main_file: Option<FileId>,
    /// Tokens the preprocessor delivered to the parser, the end of file
    /// not counted ([`ParsedTu::tokens`]: after a fatal error, the ones
    /// before it plus the one the preprocessor returned with it).
    pub tokens: u64,
    /// The token table, when `FrontEndOptions::token_table` was set
    /// ([`ParsedTu::token_table`], spec/parse.md §2.6): the tokens of
    /// this unit, not those of a PCH prefix or an imported module file.
    pub token_table: Option<&'r TokenTable>,
    /// Paths the result depends on: every `#embed` read (even when the
    /// preprocessor also entered the file) and every `__has_include` /
    /// `__has_embed` hit of a file the preprocessor did not enter, in the
    /// order met (reads of the same path with identical content merge into
    /// one, upgrading a probe to an embed; a differing content gets its
    /// own entry).
    pub consulted: &'r [Consulted],
    /// The lookup log, when `record_lookups` was set.
    pub lookups: Option<&'r LookupLog>,
    /// Declaration-entry/exit ambient-state log recorded when §19 declaration
    /// extents are enabled (default empty otherwise; WP-3994, Rule A-sample).
    pub ambient_log: &'r kiln_sema::AmbientLog,
    /// Rule A-pattern debug counter: `Sema::ambient()` reads while an
    /// instantiation frame was active.
    pub ambient_in_inst_reads: u64,
    /// Rule C-sema semantic coordinate reads logged when §19 declaration
    /// extents are enabled (empty otherwise; WP-3994).
    pub pos_reads: &'r [kiln_sema::PosRead],
    /// Per-declaration semantic answer log recorded while checking
    /// declarations when §19 declaration extents are enabled
    /// (spec/ast.md §4.3.3, WP-3994 r7).
    pub answers: &'r kiln_ast::exact_map::AnswerLog,
    /// `ORDERED` pragmas (`#pragma weak`, `#pragma redefine_extname`) recorded
    /// in TU order when §19 declaration extents are enabled (empty otherwise;
    /// WP-3994).
    pub ordered_pragmas: &'r [kiln_sema::OrderedPragmaEvent],
    /// Error/fatal diagnostics `(DiagId, message)` observed during this run
    /// (empty on clean compiles; WP-3994).
    pub(crate) error_diags: &'r [(Option<DiagId>, String)],
    /// The parsed driver arguments of this run (expanded `argv`, working
    /// directory, sysroot, `-fmodule-file` map, environment, etc.).
    pub(crate) args: &'r Args,
    /// Realized header search list identity ([`kiln_pp::SearchList::identity_text`]).
    pub(crate) search_identity: &'r str,
    /// The GCC installation whose headers the unit read, and why that one
    /// (WP-5681). [`crate::gcc_selection::gcc_selection`] gives it without
    /// a parse.
    pub gcc: &'r GccSelection,
    /// How far the unit got: [`UnitEnd::Complete`], unless
    /// [`FrontEndOptions::call_on_cut_short`] is set (WP-5444).
    pub unit_end: &'r UnitEnd,
}

impl FrontEnd<'_, '_> {
    /// Cumulative, deterministically sorted (by `path` bytes) snapshot of all
    /// candidate paths probed outside entered files during post-parse queries
    /// on this unit (WP-5477, `spec/ast.md` §4.3.1).
    ///
    /// Returns `Some(Vec::new())` when no post-parse query has probed any
    /// skipped header (including when the unit was parsed without a
    /// preprocessing record), and `None` only if a custom
    /// [`kiln_pp::SkippedIncludeLookup`] does not record probes.
    #[must_use]
    pub fn skipped_probes(&self) -> Option<Vec<SkippedProbeEntry>> {
        match self.pp.record() {
            Some(pp) => pp.skipped_probes(),
            None => Some(Vec::new()),
        }
    }
}

impl std::fmt::Debug for FrontEnd<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrontEnd")
            .field("files", &self.sm.file_count())
            .field("main_file", &self.main_file)
            .field("tokens", &self.tokens)
            .field("token_table", &self.token_table.map(TokenTable::len))
            .field("consulted", &self.consulted)
            .field("lookups", &self.lookups.is_some())
            .field("unit_end", &self.unit_end)
            .finish_non_exhaustive()
    }
}

/// What [`run_preprocess`]'s closure sees: the state of one preprocessed unit
/// once the preprocessor has drained to end of file. References only, valid
/// inside the call.
#[non_exhaustive]
pub struct PreprocessUnit<'r, 'sm> {
    /// The unit's source manager: every file read, every macro expansion.
    pub sm: &'sm SourceManager,
    /// The interner of the unit's identifiers.
    pub interner: &'r Arc<Interner>,
    /// The job's diagnostics engine (what it reported so far; more may be
    /// emitted through it).
    pub diags: &'r DiagEngine<'sm>,
    /// The preprocessor at the end of the unit (its macro table, the files it
    /// entered, and [`Preprocessor::record`] when recording was enabled).
    pub pp: &'r Preprocessor<'sm, 'r>,
    /// The target.
    pub target: &'r Target,
    /// The GCC installation of the unit (as [`FrontEnd::gcc`]).
    pub gcc: &'r GccSelection,
    /// The language standard of the input.
    pub lang: &'r LangStd,
    /// Whether the input ran in assembler-with-cpp mode (`.S`, `.sx`,
    /// `-x assembler-with-cpp`).
    pub asm: bool,
    /// The main file, once entered.
    pub main_file: Option<FileId>,
    /// Tokens the preprocessor delivered before end of file.
    pub tokens: u64,
    /// Macro-expanded output tokens `(location, spelling)` collected while
    /// draining when a `Full`-scope preprocessing record is enabled (empty
    /// otherwise), matching `-E -fkiln-dump-pp-record`.
    pub macro_tokens: &'r [(Loc, String)],
    /// Paths the result depends on: every `#embed` read (even when the
    /// preprocessor also entered the file) and every `__has_include` /
    /// `__has_embed` hit of a file the preprocessor did not enter, in the
    /// order met (same types and rule as [`FrontEnd::consulted`]).
    pub consulted: &'r [Consulted],
    /// The lookup log, when `FrontEndOptions::record_lookups` was set
    /// (same type as [`FrontEnd::lookups`]).
    pub lookups: Option<&'r LookupLog>,
    /// How far the unit got: [`UnitEnd::Complete`], unless
    /// [`FrontEndOptions::call_on_cut_short`] is set.
    pub unit_end: &'r UnitEnd,
}

impl std::fmt::Debug for PreprocessUnit<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreprocessUnit")
            .field("files", &self.sm.file_count())
            .field("asm", &self.asm)
            .field("main_file", &self.main_file)
            .field("tokens", &self.tokens)
            .field("macro_tokens", &self.macro_tokens.len())
            .field("consulted", &self.consulted)
            .field("lookups", &self.lookups.is_some())
            .field("unit_end", &self.unit_end)
            .finish_non_exhaustive()
    }
}

/// A path the unit consulted: an `#embed` read, or a `__has_include` /
/// `__has_embed` hit of a file the preprocessor did not enter.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Consulted {
    /// How it was consulted.
    pub kind: ConsultedKind,
    /// The path as header search found it.
    pub path: String,
    /// What the front end read there; `None` when it read nothing (a
    /// `__has_include` hit whose buffer is not loaded).
    pub content: Option<Content>,
    /// The shared bytes of this read when
    /// [`FrontEndOptions::consulted_bytes`] was set (`None` when off, or
    /// when `content` is `None`).
    pub bytes: Option<Arc<[u8]>>,
}

/// The bytes of a [`Consulted`] path as the front end read them, by size
/// and digest, so a caller need not read the file again to know what the
/// unit saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Content {
    /// The size in bytes.
    pub size: u64,
    /// The 128-bit FNV-1a hash of the bytes ([`content_digest`]): a
    /// change detector, not a cryptographic digest.
    pub digest: u128,
}

impl Content {
    /// The content of `bytes`.
    pub fn of(bytes: &[u8]) -> Content {
        Content {
            size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
            digest: content_digest(bytes),
        }
    }
}

/// The 128-bit FNV-1a hash of `bytes` ([`Content::digest`]).
pub fn content_digest(bytes: &[u8]) -> u128 {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    bytes.iter().fold(OFFSET, |h, &b| (h ^ u128::from(b)).wrapping_mul(PRIME))
}

/// How a [`Consulted`] path was consulted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConsultedKind {
    /// Found by `__has_include` or `__has_embed` and not otherwise read.
    Probe,
    /// The resource of an `#embed`.
    Embed,
}

/// The outcome of [`run_front_end`]. Equality compares the compile outcome
/// and excludes the worker CPU measurement.
#[derive(Clone, Debug)]
pub struct FrontEndReport<R> {
    /// The closure's result: `Some` exactly when `unit_end` is
    /// [`UnitEnd::Complete`] (spec/driver.md "Front-end library entry",
    /// WP-5444). `None`: no parse happened (the driver refused the command
    /// line, or the job stopped before parsing), or the unit was cut
    /// short, when the closure is not called (unless
    /// [`FrontEndOptions::call_on_cut_short`] is set). [`Self::into_value`]
    /// says which.
    ///
    /// The one exception is [`std_config`]'s report: it parses no unit,
    /// so its `unit_end` is [`UnitEnd::NotParsed`], and its value is the
    /// configuration (`Some` unless the driver refused the standard or
    /// the toolchain). [`Self::into_value`] on it returns
    /// `Err(Withheld::NotParsed)`: read `value` there.
    pub value: Option<R>,
    /// Errors of the driver and of the job together (fatal errors
    /// included).
    pub errors: u32,
    /// Warnings of the driver and of the job together.
    pub warnings: u32,
    /// A fatal error was reported.
    pub fatal: bool,
    /// The part of `errors` reported before any job ran.
    pub driver_errors: u32,
    /// The first diagnostic of level error or fatal, in the order emitted.
    pub first_error: Option<FirstError>,
    /// Every diagnostic emitted by the driver and job (errors, warnings, and
    /// remarks, each with its attached and macro-expansion notes), in emission
    /// order, with both presumed and typed physical locations (WP-5218).
    pub diagnostics: Vec<DiagRecord>,
    /// The entries of `FrontEndOptions::overlay` whose loader
    /// ([`Overlay::replace_with`], [`Overlay::create_with`]) failed when
    /// this run read them, each with the loader's error text, in the
    /// order read. A file whose loader failed is not found in the run, so
    /// a run with any is void: its diagnostics are not the tree's. A
    /// parsed unit with any is [`CutCause::OverlayLoad`]; a main file
    /// whose loader failed leaves the unit [`UnitEnd::NotParsed`].
    pub overlay_failures: Vec<(PathBuf, String)>,
    /// Whether the unit was processed to its end, and if not, where and
    /// why it was cut short (spec/driver.md "Front-end library entry",
    /// WP-5444). Only a [`UnitEnd::Complete`] unit has a value: nothing
    /// per site of a unit cut short is handed out.
    pub unit_end: UnitEnd,
    /// CPU nanoseconds charged to the Linux `kiln-front-end` worker since
    /// creation, sampled after compiler teardown and before thread exit.
    /// Zero when this call did not start a worker or its clock is unavailable.
    pub thread_cpu: u64,
}

impl<R: PartialEq> PartialEq for FrontEndReport<R> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
            && self.errors == other.errors
            && self.warnings == other.warnings
            && self.fatal == other.fatal
            && self.driver_errors == other.driver_errors
            && self.first_error == other.first_error
            && self.diagnostics == other.diagnostics
            && self.overlay_failures == other.overlay_failures
            && self.unit_end == other.unit_end
    }
}

impl<R: Eq> Eq for FrontEndReport<R> {}

impl<R> FrontEndReport<R> {
    /// The closure's value of a [`UnitEnd::Complete`] unit, else why there
    /// is none (spec/driver.md "Front-end library entry", WP-5444). With
    /// [`FrontEndOptions::call_on_cut_short`] set, a unit cut short gives
    /// [`Withheld::CutShort`] even though the closure was called.
    ///
    /// Not for [`std_config`]'s report, the one exception to "a value
    /// exactly on a complete unit": its `unit_end` is
    /// [`UnitEnd::NotParsed`], so this returns `Err(Withheld::NotParsed)`
    /// even when it holds the configuration; read
    /// [`FrontEndReport::value`] there.
    pub fn into_value(self) -> Result<R, Withheld> {
        match self.unit_end {
            UnitEnd::Complete => self.value.ok_or(Withheld::NotParsed),
            UnitEnd::CutShort(c) => Err(Withheld::CutShort(c)),
            UnitEnd::NotParsed => Err(Withheld::NotParsed),
        }
    }
}

/// Why a report has no value ([`FrontEndReport::into_value`], WP-5444).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Withheld {
    /// The unit was cut short ([`UnitEnd::CutShort`]): the closure was not
    /// called.
    CutShort(CutShort),
    /// No unit was parsed ([`UnitEnd::NotParsed`]).
    NotParsed,
}

/// The first error of a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstError {
    /// Its id; `None` for a free-text diagnostic.
    pub id: Option<DiagId>,
    /// The structured template arguments of this diagnostic, if any.
    pub args: Vec<String>,
    /// The message as the text sink prints it after `error: ` (with the
    /// ` [option]` suffix when the command line shows options).
    pub message: String,
    /// Presumed position as the text sink prints it; `None` for a
    /// diagnostic without a location.
    pub at: Option<Position>,
    /// Typed physical location of the error, unaffected by `#line` directives
    /// (WP-5218).
    pub physical: Physical,
}

/// A presumed position: file and line after `#line`, the column in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Position {
    /// The presumed file name.
    pub file: String,
    /// The presumed line, from 1.
    pub line: u32,
    /// The column, from 1, in bytes.
    pub column: u32,
}

/// How far a run processed its unit ([`FrontEndReport::unit_end`],
/// spec/driver.md "Front-end library entry", WP-5444).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnitEnd {
    /// Processed to its end: the parser read the whole input, the
    /// end-of-unit instantiations ran to completion, no fatal error was
    /// emitted and no overlay loader failed. The only unit the closure
    /// sees by default; every site has its verdict (errors and the
    /// written-reference table's own gaps aside).
    Complete,
    /// Not processed to its end ([`CutShort`]): the closure was not
    /// called, unless [`FrontEndOptions::call_on_cut_short`] is set.
    CutShort(CutShort),
    /// No unit was parsed, whatever the reason: the driver refused the
    /// command line, or the job stopped before parsing (an unreadable
    /// input, an unsupported target); the closure was not called. No site
    /// has a verdict. The report may carry a fatal record of the job's
    /// engine (spec/driver.md "Front-end library entry", WP-5444): source
    /// text given as a module file (`pp_not_module_file`), a main file
    /// that is a directory (`drv_cannot_read_input`), a header unit not
    /// found (`drv_module_header_not_found`), and a main file whose
    /// overlay loader failed (`drv_cannot_read_input`, with its entry in
    /// [`FrontEndReport::overlay_failures`]: the unit stays `NotParsed`).
    /// A missing main file is reported by the driver with no fatal record.
    ///
    /// So a fatal record or an overlay failure means "cut short" only for
    /// a unit that was parsed: [`UnitEnd::Complete`] has neither, and a
    /// parsed unit is [`UnitEnd::CutShort`] exactly when it has either.
    NotParsed,
}

impl UnitEnd {
    /// Whether the unit was processed to its end.
    pub fn is_complete(&self) -> bool {
        matches!(self, UnitEnd::Complete)
    }

    /// The cut-short record, when the unit was cut short.
    pub fn cut_short(&self) -> Option<&CutShort> {
        match self {
            UnitEnd::CutShort(c) => Some(c),
            UnitEnd::Complete | UnitEnd::NotParsed => None,
        }
    }
}

/// A unit that was not processed to its end ([`UnitEnd::CutShort`]).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutShort {
    /// Why.
    pub cause: CutCause,
    /// Where the fatal error was reported, for the record: no rule orders
    /// a site against it (positions in different files have no order),
    /// and nothing per site of the unit is handed out
    /// (spec/driver.md "Front-end library entry").
    pub at: CutPoint,
    /// The fatal error came before the end-of-unit instantiations
    /// finished: on every cut in the parse and on a cut in the drain
    /// ([`kiln_parse::UnitStop::instantiation_cut`]). With
    /// [`FrontEndOptions::call_on_cut_short`], the rows and verdicts that
    /// come from instantiation (per-specialization and substitution-key
    /// rows, instantiation verdicts) are incomplete for every site.
    pub instantiation_cut: bool,
}

/// Why a unit was cut short ([`CutShort::cause`]).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutCause {
    /// The error limit ([`FrontEndOptions::error_limit`], `-ferror-limit=`)
    /// was reached: the error that reached it (`error`, its id) was
    /// replaced by the fatal `diag_too_many_errors`.
    ErrorLimit {
        /// The id of the error that reached the limit.
        error: DiagId,
    },
    /// A fatal diagnostic, by id: a missing `#include` (`pp_file_not_found`),
    /// a module file that cannot be used, the template instantiation depth
    /// (`sema_template_recursion_depth`), the stack guard
    /// (`sema_stack_exhausted`), an error made fatal by `-Wfatal-errors` or
    /// `#pragma clang diagnostic fatal`.
    Fatal(DiagId),
    /// An overlay entry's loader failed ([`FrontEndReport::overlay_failures`]):
    /// the run did not read the tree the caller described
    /// ([`CutPoint::Unlocated`]). Among the causes of a parsed unit cut
    /// short it wins over the others; a unit not parsed (the main file's
    /// loader failed) stays [`UnitEnd::NotParsed`].
    OverlayLoad,
    /// Preprocessing emitted a non-fatal error diagnostic ([`run_preprocess`]):
    /// the id of the first error (such as `#error` or an unterminated `#if`).
    Error(Option<DiagId>),
    /// The preprocessing record carries one or more disqualifying
    /// coverage-gap flags ([`run_preprocess`], [`RecordGap`]):
    /// `TRUNCATED`, `LOC_SPACE_EXHAUSTED`, or `RESTORED`.
    /// `SHADOW_INCOMPLETE` alone is not a disqualifying gap.
    RecordGap(RecordGap),
}

/// Disqualifying coverage-gap flags on a preprocessing record
/// ([`CutCause::RecordGap`], [`run_preprocess`]).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecordGap {
    /// [`kiln_pp::RecordFlags::TRUNCATED`] was set on the record.
    pub truncated: bool,
    /// [`kiln_pp::RecordFlags::LOC_SPACE_EXHAUSTED`] was set on the record.
    pub loc_space_exhausted: bool,
    /// [`kiln_pp::RecordFlags::RESTORED`] was set on the record (a restored
    /// PCH prefix or preprocessor state without a complete carried record).
    pub restored: bool,
    /// Why [`Self::restored`] was set ([`kiln_pp::PpRecord::restored_why`]);
    /// empty when [`Self::restored`] is `false`.
    pub restored_why: kiln_pp::RestoredWhy,
}

impl RecordGap {
    /// The disqualifying coverage-gap flags of `rec`, or `None` when none is
    /// set. [`kiln_pp::RecordFlags::SHADOW_INCOMPLETE`] alone is excluded.
    pub fn from_record(rec: &kiln_pp::PpRecord) -> Option<RecordGap> {
        Self::from_flags(rec.gaps(), rec.restored_why())
    }

    /// The disqualifying coverage-gap flags in `(flags, restored_why)`, or
    /// `None` when none is set. [`kiln_pp::RecordFlags::SHADOW_INCOMPLETE`]
    /// alone is excluded.
    pub fn from_flags(
        flags: kiln_pp::RecordFlags,
        restored_why: kiln_pp::RestoredWhy,
    ) -> Option<RecordGap> {
        let gap = RecordGap {
            truncated: flags.contains(kiln_pp::RecordFlags::TRUNCATED),
            loc_space_exhausted: flags.contains(kiln_pp::RecordFlags::LOC_SPACE_EXHAUSTED),
            restored: flags.contains(kiln_pp::RecordFlags::RESTORED),
            restored_why: if flags.contains(kiln_pp::RecordFlags::RESTORED) {
                restored_why
            } else {
                kiln_pp::RestoredWhy::empty()
            },
        };
        (gap.truncated || gap.loc_space_exhausted || gap.restored).then_some(gap)
    }
}

/// Where parsing stopped ([`CutShort::at`]).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CutPoint {
    /// The physical position (file and byte offset, unaffected by `#line`)
    /// at which the unit stopped: where the fatal diagnostic was reported
    /// or, for the error limit, the error that reached it; inside a macro
    /// expansion, the outermost expansion's site. Informational: no site
    /// is ordered against it.
    At(PhysicalLoc),
    /// The whole input was parsed; the fatal error came in the
    /// end-of-unit work (instantiation, its checks), or after it.
    /// [`CutShort::instantiation_cut`] says whether instantiation finished.
    EndOfUnit,
    /// No position can be given: the fatal diagnostic (or the error that
    /// reached the limit) has no physical source location (a buffer the
    /// compiler built, no location, ambiguous candidates), or the cause
    /// voids the whole run ([`CutCause::OverlayLoad`]).
    Unlocated,
}

/// Why [`run_front_end`] returned no report.
#[derive(Debug)]
#[non_exhaustive]
pub enum FrontEndError {
    /// The front end or the closure panicked; the payload as text.
    Panicked(String),
    /// The thread could not be started.
    Thread(std::io::Error),
    /// The command line does not name exactly one source input.
    NotOneInput,
    /// The command line's action is not `-fsyntax-only`.
    NotSyntaxOnly,
    /// The command line's action is not `-E`.
    NotPreprocess,
    /// An `@file` of the command line failed to expand
    /// (`FrontEndOptions::response_files`; the driver prints this text
    /// and exits with 1).
    ResponseFile(crate::rsp::RspError),
    /// [`FrontEndOptions::working_directory`] could not be resolved or is
    /// not an existing directory (WP-3693).
    WorkingDirectory {
        /// The directory configured in [`FrontEndOptions::working_directory`].
        path: PathBuf,
        /// The underlying I/O error.
        source: std::io::Error,
    },
}

impl std::fmt::Display for FrontEndError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FrontEndError::Panicked(m) => write!(f, "the front end panicked: {m}"),
            FrontEndError::Thread(e) => write!(f, "cannot create the front-end thread: {e}"),
            FrontEndError::NotOneInput => f.write_str("the command line has not one source input"),
            FrontEndError::NotSyntaxOnly => f.write_str("the command line is not -fsyntax-only"),
            FrontEndError::NotPreprocess => f.write_str("the command line is not -E"),
            FrontEndError::ResponseFile(e) => write!(f, "{e}"),
            FrontEndError::WorkingDirectory { path, source } => {
                write!(f, "cannot use working directory '{}': {source}", path.display())
            }
        }
    }
}

impl std::error::Error for FrontEndError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            FrontEndError::Thread(e) => Some(e),
            FrontEndError::WorkingDirectory { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Parses the one input of `command_line` (the arguments after the
/// program name, GNU `@file`s expanded unless `options.response_files` is
/// off) as `kiln -fsyntax-only` would and
/// calls `f` when the AST is final. `argv0` picks the driver mode and any
/// inferred `-fclang-compat` level as the executable's name does
/// (`kiln++` is C++, `clang++-19` infers `-fclang-compat=19`).
///
/// # Errors
///
/// [`FrontEndError::NotSyntaxOnly`] / [`FrontEndError::NotOneInput`] for
/// a command line that is not one `-fsyntax-only` job;
/// [`FrontEndError::WorkingDirectory`] when `options.working_directory`
/// is set and cannot be resolved or is not an existing directory;
/// [`FrontEndError::ResponseFile`] for an `@file` that cannot be read;
/// [`FrontEndError::Panicked`] when the front end or `f` panicked;
/// [`FrontEndError::Thread`] when `own_thread` could not start one. A
/// command line the driver rejects is not an error: the report says so.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the options belong to the call (the entry's signature): they own the overlay"
)]
pub fn run_front_end<R: Send>(
    argv0: &str,
    command_line: &[String],
    options: FrontEndOptions,
    f: impl FnOnce(&FrontEnd<'_, '_>) -> R + Send,
) -> Result<FrontEndReport<R>, FrontEndError> {
    run_front_end_unit(argv0, command_line, options, |unit| f(&unit.front_end()))
}

/// [`run_front_end`] with the unit itself instead of a view of it: `f`
/// takes the [`ParsedUnit`], reads it through [`ParsedUnit::front_end`],
/// and can ask it for what adds to it
/// ([`ParsedUnit::static_init_facts`]).
///
/// # Errors
///
/// [`run_front_end`]'s.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the options belong to the call (the entry's signature): they own the overlay"
)]
pub fn run_front_end_unit<R: Send>(
    argv0: &str,
    command_line: &[String],
    mut options: FrontEndOptions,
    f: impl FnOnce(ParsedUnit<'_, '_>) -> R + Send,
) -> Result<FrontEndReport<R>, FrontEndError> {
    let (base, command_line) = prepare_entry_command_line(argv0, command_line, &mut options)?;
    run_unit_with_fixed_clock(argv0, &command_line, options, &base, None, f)
}

/// Resolves the base working directory and expands GNU `@file` response files
/// when `options.response_files` is set. Shared by [`run_front_end`] and
/// [`run_preprocess`].
fn prepare_entry_command_line<'a>(
    argv0: &str,
    command_line: &'a [String],
    options: &mut FrontEndOptions,
) -> Result<(WorkDir, std::borrow::Cow<'a, [String]>), FrontEndError> {
    let base = options.base_work_dir()?;
    if options.response_files {
        let expanded = crate::rsp::expand_driver_args(argv0, command_line, &base)
            .map_err(FrontEndError::ResponseFile)?;
        options.response_files = expanded.expanded;
        Ok((base, std::borrow::Cow::Owned(expanded.words)))
    } else {
        Ok((base, std::borrow::Cow::Borrowed(command_line)))
    }
}

/// Crate-internal variant of [`run_front_end`] that injects a fixed
/// `(__DATE__, __TIME__)` pair into the preprocessor when the command line did
/// not already fix reproducible time (used by [`crate::exact_path`] for D5).
/// The caller has already expanded `command_line` against `base` when
/// `options.response_files` is true.
#[allow(clippy::needless_pass_by_value, reason = "matches run_front_end: options own the overlay")]
pub(crate) fn run_front_end_with_fixed_clock<R: Send>(
    argv0: &str,
    command_line: &[String],
    options: FrontEndOptions,
    base: &WorkDir,
    fixed_date_time: Option<(String, String)>,
    f: impl FnOnce(&FrontEnd<'_, '_>) -> R + Send,
) -> Result<FrontEndReport<R>, FrontEndError> {
    run_unit_with_fixed_clock(argv0, command_line, options, base, fixed_date_time, |unit| {
        f(&unit.front_end())
    })
}

/// [`run_front_end_with_fixed_clock`] for [`run_front_end_unit`].
#[allow(clippy::needless_pass_by_value, reason = "matches run_front_end: options own the overlay")]
fn run_unit_with_fixed_clock<R: Send>(
    argv0: &str,
    command_line: &[String],
    options: FrontEndOptions,
    base: &WorkDir,
    fixed_date_time: Option<(String, String)>,
    f: impl FnOnce(ParsedUnit<'_, '_>) -> R + Send,
) -> Result<FrontEndReport<R>, FrontEndError> {
    run_on_worker(command_line, options.own_thread, || {
        run_here(argv0, command_line, &options, base, fixed_date_time.as_ref(), f)
    })
}

/// Runs the one `-E` preprocessing job of `command_line` (the arguments after
/// the program name, GNU `@file`s expanded unless `options.response_files` is
/// off) without parsing, drains the preprocessor to end of file, and calls `f`
/// with the finished [`PreprocessUnit`] while everything it borrows is still
/// alive (spec/driver.md "Preprocessing library entry", WP-5469).
///
/// Accepts one input of kind C, C++ (including headers), or assembler-with-cpp
/// (`.S`, `.sx`, `-x assembler-with-cpp`). Output options (`-o`, `-MD`, `-MMD`,
/// `-MF`, `-MT`, `-MQ`, `-MP`, etc.) are ignored: no file is written and no
/// `-E` text is printed to standard output or standard error.
///
/// # Errors
///
/// [`FrontEndError::NotPreprocess`] / [`FrontEndError::NotOneInput`] for a
/// command line that is not one `-E` preprocessing job on one eligible input
/// (refuses non-`-E` actions, `-M`/`-MM`, `--help`, `-###`, `--version`,
/// toolchain probes, plain `.s` / `-x assembler`, `-`, zero inputs, or more
/// than one input before anything runs);
/// [`FrontEndError::WorkingDirectory`] when `options.working_directory` is set
/// and cannot be resolved or is not an existing directory;
/// [`FrontEndError::ResponseFile`] for an `@file` that cannot be read;
/// [`FrontEndError::Panicked`] when preprocessing or `f` panicked;
/// [`FrontEndError::Thread`] when `own_thread` could not start one. A command
/// line the driver rejects is not an error: the report says so.
#[allow(
    clippy::needless_pass_by_value,
    reason = "matches run_front_end: the options belong to the call and own the overlay"
)]
pub fn run_preprocess<R: Send>(
    argv0: &str,
    command_line: &[String],
    mut options: FrontEndOptions,
    f: impl FnOnce(&PreprocessUnit<'_, '_>) -> R + Send,
) -> Result<FrontEndReport<R>, FrontEndError> {
    let (base, command_line) = prepare_entry_command_line(argv0, command_line, &mut options)?;
    run_preprocess_with_fixed_clock(argv0, &command_line, options, &base, None, f)
}

/// Crate-internal variant of [`run_preprocess`] that injects a fixed
/// `(__DATE__, __TIME__)` pair into the preprocessor when the command line did
/// not already fix reproducible time. The caller has already expanded
/// `command_line` against `base` when `options.response_files` is true.
#[allow(clippy::needless_pass_by_value, reason = "matches run_preprocess: options own the overlay")]
pub(crate) fn run_preprocess_with_fixed_clock<R: Send>(
    argv0: &str,
    command_line: &[String],
    options: FrontEndOptions,
    base: &WorkDir,
    fixed_date_time: Option<(String, String)>,
    f: impl FnOnce(&PreprocessUnit<'_, '_>) -> R + Send,
) -> Result<FrontEndReport<R>, FrontEndError> {
    run_on_worker(command_line, options.own_thread, || {
        run_preprocess_here(argv0, command_line, &options, base, fixed_date_time.as_ref(), f)
    })
}

/// Runs `work` on the calling thread (`own_thread == false`, catching panics)
/// or on a scoped `kiln-front-end` worker thread with stack guard and CPU
/// accounting (`own_thread == true`).
fn run_on_worker<R: Send>(
    command_line: &[String],
    own_thread: bool,
    work: impl FnOnce() -> Result<FrontEndReport<R>, FrontEndError> + Send,
) -> Result<FrontEndReport<R>, FrontEndError> {
    if !own_thread {
        return panic::catch_unwind(AssertUnwindSafe(work))
            .unwrap_or_else(|p| Err(FrontEndError::Panicked(payload_text(&*p))));
    }
    let size = crate::templ_opts::stack_size_of(command_line);
    std::thread::scope(|s| {
        let h = std::thread::Builder::new()
            .name("kiln-front-end".into())
            .stack_size(size)
            .spawn_scoped(s, || {
                StackGuard::install(size);
                let mut result = work();
                // The compiler state and any unused callback have been dropped.
                if let Ok(report) = &mut result {
                    report.thread_cpu = worker_cpu_nanos();
                }
                result
            })
            .map_err(FrontEndError::Thread)?;
        h.join().unwrap_or_else(|p| Err(FrontEndError::Panicked(payload_text(&*p))))
    })
}

/// The first schedstat field is cumulative time scheduled on this thread.
fn worker_cpu_nanos() -> u64 {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/thread-self/schedstat")
            .ok()
            .and_then(|stats| stats.split_ascii_whitespace().next()?.parse().ok())
            .unwrap_or(0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

/// A panic payload as text: a `&str` or `String` message, else a stand-in.
pub(crate) fn payload_text(p: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "a panic payload that is not text".to_owned()
    }
}

/// The library entry's part of [`crate::pp_cmd::Job::build_preprocessor_with`]:
/// whether to record lookups, and where header search's events go.
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct PpHooks {
    pub(crate) record_lookups: bool,
    /// `FrontEndOptions::pp_record`.
    pub(crate) pp_record: bool,
    /// `FrontEndOptions::pp_record_scope`.
    pub(crate) pp_record_scope: kiln_pp::PpRecordScope,
    /// `FrontEndOptions::pp_shadow`.
    pub(crate) pp_shadow: Option<kiln_pp::Shadow>,
    /// `FrontEndOptions::pp_record_resolve_skipped`.
    pub(crate) pp_record_resolve_skipped: bool,
    /// `FrontEndOptions::consulted_bytes`.
    pub(crate) consulted_bytes: bool,
    pub(crate) events: SearchEvents,
    /// `FrontEndOptions::overlay`, never an empty one.
    pub(crate) overlay: Option<Arc<Overlay>>,
    /// Set by the job: the overlay's entries whose loader failed when the
    /// run read them (`FrontEndReport::overlay_failures`).
    pub(crate) overlay_failures: Vec<(PathBuf, String)>,
    /// Optional injected `(__DATE__, __TIME__)` spellings (exact-path D5).
    pub(crate) fixed_date_time: Option<(String, String)>,
}

/// One of header search's events as the entry keeps it: the kind, the
/// path, the file `__has_include` found, the content an `#embed` or
/// `__has_embed` read, and (when `consulted_bytes` is on) its shared bytes.
pub(crate) struct RecordedSearchEvent {
    kind: ConsultedKind,
    path: String,
    file: Option<FileId>,
    content: Option<Content>,
    bytes: Option<Arc<[u8]>>,
}

/// Header search's recorded events for one run.
pub(crate) type SearchEvents = Rc<RefCell<Vec<RecordedSearchEvent>>>;

/// Keeps one search event (the observer of
/// [`crate::pp_cmd::Job::configure_preprocessor_with`]).
pub(crate) fn on_search_event(events: &SearchEvents, keep_bytes: bool, e: SearchEvent<'_>) {
    let ev = match e {
        SearchEvent::HasInclude { file, path, .. } => RecordedSearchEvent {
            kind: ConsultedKind::Probe,
            path: path.to_owned(),
            file: Some(file),
            content: None,
            bytes: None,
        },
        SearchEvent::Embed { path, query_only, bytes } => RecordedSearchEvent {
            kind: if query_only { ConsultedKind::Probe } else { ConsultedKind::Embed },
            path: path.to_owned(),
            file: None,
            content: Some(Content::of(bytes)),
            bytes: keep_bytes.then(|| Arc::clone(bytes)),
        },
    };
    events.borrow_mut().push(ev);
}

/// What [`crate::syntax_cmd::SyntaxJob::after_parse`] hands the entry.
pub(crate) struct Unit<'u, 'sm> {
    pub(crate) sm: &'sm SourceManager,
    pub(crate) interner: &'u Arc<Interner>,
    pub(crate) engine: &'u DiagEngine<'sm>,
    pub(crate) tu: &'u mut ParsedTu,
    pub(crate) sema: Option<kiln_sema::FinishedSema<'u, 'sm>>,
    /// The unit continues a restored precompiled header.
    pub(crate) restored: bool,
    pub(crate) target: &'u Target,
    pub(crate) lang: &'u LangStd,
    pub(crate) popts: &'u ParseOptions,
    pub(crate) main: Option<FileId>,
    pub(crate) args: &'u Args,
    pub(crate) search_identity: &'u str,
    pub(crate) gcc: GccSelection,
}

type ErrorDiagLog = Arc<Mutex<Vec<(Option<DiagId>, String)>>>;

/// The entry's hooks in the job: the preprocessor's, the parser's
/// token table, and the closure.
pub(crate) struct Hooks<'h> {
    pub(crate) pp: PpHooks,
    /// `FrontEndOptions::token_table`.
    pub(crate) token_table: bool,
    error_diags: ErrorDiagLog,
    /// `FrontEndOptions::call_on_cut_short`.
    call_on_cut_short: bool,
    /// Set when the unit is parsed: how far it got, with the overlay
    /// loaders that failed by then (`FrontEndReport::unit_end`, WP-5444).
    unit_end: Option<UnitEnd>,
    see: &'h mut dyn FnMut(ParsedUnit<'_, '_>),
}

impl Hooks<'_> {
    /// Calls the closure on `unit` and `pp`, the lookup log taken from
    /// `pp` when one was asked for; on a unit that is not
    /// [`UnitEnd::Complete`], only with `call_on_cut_short` (WP-5444).
    pub(crate) fn see<'sm>(&mut self, unit: Unit<'_, 'sm>, pp: &mut Preprocessor<'sm, '_>) {
        let parsed = parsed_unit_end(unit.sm, unit.engine, unit.tu.stop);
        let end = self.unit_end.insert(unit_end(Some(parsed), &unit.sm.overlay_failures().list()));
        if !end.is_complete() && !self.call_on_cut_short {
            return;
        }
        let end = end.clone();
        if pp.record().is_some()
            && unit.engine.error_count() == 0
            && unit.lang.cplusplus
            && !unit.popts.reflection
            && unit.popts.ns_token_rewrites.is_none()
            && unit.tu.token_table.as_ref().is_some_and(|t| t.delivered() == unit.tu.tokens)
        {
            unit.tu.ast.record_textual_observer(pp.poisoned_identifiers());
        }
        let lookups = if self.pp.record_lookups { pp.take_lookup_log() } else { None };
        let consulted = consulted(unit.sm, pp, &self.pp.events.borrow(), self.pp.consulted_bytes);
        let error_diags = self.error_diags.lock().unwrap_or_else(PoisonError::into_inner).clone();
        (self.see)(ParsedUnit {
            sm: unit.sm,
            interner: unit.interner,
            engine: unit.engine,
            tu: unit.tu,
            sema: unit.sema,
            restored: unit.restored,
            pp,
            target: unit.target,
            lang: unit.lang,
            popts: unit.popts,
            main: unit.main,
            consulted: &consulted,
            lookups: lookups.as_ref(),
            error_diags: &error_diags,
            args: unit.args,
            search_identity: unit.search_identity,
            gcc: &unit.gcc,
            end: &end,
        });
    }
}

/// What [`crate::pp_cmd::Job::run_preprocess_hooked`] hands [`PreprocessHooks`].
pub(crate) struct PreprocessedUnit<'u, 'sm> {
    pub(crate) sm: &'sm SourceManager,
    pub(crate) interner: &'u Arc<Interner>,
    pub(crate) engine: &'u DiagEngine<'sm>,
    pub(crate) target: &'u Target,
    pub(crate) gcc: GccSelection,
    pub(crate) lang: &'u LangStd,
    pub(crate) asm: bool,
    pub(crate) main: Option<FileId>,
    pub(crate) tokens: u64,
    pub(crate) macro_tokens: &'u [(Loc, String)],
}

/// The preprocessing entry's hooks in [`crate::pp_cmd::Job::run_preprocess_hooked`].
pub(crate) struct PreprocessHooks<'h> {
    pub(crate) pp: PpHooks,
    first_error: Arc<Mutex<Option<FirstError>>>,
    call_on_cut_short: bool,
    unit_end: Option<UnitEnd>,
    see: &'h mut dyn FnMut(&PreprocessUnit<'_, '_>),
}

impl PreprocessHooks<'_> {
    /// Evaluates completeness and calls the closure on `unit` and `pp` when
    /// complete (or when `call_on_cut_short` is set).
    pub(crate) fn see<'sm>(
        &mut self,
        unit: &PreprocessedUnit<'_, 'sm>,
        pp: &mut Preprocessor<'sm, '_>,
    ) {
        let first_error = self.first_error.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let outcome = preprocess_unit_end(unit.sm, unit.engine, first_error.as_ref(), pp.record());
        let end = self.unit_end.insert(unit_end(Some(outcome), &unit.sm.overlay_failures().list()));
        if !end.is_complete() && !self.call_on_cut_short {
            return;
        }
        let end = end.clone();
        let lookups = if self.pp.record_lookups { pp.take_lookup_log() } else { None };
        let consulted = consulted(unit.sm, pp, &self.pp.events.borrow(), self.pp.consulted_bytes);
        let view = PreprocessUnit {
            sm: unit.sm,
            interner: unit.interner,
            diags: unit.engine,
            pp,
            target: unit.target,
            gcc: &unit.gcc,
            lang: unit.lang,
            asm: unit.asm,
            main_file: unit.main,
            tokens: unit.tokens,
            macro_tokens: unit.macro_tokens,
            consulted: &consulted,
            lookups: lookups.as_ref(),
            unit_end: &end,
        };
        (self.see)(&view);
    }
}

/// How far a [`run_preprocess`] unit got once drained to end of file, the
/// overlay aside: complete iff no error or fatal diagnostic was emitted and
/// its record (when enabled) has no disqualifying [`RecordGap`] (`TRUNCATED`,
/// `LOC_SPACE_EXHAUSTED`, or `RESTORED`; `SHADOW_INCOMPLETE` alone is
/// excluded).
fn preprocess_unit_end(
    sm: &SourceManager,
    engine: &DiagEngine<'_>,
    first_error: Option<&FirstError>,
    record: Option<&kiln_pp::PpRecord>,
) -> UnitEnd {
    if let Some(fatal) = engine.fatal_stop() {
        let cause = match fatal.limited {
            Some(error) => CutCause::ErrorLimit { error },
            None => CutCause::Fatal(fatal.id),
        };
        return UnitEnd::CutShort(CutShort {
            cause,
            at: cut_point(sm, fatal.span),
            instantiation_cut: false,
        });
    }
    if engine.error_count() > 0 {
        let id = first_error.and_then(|e| e.id);
        let at = first_error.map_or(CutPoint::Unlocated, |e| cut_point_of_physical(&e.physical));
        return UnitEnd::CutShort(CutShort {
            cause: CutCause::Error(id),
            at,
            instantiation_cut: false,
        });
    }
    if let Some(gap) = record.and_then(RecordGap::from_record) {
        return UnitEnd::CutShort(CutShort {
            cause: CutCause::RecordGap(gap),
            at: CutPoint::Unlocated,
            instantiation_cut: false,
        });
    }
    UnitEnd::Complete
}

/// How far a parsed unit got (WP-5444), the overlay aside: the job
/// engine's first fatal error ([`DiagEngine::fatal_stop`]) and what the
/// parser says it stopped ([`kiln_parse::ParsedTu::stop`]).
fn parsed_unit_end(
    sm: &SourceManager,
    engine: &DiagEngine<'_>,
    stop: Option<kiln_parse::UnitStop>,
) -> UnitEnd {
    let Some(fatal) = engine.fatal_stop() else { return UnitEnd::Complete };
    let cause = match fatal.limited {
        Some(error) => CutCause::ErrorLimit { error },
        None => CutCause::Fatal(fatal.id),
    };
    // A parse that says nothing about a fatal error is taken as stopped
    // there, with everything after it missing.
    let stop = stop.unwrap_or(kiln_parse::UnitStop { in_parse: true, instantiation_cut: true });
    let at = if stop.in_parse { cut_point(sm, fatal.span) } else { CutPoint::EndOfUnit };
    UnitEnd::CutShort(CutShort { cause, at, instantiation_cut: stop.instantiation_cut })
}

/// The [`CutPoint`] of a diagnostic's physical location: its physical
/// position, or the outermost expansion's site inside a macro expansion.
fn cut_point_of_physical(physical: &Physical) -> CutPoint {
    match physical {
        Physical::Known { loc, macro_chain } => CutPoint::At(
            macro_chain
                .as_ref()
                .and_then(|c| c.expansions.last())
                .cloned()
                .unwrap_or_else(|| loc.clone()),
        ),
        Physical::Builtin | Physical::NoLocation | Physical::Ambiguous { .. } => {
            CutPoint::Unlocated
        }
    }
}

/// The [`CutPoint`] of a fatal error reported at `span`: its physical
/// position, the outermost expansion's site inside a macro expansion.
fn cut_point(sm: &SourceManager, span: Span) -> CutPoint {
    cut_point_of_physical(&kiln_diag::physical_loc(sm, span.lo))
}

/// The report's [`UnitEnd`]: `parsed` as the parse left it (`None`: no
/// parse), unless an overlay loader failed in a parsed unit.
fn unit_end(parsed: Option<UnitEnd>, overlay_failures: &[(PathBuf, String)]) -> UnitEnd {
    match parsed {
        None => UnitEnd::NotParsed,
        Some(end) if overlay_failures.is_empty() => end,
        Some(end) => UnitEnd::CutShort(CutShort {
            cause: CutCause::OverlayLoad,
            at: CutPoint::Unlocated,
            instantiation_cut: end.cut_short().is_some_and(|c| c.instantiation_cut),
        }),
    }
}

/// The consulted paths of `events` (WP-3692): every `#embed` read (even if
/// the preprocessor also entered the file) and every `__has_include` /
/// `__has_embed` hit of a file the preprocessor did not enter, in the order
/// met. Reads of the same path with identical content merge into one
/// (keeping first-met order and upgrading a probe to an embed); a read with
/// differing content gets its own entry. When `keep_bytes` is `true`, each
/// entry also carries the shared bytes of that read (`None` when `false`,
/// without allocating or copying).
pub(crate) fn consulted(
    sm: &SourceManager,
    pp: &Preprocessor<'_, '_>,
    events: &[RecordedSearchEvent],
    keep_bytes: bool,
) -> Vec<Consulted> {
    let mut out: Vec<Consulted> = Vec::new();
    for ev in events {
        if ev.kind == ConsultedKind::Probe {
            let entered = ev
                .file
                .or_else(|| sm.loaded_file(Path::new(&ev.path)))
                .is_some_and(|f| pp.was_entered(f));
            if entered {
                continue;
            }
        }
        let (content, bytes) = match ev.content {
            Some(c) => (Some(c), if keep_bytes { ev.bytes.clone() } else { None }),
            None => {
                if keep_bytes {
                    let b = ev.file.and_then(|f| sm.shared_original_bytes(f));
                    let c = b.as_deref().map(Content::of);
                    (c, b)
                } else {
                    let c = ev.file.and_then(|f| sm.original_bytes(f)).map(|b| Content::of(&b));
                    (c, None)
                }
            }
        };
        let existing = out.iter_mut().find(|c| {
            c.path == ev.path && (c.content == content || c.content.is_none() || content.is_none())
        });
        match existing {
            Some(c) => {
                if ev.kind == ConsultedKind::Embed {
                    c.kind = ConsultedKind::Embed;
                }
                if c.content.is_none() {
                    c.content = content;
                }
                if c.bytes.is_none() {
                    c.bytes = bytes;
                }
            }
            None => out.push(Consulted { kind: ev.kind, path: ev.path.clone(), content, bytes }),
        }
    }
    // A probe of a path entered after it was probed stays dropped; an
    // `#embed` is a separate read and stays reported.
    out.retain(|c| {
        c.kind == ConsultedKind::Embed
            || !sm.loaded_file(Path::new(&c.path)).is_some_and(|f| pp.was_entered(f))
    });
    out
}

/// The entry's [`Engines`]: every engine's sink is a [`Tee`] (the text or
/// JSON sink over `options.stderr`, if any, and the first error), and
/// each engine's totals are added up when it is done.
pub(crate) struct Host {
    out: Option<SharedWriter>,
    first: Arc<Mutex<Option<FirstError>>>,
    diagnostics: Arc<Mutex<Vec<DiagRecord>>>,
    error_diags: ErrorDiagLog,
    errors: Cell<u32>,
    warnings: Cell<u32>,
    fatal: Cell<bool>,
}

impl Host {
    pub(crate) fn new(out: Option<SharedWriter>) -> Host {
        Host {
            out,
            first: Arc::new(Mutex::new(None)),
            diagnostics: Arc::new(Mutex::new(Vec::new())),
            error_diags: Arc::new(Mutex::new(Vec::new())),
            errors: Cell::new(0),
            warnings: Cell::new(0),
            fatal: Cell::new(false),
        }
    }

    pub(crate) fn first_error(&self) -> Option<FirstError> {
        self.first.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn diagnostics(&self) -> Vec<DiagRecord> {
        self.diagnostics.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Engines for Host {
    fn make<'s>(
        &self,
        sm: &'s SourceManager,
        opts: &DiagOptions,
        prefix: Option<&str>,
    ) -> DiagEngine<'s> {
        // As `crate::make_engine`.
        let inner = self.out.as_ref().map(|w| kiln_diag::format_sink(w.clone(), opts, prefix));
        let tee = Tee {
            inner,
            first: Arc::clone(&self.first),
            diagnostics: Arc::clone(&self.diagnostics),
            error_diags: Arc::clone(&self.error_diags),
            diag_opts: opts.clone(),
        };
        DiagEngine::new(sm, opts, tee)
    }

    fn done(&self, e: &DiagEngine<'_>) {
        self.errors.set(self.errors.get() + e.error_count());
        self.warnings.set(self.warnings.get() + e.warning_count());
        self.fatal.set(self.fatal.get() || e.has_fatal());
    }
}

/// A sink that forwards to `inner`, keeps structured [`DiagRecord`]s, and
/// keeps the first error.
struct Tee {
    inner: Option<Box<dyn DiagSink + Send>>,
    first: Arc<Mutex<Option<FirstError>>>,
    diagnostics: Arc<Mutex<Vec<DiagRecord>>>,
    error_diags: ErrorDiagLog,
    diag_opts: DiagOptions,
}

impl DiagSink for Tee {
    fn emit(&mut self, sm: &SourceManager, d: &Diagnostic) {
        self.emit_with_args(sm, d, &[]);
    }

    fn emit_with_args(&mut self, sm: &SourceManager, d: &Diagnostic, args: &[String]) {
        if let Some(rec) = kiln_diag::diag_record(sm, &self.diag_opts, d) {
            self.diagnostics.lock().unwrap_or_else(PoisonError::into_inner).push(rec);
        }
        if matches!(d.level, Level::Error | Level::Fatal) {
            self.error_diags
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((d.id, d.message.clone()));
            let mut first = self.first.lock().unwrap_or_else(PoisonError::into_inner);
            if first.is_none() {
                let mut message = d.message.clone();
                if self.diag_opts.show_option
                    && let Some(o) = &d.option
                {
                    message.push_str(" [");
                    message.push_str(o);
                    message.push(']');
                }
                let at = kiln_diag::text_position(sm, d).map(|(file, line, column)| Position {
                    file: file.to_owned(),
                    line,
                    column,
                });
                *first = Some(FirstError {
                    id: d.id,
                    args: args.to_vec(),
                    message,
                    at,
                    physical: d.physical.clone(),
                });
            }
        }
        if let Some(s) = &mut self.inner {
            s.emit_with_args(sm, d, args);
        }
    }

    fn flush(&mut self) {
        if let Some(s) = &mut self.inner {
            s.flush();
        }
    }
}

/// The command line is one `-fsyntax-only` job on one source input.
fn structural_checks(args: &Args) -> Result<(), FrontEndError> {
    if args.action != Action::SyntaxOnly
        || args.help
        || args.probe.any()
        || args.print_resource_dir
        || args.print_commands
        || args.deps.only.is_some()
    {
        return Err(FrontEndError::NotSyntaxOnly);
    }
    let [input] = args.inputs.as_slice() else { return Err(FrontEndError::NotOneInput) };
    if input.path == "-" || input.asm.is_some() {
        return Err(FrontEndError::NotOneInput);
    }
    if args.module_header.is_some()
        && !matches!(args.module_header_job(input), ModuleHeaderJob::Build)
    {
        return Err(FrontEndError::NotSyntaxOnly);
    }
    Ok(())
}

/// The command line is one `-E` preprocessing job on one eligible input
/// (C, C++, including headers, or assembler-with-cpp).
fn preprocess_structural_checks(args: &Args) -> Result<(), FrontEndError> {
    if args.action != Action::Preprocess
        || args.help
        || args.version
        || args.probe.any()
        || args.print_resource_dir
        || args.print_commands
        || args.deps.only.is_some()
    {
        return Err(FrontEndError::NotPreprocess);
    }
    let [input] = args.inputs.as_slice() else { return Err(FrontEndError::NotOneInput) };
    if input.path == "-" || input.asm == Some(crate::args::AsmKind::Plain) {
        return Err(FrontEndError::NotOneInput);
    }
    Ok(())
}

impl FrontEndOptions {
    /// The run's working directory before the command line's
    /// `-working-directory`: [`FrontEndOptions::working_directory`]
    /// resolved and checked to be an existing directory, else the
    /// process's current directory, read now. Read once per run.
    pub(crate) fn base_work_dir(&self) -> Result<WorkDir, FrontEndError> {
        let Some(d) = &self.working_directory else {
            return Ok(WorkDir::of_process());
        };
        let err = |source| FrontEndError::WorkingDirectory { path: d.clone(), source };
        let wd = WorkDir::at(d).map_err(err)?;
        let resolved = wd.dir().unwrap_or(d);
        let meta = std::fs::metadata(resolved).map_err(err)?;
        if !meta.is_dir() {
            return Err(FrontEndError::WorkingDirectory {
                path: d.clone(),
                source: std::io::Error::new(std::io::ErrorKind::NotADirectory, "not a directory"),
            });
        }
        Ok(wd)
    }
}

/// The arguments of a library entry's command line: the driver's parse,
/// in `env`, writing nothing outside the call, its relative paths
/// resolved against `work_dir` (then the command line's
/// `-working-directory`).
pub(crate) fn entry_args(
    argv0: &str,
    command_line: &[String],
    env: &Environment,
    work_dir: &WorkDir,
    response_files_expanded: bool,
) -> Args {
    let mut args = Args::parse_command(argv0, command_line, response_files_expanded, env, work_dir);
    args.no_side_outputs = true;
    args
}

/// [`run_front_end`] on the current thread, panics not caught.
fn run_here<R>(
    argv0: &str,
    command_line: &[String],
    options: &FrontEndOptions,
    base: &WorkDir,
    fixed_date_time: Option<&(String, String)>,
    f: impl FnOnce(ParsedUnit<'_, '_>) -> R,
) -> Result<FrontEndReport<R>, FrontEndError> {
    let mut args =
        entry_args(argv0, command_line, &options.environment, base, options.response_files);
    // The command line's `-fkiln-written-refs`: the parser's option, and
    // the module cache's key of a module built in process (a module file
    // carries the table its producer recorded, spec/ast.md §18.10.2).
    args.written_refs |=
        options.written_refs || options.written_ref_keys || options.written_ref_marks;
    args.written_ref_keys |= options.written_ref_keys;
    args.written_ref_marks |= options.written_ref_marks;
    if let Some(on) = options.discard_marks {
        args.discard_check =
            if on { kiln_sema::DiscardCheck::Marks } else { kiln_sema::DiscardCheck::Off };
    }
    args.decl_extents |= options.decl_extents;
    args.no_ns_layout |= !options.ns_layout;
    args.clause_extents |= options.clause_extents;
    args.static_init_facts |= options.static_init_facts;
    args.fn_names |= options.fn_names;
    args.odr_uses |= options.odr_uses;
    args.drain_inst_chains |= options.drain_inst_chains;
    args.builtin_literals |= options.builtin_literals;
    if crate::unsupported_clang_command(&args).is_none() {
        structural_checks(&args)?;
    }
    crate::crash_for_testing(&args);
    let host = Host::new(options.stderr.clone());
    let mut f = Some(f);
    let mut value = None;
    let mut see = |unit: ParsedUnit<'_, '_>| {
        if let Some(f) = f.take() {
            value = Some(f(unit));
        }
    };
    let stderr = options.stderr.clone().unwrap_or_else(|| SharedWriter::new(std::io::sink()));
    let rules = EntryRules { pch_probe: options.pch_probe };
    if let Some(n) = options.error_limit {
        // After the command line's: the last `-ferror-limit=` wins.
        args.diag_args.push(format!("-ferror-limit={n}"));
    }
    let mut driver_errors = None;
    let mut overlay_failures = Vec::new();
    let mut parsed = None;
    let overlay = options.overlay.as_ref().filter(|o| !o.is_empty());
    prepare(&args, rules, overlay.map(|o| &**o), &host, &stderr, |job| {
        driver_errors = Some(host.errors.get());
        let events = SearchEvents::default();
        let pp = PpHooks {
            record_lookups: options.record_lookups,
            pp_record: options.pp_record || options.pp_record_resolve_skipped,
            pp_record_scope: options.pp_record_scope,
            pp_shadow: options.pp_shadow.clone(),
            pp_record_resolve_skipped: options.pp_record_resolve_skipped,
            consulted_bytes: options.consulted_bytes,
            events,
            overlay: overlay.cloned(),
            overlay_failures: Vec::new(),
            fixed_date_time: fixed_date_time.cloned(),
        };
        let mut hooks = Hooks {
            pp,
            token_table: options.token_table,
            error_diags: Arc::clone(&host.error_diags),
            call_on_cut_short: options.call_on_cut_short,
            unit_end: None,
            see: &mut see,
        };
        SyntaxJob(job).run_hooked(&host, &mut hooks);
        overlay_failures = std::mem::take(&mut hooks.pp.overlay_failures);
        parsed = hooks.unit_end.take();
    });
    // Final now: a loader that failed while the closure read a file
    // voids the value it returned (WP-5444).
    let unit_end = unit_end(parsed, &overlay_failures);
    if !unit_end.is_complete() && !options.call_on_cut_short {
        value = None;
    }
    debug_assert!(
        options.call_on_cut_short || value.is_some() == unit_end.is_complete(),
        "a report's value is Some exactly on a complete unit (WP-5444): {unit_end:?}"
    );
    Ok(FrontEndReport {
        value,
        errors: host.errors.get(),
        warnings: host.warnings.get(),
        fatal: host.fatal.get(),
        driver_errors: driver_errors.unwrap_or_else(|| host.errors.get()),
        first_error: host.first_error(),
        diagnostics: host.diagnostics(),
        overlay_failures,
        unit_end,
        thread_cpu: 0,
    })
}

/// [`run_preprocess`] on the current thread, panics not caught.
fn run_preprocess_here<R>(
    argv0: &str,
    command_line: &[String],
    options: &FrontEndOptions,
    base: &WorkDir,
    fixed_date_time: Option<&(String, String)>,
    f: impl FnOnce(&PreprocessUnit<'_, '_>) -> R,
) -> Result<FrontEndReport<R>, FrontEndError> {
    let mut args =
        entry_args(argv0, command_line, &options.environment, base, options.response_files);
    if crate::unsupported_clang_command(&args).is_none() {
        preprocess_structural_checks(&args)?;
    }
    crate::crash_for_testing(&args);
    let host = Host::new(options.stderr.clone());
    let mut f = Some(f);
    let mut value = None;
    let mut see = |u: &PreprocessUnit<'_, '_>| {
        if let Some(f) = f.take() {
            value = Some(f(u));
        }
    };
    let stderr = options.stderr.clone().unwrap_or_else(|| SharedWriter::new(std::io::sink()));
    let rules = EntryRules { pch_probe: options.pch_probe };
    if let Some(n) = options.error_limit {
        // After the command line's: the last `-ferror-limit=` wins.
        args.diag_args.push(format!("-ferror-limit={n}"));
    }
    let mut driver_errors = None;
    let mut overlay_failures = Vec::new();
    let mut parsed = None;
    let overlay = options.overlay.as_ref().filter(|o| !o.is_empty());
    prepare(&args, rules, overlay.map(|o| &**o), &host, &stderr, |job| {
        driver_errors = Some(host.errors.get());
        let events = SearchEvents::default();
        let pp = PpHooks {
            record_lookups: options.record_lookups,
            pp_record: options.pp_record || options.pp_record_resolve_skipped,
            pp_record_scope: options.pp_record_scope,
            pp_shadow: options.pp_shadow.clone(),
            pp_record_resolve_skipped: options.pp_record_resolve_skipped,
            consulted_bytes: options.consulted_bytes,
            events,
            overlay: overlay.cloned(),
            overlay_failures: Vec::new(),
            fixed_date_time: fixed_date_time.cloned(),
        };
        let mut hooks = PreprocessHooks {
            pp,
            first_error: Arc::clone(&host.first),
            call_on_cut_short: options.call_on_cut_short,
            unit_end: None,
            see: &mut see,
        };
        job.run_preprocess_hooked(&host, &mut hooks);
        overlay_failures = std::mem::take(&mut hooks.pp.overlay_failures);
        parsed = hooks.unit_end.take();
    });
    // Final now: a loader that failed while the closure read a file
    // voids the value it returned.
    let unit_end = unit_end(parsed, &overlay_failures);
    if !unit_end.is_complete() && !options.call_on_cut_short {
        value = None;
    }
    debug_assert!(
        options.call_on_cut_short || value.is_some() == unit_end.is_complete(),
        "a report's value is Some exactly on a complete unit: {unit_end:?}"
    );
    Ok(FrontEndReport {
        value,
        errors: host.errors.get(),
        warnings: host.warnings.get(),
        fatal: host.fatal.get(),
        driver_errors: driver_errors.unwrap_or_else(|| host.errors.get()),
        first_error: host.first_error(),
        diagnostics: host.diagnostics(),
        overlay_failures,
        unit_end,
        thread_cpu: 0,
    })
}

/// The driver's part of `kiln -fsyntax-only` for the first input of a
/// library entry's command line (spec/driver.md "Front-end library
/// entry"), in the stages [`crate::run_as`] and its jobs share with it:
/// the command line's and the toolchain's checks, the inputs' checks and
/// the driver's warnings ([`crate::input_stage`]), the PCH probe and the
/// host-call check ([`crate::jobs_stage`]), the input's standard
/// ([`crate::job_std`]) and a header unit's arguments; then `run` with
/// its job, whose reports go to `stderr`. `None` when the driver stopped
/// before the job (every error reported through `engines`). `-verify` is
/// refused with the driver's checks, as is an `overlay` that replaces an
/// input of a module file of the command line; `-include-pch` with the
/// PCH probe.
pub(crate) fn prepare<R>(
    args: &Args,
    rules: EntryRules,
    overlay: Option<&Overlay>,
    engines: &dyn Engines,
    stderr: &SharedWriter,
    run: impl FnOnce(Job<'_>) -> R,
) -> Option<R> {
    let diag_opts = crate::diag_options(args);
    let dsm = SourceManager::new();
    let drv = engines.make(&dsm, &crate::driver_options(&diag_opts), Some(&args.program));
    let program = CommandProgram::of(args);
    if crate::refuse_clang_command(args, &program, &drv) {
        drv.flush();
        engines.done(&drv);
        return None;
    }
    crate::command_line_checks(args, &drv);
    let tc = crate::toolchain_for(args, &program, &drv);
    crate::toolchain_checks(args, &tc, &drv);
    // An explicitly named LLVM that is not usable stops everything
    // (spec/driver.md "LLVM discovery").
    if tc.llvm.as_ref().is_err_and(crate::llvm::LlvmError::is_explicit) {
        drv.flush();
        engines.done(&drv);
        return None;
    }
    if args.verbose {
        crate::print_version(&mut stderr.clone(), &tc, args, true);
    }
    let inputs = crate::existing_inputs(args, overlay, &drv);
    let refuse = |drv: &DiagEngine<'_>| {
        if args.verify.is_some() {
            Diag::new(DiagId::drv_front_end_unsupported, Span::INVALID).arg("-verify").emit(drv);
        }
        if let Some(o) = overlay {
            overlaid_module_inputs(args, o, drv);
        }
    };
    if !crate::input_stage(args, &tc, &inputs, &diag_opts, drv, engines, &refuse) {
        return None;
    }
    let job_args =
        crate::jobs_stage(args, &tc, &inputs, &diag_opts, engines, stderr, Some(rules)).ok()?;
    let args: &Args = job_args.as_ref().unwrap_or(args);
    let input = *inputs.first()?;
    let std = crate::job_std(args, input, &diag_opts, engines)?;
    let unit_args =
        (args.action != Action::Preprocess).then(|| crate::header_unit_args(args, input)).flatten();
    let job = Job {
        args: unit_args.as_ref().unwrap_or(args),
        toolchain: &tc,
        std,
        path: &input.path,
        stdin_text: None,
        diag_opts: &diag_opts,
        stderr: stderr.clone(),
        asm: input.asm == Some(crate::args::AsmKind::Cpp),
    };
    Some(run(job))
}

/// Refuses an `overlay` that replaces or removes an input of a module
/// file of the command line (spec/driver.md "Front-end library entry",
/// WP-2390, WP-2391): `-fmodule-file=` (named or not) and a module-file
/// main input. A module file holds its inputs' text as it was built (and
/// checks them by size and hash against the disk), which the overlay's
/// bytes are not: one `drv_front_end_overlay_input` per overlaid input.
/// It records its inputs but not its lookups, so an overlay that creates
/// any file (which could shadow an input or answer a `__has_include`)
/// refuses every one: `drv_front_end_overlay_creates`, naming the first
/// created path. A module file that cannot be read is left to the job,
/// which diagnoses it.
fn overlaid_module_inputs(args: &Args, overlay: &Overlay, drv: &DiagEngine<'_>) {
    use kiln_pp::bmi;
    let mains = args
        .inputs
        .iter()
        .map(|i| i.path.as_str())
        .filter(|p| bmi::sniff(&args.fs_path(p)) == bmi::Sniffed::Kiln);
    let named = args.module_files.iter().map(|(_, p)| p.as_str());
    let nameless = args.nameless_module_files.iter().map(String::as_str);
    for path in mains.chain(named).chain(nameless) {
        let Ok(c) = bmi::read_file(&args.fs_path(path)) else { continue };
        if let Some(created) = overlay.created_paths().first() {
            Diag::new(DiagId::drv_front_end_overlay_creates, Span::INVALID)
                .arg(created.to_string_lossy())
                .arg(path)
                .emit(drv);
            continue;
        }
        for f in c.files.iter().filter(|f| overlay.contains(&args.fs_path(&f.path))) {
            Diag::new(DiagId::drv_front_end_overlay_input, Span::INVALID)
                .arg(&f.path)
                .arg(path)
                .emit(drv);
        }
    }
}

/// The configuration the driver builds for a `-fsyntax-only` job, for a
/// caller that runs a front end of its own (an in-memory one) exactly as
/// the driver configures it ([`std_config`]).
#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct JobConfig {
    /// The language standard.
    pub lang: LangStd,
    /// The target, with the driver's adjustments (`-f[no-]signed-char`,
    /// `-fnew-alignment=`, 128-bit atomics).
    pub target: Target,
    /// The parser's options ([`kiln_parse::parse_preprocessed`]).
    pub parse_options: ParseOptions,
    /// The preprocessor's options, the predefines buffer included, as for
    /// a preprocessor that runs sema. `modules` is `None`: the driver's
    /// module options name module files, directories and the module cache
    /// of a compile, which an in-memory front end sets up itself.
    pub pp_options: kiln_pp::PpOptions,
    /// The `#if` evaluator ([`kiln_pp::Preprocessor::set_if_evaluator`]).
    pub if_eval: kiln_pp::IfEval,
    /// The feature queries, with kiln's staging of `__has_builtin`
    /// ([`kiln_pp::Preprocessor::set_feature_queries`]).
    pub features: crate::pp_cmd::StagedFeatures,
    /// The header search list (`-I`, the toolchain's directories, the
    /// standard library's and the resource directory's).
    pub search: kiln_pp::SearchList,
}

/// The configuration of `kiln++ -fsyntax-only -std=<std>` on a C++ source
/// with no other flag ([`JobConfig`]): the parser's options, the
/// preprocessor's options and its configuration as the driver builds
/// them, for the host target and the toolchain `options.environment`
/// locates. No file is read but the toolchain's (the predefines).
/// Returns `Err(FrontEndError::WorkingDirectory { .. })` when
/// `options.working_directory` cannot be resolved or is not an existing
/// directory (as [`run_front_end`] does; WP-3699). Otherwise the
/// report's value is `None` when the driver rejected `<std>` or the
/// toolchain (the report says why); `options.own_thread` and
/// `options.record_lookups` do not apply.
///
/// The report is the one exception to "a value exactly on a complete
/// unit" ([`FrontEndReport::value`]): no unit is parsed, so its
/// `unit_end` is [`UnitEnd::NotParsed`] while its value is
/// `Some(config)`. [`FrontEndReport::into_value`] on it returns
/// `Err(Withheld::NotParsed)`; read `.value` instead.
pub fn std_config(
    std: &str,
    options: &FrontEndOptions,
) -> Result<FrontEndReport<JobConfig>, FrontEndError> {
    let base = options.base_work_dir()?;
    let cl = ["-fsyntax-only".to_owned(), format!("-std={std}"), "std-config.cpp".to_owned()];
    let args = entry_args("kiln++", &cl, &options.environment, &base, false);
    let host = Host::new(options.stderr.clone());
    let diag_opts = crate::diag_options(&args);
    let dsm = SourceManager::new();
    let drv = host.make(&dsm, &crate::driver_options(&diag_opts), Some(&args.program));
    crate::command_line_checks(&args, &drv);
    let tc = crate::toolchain_of(&args, &drv);
    crate::toolchain_checks(&args, &tc, &drv);
    drv.flush();
    host.done(&drv);
    let driver_errors = host.errors.get();
    let mut value = None;
    if let (0, [input]) = (driver_errors, args.inputs.as_slice())
        && let Some(lang) = crate::job_std(&args, input, &diag_opts, &host)
    {
        let stderr = options.stderr.clone().unwrap_or_else(|| SharedWriter::new(std::io::sink()));
        let job = Job {
            args: &args,
            toolchain: &tc,
            std: lang,
            path: &input.path,
            stdin_text: None,
            diag_opts: &diag_opts,
            stderr,
            asm: false,
        };
        let sm = SourceManager::new();
        let engine = host.make(&sm, &diag_opts, None);
        value = config_of(job, &engine);
        engine.flush();
        host.done(&engine);
    }
    Ok(FrontEndReport {
        value,
        errors: host.errors.get(),
        warnings: host.warnings.get(),
        fatal: host.fatal.get(),
        driver_errors,
        first_error: host.first_error(),
        diagnostics: host.diagnostics(),
        overlay_failures: Vec::new(),
        unit_end: UnitEnd::NotParsed,
        thread_cpu: 0,
    })
}

/// The configuration of `job` as [`crate::pp_cmd::Job::configure_preprocessor`]
/// and [`SyntaxJob::parse`] build it; `None` once an error is reported
/// to `engine`.
fn config_of(job: Job<'_>, engine: &DiagEngine<'_>) -> Option<JobConfig> {
    let predefines = job.predefines(engine)?;
    let features = job.clang_features().map(crate::pp_cmd::StagedFeatures::new);
    let Some(features) = features else {
        Diag::new(DiagId::drv_unsupported_target, Span::INVALID)
            .arg(job.toolchain.target.triple)
            .emit(engine);
        return None;
    };
    let pp_options = job.pp_options_for(predefines, true);
    let if_eval = job.if_evaluator();
    let search = job.search_list();
    let lang = job.std;
    let sj = SyntaxJob(job);
    let target = sj.target(engine)?;
    let parse_options = sj.parse_options();
    Some(JobConfig { lang, target, parse_options, pp_options, if_eval, features, search })
}

#[cfg(test)]
mod preprocess_tests {
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_lex::{Interner, Std, TokKind};
    use kiln_pp::{PpOptions, Preprocessor, RecordFlags, RestoredWhy};
    use kiln_source::{SourceManager, WorkDir};

    use super::{
        CutCause, CutPoint, FrontEndOptions, RecordGap, UnitEnd, preprocess_unit_end,
        run_preprocess_with_fixed_clock,
    };

    #[test]
    fn record_gap_distinguishes_flags_and_allows_shadow_incomplete_alone() {
        assert_eq!(RecordGap::from_flags(RecordFlags::empty(), RestoredWhy::empty()), None);
        assert_eq!(
            RecordGap::from_flags(RecordFlags::SHADOW_INCOMPLETE, RestoredWhy::empty()),
            None,
            "SHADOW_INCOMPLETE alone does not disqualify completeness"
        );
        assert_eq!(
            RecordGap::from_flags(RecordFlags::TRUNCATED, RestoredWhy::empty()),
            Some(RecordGap {
                truncated: true,
                loc_space_exhausted: false,
                restored: false,
                restored_why: RestoredWhy::empty(),
            })
        );
        assert_eq!(
            RecordGap::from_flags(RecordFlags::LOC_SPACE_EXHAUSTED, RestoredWhy::empty()),
            Some(RecordGap {
                truncated: false,
                loc_space_exhausted: true,
                restored: false,
                restored_why: RestoredWhy::empty(),
            })
        );
        for (why, label) in RestoredWhy::ALL {
            let gap = RecordGap::from_flags(RecordFlags::RESTORED, why)
                .unwrap_or_else(|| panic!("expected RecordGap for RESTORED ({label})"));
            assert!(gap.restored && !gap.truncated && !gap.loc_space_exhausted);
            assert_eq!(gap.restored_why, why);
        }
    }

    #[test]
    fn preprocess_unit_end_checks_clean_and_restored_record() {
        let sm = SourceManager::new();
        let interner = Interner::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());

        assert_eq!(preprocess_unit_end(&sm, &engine, None, None), UnitEnd::Complete);

        // A preprocessor-state install without a carried record sets RESTORED (STATE_RECORD).
        let f_prefix = sm.add_virtual("prefix.h", "#define FROM_STATE 1\n".to_owned()).unwrap();
        let mut pp_state = Preprocessor::new(&sm, &engine, &interner, PpOptions::new(Std::Cxx20));
        let base = pp_state.state_baseline();
        pp_state.enter_main_file(f_prefix);
        while pp_state.next().kind != TokKind::Eof {}
        let state = pp_state.state_snapshot(&base);

        let f_main = sm.add_virtual("main.c", "int y = FROM_STATE;\n".to_owned()).unwrap();
        let mut opts2 = PpOptions::new(Std::Cxx20);
        opts2.pp_record = true;
        let mut pp2 = Preprocessor::new(&sm, &engine, &interner, opts2);
        pp2.install_state(&state, kiln_source::Loc::INVALID);
        pp2.enter_main_file(f_main);
        while pp2.next().kind != TokKind::Eof {}
        let end = preprocess_unit_end(&sm, &engine, None, pp2.record());
        let cut = end.cut_short().expect("RESTORED record must be CutShort");
        assert_eq!(cut.at, CutPoint::Unlocated);
        assert!(!cut.instantiation_cut);
        let CutCause::RecordGap(gap) = cut.cause else {
            panic!("expected RecordGap, got {:?}", cut.cause);
        };
        assert!(gap.restored && !gap.truncated && !gap.loc_space_exhausted);
        assert!(gap.restored_why.contains(RestoredWhy::STATE_RECORD), "{gap:?}");
        assert!(gap.restored_why.contains(RestoredWhy::UNSEEN_DEFINITION), "{gap:?}");
    }

    #[test]
    fn fixed_clock_variant_pins_date_and_time() {
        let dir = std::env::temp_dir().join(format!(
            "kiln-pp-fixed-clock-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("main").replace('/', "_")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let main = dir.join("dt.c");
        std::fs::write(&main, "const char *d = __DATE__;\nconst char *t = __TIME__;\n").unwrap();
        let base = WorkDir::at(&dir).unwrap();
        let cl = vec![
            "-E".to_owned(),
            "--target=x86_64-unknown-linux-gnu".to_owned(),
            main.to_str().unwrap().to_owned(),
        ];
        let opts = FrontEndOptions { pp_record: true, ..FrontEndOptions::default() };
        let fixed = Some(("Jan  1 2000".to_owned(), "01:02:03".to_owned()));
        let r = run_preprocess_with_fixed_clock("kiln", &cl, opts, &base, fixed, |u| {
            let mut spellings: Vec<String> =
                u.macro_tokens.iter().map(|(_, s)| s.clone()).collect();
            spellings.sort();
            (u.pp.date_time().cloned(), spellings)
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(r.unit_end, UnitEnd::Complete, "{:?}", r.first_error);
        let (dt, spellings) = r.into_value().unwrap();
        assert_eq!(dt, Some(("Jan  1 2000".to_owned(), "01:02:03".to_owned())));
        assert!(spellings.iter().any(|s| s == "\"Jan  1 2000\""), "{spellings:?}");
        assert!(spellings.iter().any(|s| s == "\"01:02:03\""), "{spellings:?}");
    }
}
