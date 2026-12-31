//! The `kiln` driver: a clang-compatible command line over the frontend,
//! one binary under two names as clang and clang++ (`kiln`, `kiln++`;
//! spec/driver.md "Driver modes").
//! See `spec/driver.md` and `docs/ARCHITECTURE.md` ("Driver").
//!
//! Preprocessing (`-E`, `-M`, `-MM`), `-fsyntax-only [-fdump-ast]`
//! (WP-048's parser) and code generation (`-S -emit-llvm`, `-S`, `-c`,
//! linking; WP-052b, [`codegen_cmd`]) are implemented.
#![forbid(unsafe_code)]

mod aarch64_cpus;
mod aarch64_extensions;
mod aarch64_levels;
pub mod args;
pub mod backend_hook;
mod cdb;
pub mod clang_config;
pub mod codegen_cmd;
pub mod compiler_identity;
pub use codegen_cmd::visibility_options;
pub mod codegen_flags;
pub mod constexpr_opts;
pub mod coverage_flags;
pub mod crash;
pub mod debug_flags;
mod definition_candidates;
pub mod deps;
pub use definition_candidates::{
    DefinitionCandidate, DefinitionCandidates, DefinitionCandidatesError, OpenDefinitionLookup,
    definition_candidate_row, definition_candidates, definition_candidates_after_move,
};
pub use kiln_sema::{
    DeclIdentityMove, DeclIdentityMoveError, DestinationCollisionKind, IdentityTarget,
    MergedEntity, NamespaceRename, NoIdentityTarget, UnkeyableReason, decl_identity_key,
    decl_identity_key_or_reason, decl_identity_target,
};
pub mod entry;
pub mod env;
pub mod exact_path;
pub mod features;
pub mod fp_flags;
pub mod front_end;
pub use front_end::{
    SkippedDroppedDirReason, SkippedOpaqueReason, SkippedProbeEntry, SkippedProbeOrigin,
    SkippedProbeOutcome,
};
mod gcc_options;
pub mod gcc_selection;
mod help;
pub mod hod;
mod host_test;
pub mod link;
pub mod linkage_names;
pub use linkage_names::{
    AttributionUnknown, DependencyBound, DependencyMatches, DependencySites, LinkageDependency,
    LinkageEntity, LinkageKind, LinkageLocation, LinkageSymbol, LinkageUnknown, LinkageVariant,
    ProviderKind, SiteCause, TuLinkage, Undetermined, attributed_linkage_names,
    attributed_linkage_names_after_move, linkage_names, linkage_names_after_move,
};
pub mod llvm;
mod mason_meta;
pub mod module_cache;
mod name_gaps;
pub use name_gaps::{NameGap, NameGapError, NameGapInfo, qualified_name_gaps};
mod pch;
#[doc(hidden)]
pub mod pch_fuzz;
mod pch_snapshot;
/// The `KILN_SNAP_TIMING` process phase timer (WP-1401): `main` marks its
/// start and prints the report before it exits.
pub use pch_snapshot::{phase_report, process_started};
mod placement;
pub use placement::{
    A5ExternalMacroPolicy, A5UnknownContributor, A7PasteProductPolicy, ArmLiveness, ArmObservation,
    AssumedExternalMacros, AssumedObservedArms, AssumedPasteProducts, ChainObservation, CutOrder,
    ExternalMacroNeutrality, ExternalMacroNeutralityEvidence, ExternalMacroUnknown, FileContentId,
    FileEntryLiveness, FileEntryUnknown, InstanceKey, InstanceLiveness, MacroCommandOrigin,
    MacroDirectiveKind, MacroDirectiveSite, MacroNamePresence, MacroNamePresenceKind,
    MacroNameStatus, MacroNameStatusEvidence, MacroUnknownCause, MacroUnknownProvenance,
    NonNeutralMacroProvenance, NonNeutralMacroReason, ObservedHazard, ObservedObligation,
    ObservedPlacement, PasteClosure, PasteProduct, PasteProductClass, PasteSite, PasteSiteKind,
    PasteUnclosed, Placement, PlacementAssumptions, PlacementEvidence, PlacementHazard,
    PlacementHazardArm, PlacementHazardCut, PlacementHazardRange, PlacementHazardReport,
    PlacementHazardRule, PlacementHazardTableId, PlacementHazardVariant, PlacementOptions,
    PlacementReason, PlacementSite, PositionLiveness, ScopeClaim, ScopeWitness,
    SkippedDefinitionKind, UnknownNeutralityReason, WaivedArmTarget, WitnessOpening,
    external_macro_neutrality, external_macro_neutrality_with_options, file_entry_liveness,
    macro_name_status, non_neutral_external_macros, paste_closure, placement_admissible,
    placement_admissible_in, placement_admissible_in_with_evidence,
    placement_admissible_in_with_options, placement_admissible_with_evidence,
    placement_admissible_with_options, placement_hazard_cut, placement_hazards,
    placement_hazards_in, position_liveness,
};
mod using_decl;
pub use using_decl::{UsingDeclPlacement, UsingDeclReason, using_decl_admissible};
mod designator;
pub mod outcome;
mod output_input;
pub mod pp_cmd;
pub use designator::{
    DesignatorError, DesignatorOptions, DesignatorSession, designator_lookup,
    with_designator_session,
};
mod requal;
#[doc(hidden)]
pub use requal::CHECK_SIG_EXPR_ADMITTED_KINDS;
pub use requal::spelling;
pub use requal::spelling::*;
pub use requal::{
    AddedUsingDirective, AdlScope, Before, BoundarySide, DependentLost, DependentRespellCert,
    DependentRespellRefusal, DependentRespellSpelling, DependentRow, DependentSiteRefusal,
    DependentTemplateIdBasis, ForwarderPlacement, ForwarderPreview, ForwarderReason,
    ForwarderRefusal, ForwarderUnproved, HoldersInexactReason, InPlaceMemberDeclaratorEdit,
    InstalledForwarder, KeptLookupCandidate, KeptQualifiedRefCheck, KeptQualifiedRefRefusal,
    KeptQualifiedRefWitness, Landing, LandingReason, LanguageLinkage, LanguageLinkageRecord,
    LinkageLang, LostAdl, LostDefinition, MacroArgumentEdit, MacroDefinitionWitness,
    MemberDeclaratorEdit, MemberDeclaratorForm, NamespaceIntroduction, NamespaceIntroductionKind,
    NamespaceIntroductionVisibility, NamespaceIntroductionsError, NamespacePrimaryVisibility,
    NoEvidenceReason, OpeningWrapSegment, PlacementCertificate, ProjectedNamespace,
    QualifiedCandidate, RenameRulePlan, RenameRuleRefusal, RenamedHeader, RequalReason,
    RequalSession, RetainedLookupOutcome, RetainedNamespaceLookup, SplitDirectiveId,
    SplitDirectivePair, SplitDirectivePairConflict, SplitDirectiveRespelling,
    SplitDirectiveRespellingConflict, SplitGuardedImport, SplitNamespaceBinding, SplitNomination,
    SplitNomineeEmptiness, SplitOpeningIndependence, SplitRedeclaration, SplitRedeclarations,
    SplitReopenChain, SplitReopenComponent, SplitReopenGroup, SplitRetainedStub,
    SplitRetainedStubRefusal, SplitSegmentRefusal, SplitSide, StringizedHolder, StringizedHolders,
    StringizedKind, TemplateIdObserver, TemplateIdParseRefusal, TemplateIdSite,
    UnchangedDeclarator, UnplacedMember, dependent_site_admissible,
    dependent_site_respell_admissible, forwarder_admissible, namespace_introductions,
    placement_certificate, projected_respell_target, rename_rule_plan, requal_admissible,
    respell_admissible, respell_admissible_projected, respell_admissible_written,
    respell_member_declarator_admissible, respell_member_declarator_in_place,
    respell_namespace_declarator_admissible, respell_namespace_declarator_in_place,
    respell_out_of_line_in_place, respell_stringized_argument_admissible,
    stringized_argument_certificate, stringized_literal_holders, stringized_literal_holders_at,
    stringized_literal_kind, stringized_literal_kind_in, template_id_parse_admissible,
};
pub mod rsp;
pub mod sanitize;
pub mod scan_deps;
pub mod session;
#[cfg(test)]
mod snap_tests;
pub mod stats;
mod stay_declarations;
pub use stay_declarations::{
    FirstStayDeclaration, StayDeclaration, StayNominee, StayPosition, StaySet, StayUnknown,
};
pub mod syntax_cmd;
pub mod templ_opts;
pub mod time;
pub mod time_trace;
pub mod toolchain;
mod used_undefined;
pub use used_undefined::used_but_undefined;
mod using_declaration_routes;
pub use using_declaration_routes::{
    AdlUsingRoutes, UsingDeclarationBinding, UsingDeclarationRoutes, UsingDeclarationStep,
    UsingRouteUnknown, spec_using_declaration_routes, using_declaration_routes,
};
mod using_directive_openings;
pub use using_directive_openings::{
    NamespaceAliasDependency, NamespaceOpening, UsingDirectiveOpeningError,
    UsingDirectiveOpeningIndex, UsingDirectiveOpenings, WrittenNamespaceOpenings,
};
mod using_directive_witnesses;
pub use using_directive_witnesses::{
    DirectiveLookup, DirectiveWitness, DirectiveWitnessGap, DirectiveWitnessUnknown,
    MovedDeclarations, UsingDirectiveWitnessIndex, UsingDirectiveWitnesses,
};
pub mod version;
mod written_ref_keys;
pub use written_ref_keys::{
    AliasTarget, FormedKey, NoKeyReason, RefKey, RowKeys, WrittenRefKeys, written_ref_keys,
};
pub mod x86_features;
pub mod x86_targets;

use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, PoisonError};

use kiln_diag::{Diag, DiagEngine, DiagId, DiagOptions};
use kiln_source::{SourceManager, Span};

use crate::args::{Action, ArgError, Args, Lang};
use crate::compiler_identity::CommandProgram;
use crate::pp_cmd::{Job, JobResult};
use crate::syntax_cmd::SyntaxJob;
use crate::toolchain::{GccRequest, LangStd, Target, Toolchain};

/// A [`Write`]r shared between the driver and its diagnostic engines.
#[derive(Clone)]
pub struct SharedWriter(Arc<Mutex<Box<dyn Write + Send>>>);

impl SharedWriter {
    /// Shares `w`.
    pub fn new(w: impl Write + Send + 'static) -> SharedWriter {
        SharedWriter(Arc::new(Mutex::new(Box::new(w))))
    }
}

impl std::fmt::Debug for SharedWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SharedWriter")
    }
}

impl Write for SharedWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).flush()
    }
}

/// The driver's standard streams.
pub struct Io {
    /// Standard output.
    pub stdout: Box<dyn Write>,
    /// Standard error.
    pub stderr: SharedWriter,
    /// Standard input.
    pub stdin: Box<dyn Read>,
}

impl std::fmt::Debug for Io {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Io")
    }
}

impl Io {
    /// The process's streams.
    pub fn std() -> Io {
        Io {
            stdout: Box::new(io::stdout()),
            stderr: SharedWriter::new(io::stderr()),
            stdin: Box::new(io::stdin()),
        }
    }
}

/// A diagnostic engine writing to `stderr` in `opts.format`, with
/// `prefix: ` before each text diagnostic (the driver's own diagnostics).
pub fn make_engine<'sm>(
    sm: &'sm SourceManager,
    opts: &DiagOptions,
    stderr: SharedWriter,
    prefix: Option<&str>,
) -> DiagEngine<'sm> {
    DiagEngine::new(sm, opts, kiln_diag::format_sink(stderr, opts, prefix))
}

/// Makes the engines of the driver's own reports that are not the
/// driver's main engine or a job's (the driver's warnings, the PCH
/// probe's). The `kiln` executable's are [`make_engine`] over standard
/// error ([`SharedWriter`]); the library entry ([`front_end`]) counts
/// what each reported.
pub(crate) trait Engines {
    /// An engine over `sm` with `opts`, `prefix: ` before each text
    /// diagnostic.
    fn make<'s>(
        &self,
        sm: &'s SourceManager,
        opts: &DiagOptions,
        prefix: Option<&str>,
    ) -> DiagEngine<'s>;

    /// `e`, made by [`Engines::make`], reports nothing more.
    fn done(&self, _e: &DiagEngine<'_>) {}
}

impl Engines for SharedWriter {
    fn make<'s>(
        &self,
        sm: &'s SourceManager,
        opts: &DiagOptions,
        prefix: Option<&str>,
    ) -> DiagEngine<'s> {
        make_engine(sm, opts, self.clone(), prefix)
    }
}

/// `-fkiln-memory-report` (spec/driver.md): one line per row of `r`,
/// `memory: <name> count=N live=N reserved=N`, then `memory: total
/// live=N reserved=N` ([`MemReport::live_bytes`], which leaves out the
/// derived `instantiation.*` rows). A measurement aid, not a stable
/// format.
/// The `-fkiln-memory-report` row of the preprocessing record, when one
/// is kept (`pp.record`: count the expansions, bytes `PpRecord::bytes`;
/// WP-2110). Taken before the preprocessor is dropped.
pub(crate) fn pp_record_row(pp: &kiln_pp::Preprocessor<'_, '_>) -> Option<kiln_ast::mem::MemRow> {
    pp.record().map(|r| {
        let bytes = r.bytes() as u64;
        kiln_ast::mem::MemRow {
            name: "pp.record".to_owned(),
            count: r.exps().len() as u64,
            live_bytes: bytes,
            reserved_bytes: bytes,
        }
    })
}

pub(crate) fn write_memory_report(r: &kiln_ast::mem::MemReport, out: &mut impl Write) {
    use std::fmt::Write as _;
    let mut s = String::new();
    for row in &r.rows {
        let _ = writeln!(
            s,
            "memory: {} count={} live={} reserved={}",
            row.name, row.count, row.live_bytes, row.reserved_bytes
        );
    }
    let _ = writeln!(s, "memory: total live={} reserved={}", r.live_bytes(), r.reserved_bytes());
    let _ = out.write_all(s.as_bytes());
}

pub(crate) fn emit_arg_error(e: &ArgError, engine: &DiagEngine<'_>) {
    let d = match e {
        ArgError::Unknown(a) => Diag::new(DiagId::drv_unknown_argument, Span::INVALID).arg(a),
        ArgError::UnknownSuggest(a, s) => {
            Diag::new(DiagId::drv_unknown_argument_suggest, Span::INVALID).arg(a).arg(s)
        }
        ArgError::MissingValue(o) => {
            Diag::new(DiagId::drv_missing_argument, Span::INVALID).arg(o).arg(1)
        }
        ArgError::InvalidValue(_, v) => {
            Diag::new(DiagId::drv_language_not_recognized, Span::INVALID).arg(v)
        }
        ArgError::InvalidStdlib(a) => {
            Diag::new(DiagId::drv_invalid_stdlib_name, Span::INVALID).arg(a)
        }
        ArgError::InvalidInt(a, v) => {
            Diag::new(DiagId::drv_invalid_int_value, Span::INVALID).arg(a).arg(v)
        }
        ArgError::InvalidAlignment(a, v) => {
            Diag::new(DiagId::drv_invalid_alignment, Span::INVALID).arg(a).arg(v)
        }
        ArgError::InvalidFlagValue(a, v) => {
            Diag::new(DiagId::drv_invalid_value, Span::INVALID).arg(a).arg(v)
        }
        ArgError::InvalidVerifyPrefix(p) => Diag::new(DiagId::drv_invalid_value, Span::INVALID)
            .arg("-verify=")
            .arg(p)
            .note(DiagId::drv_verify_prefix_spelling, Span::INVALID),
        ArgError::UnsupportedValue(o, v) => {
            Diag::new(DiagId::drv_unsupported_option_argument, Span::INVALID).arg(o).arg(v)
        }
        ArgError::ClangClMode { explicit: true } => {
            Diag::new(DiagId::drv_unsupported_option_argument, Span::INVALID)
                .arg("--driver-mode=")
                .arg("cl")
        }
        ArgError::ClangClMode { explicit: false } => {
            Diag::new(DiagId::drv_unsupported_flag, Span::INVALID).arg("clang-cl driver mode")
        }
        ArgError::WindowsResponseFiles => Diag::new(DiagId::drv_unsupported_flag, Span::INVALID)
            .arg("Windows-quoted response files"),
        ArgError::ClangConfigOption(option) => {
            Diag::new(DiagId::drv_clang_config_option, Span::INVALID).arg(option)
        }
        ArgError::UnsupportedForTarget(o, t) => {
            Diag::new(DiagId::drv_unsupported_opt_for_target, Span::INVALID).arg(o).arg(t)
        }
        ArgError::UnsupportedValueForTarget(o, v, t) => {
            Diag::new(DiagId::drv_unsupported_option_argument_for_target, Span::INVALID)
                .arg(o)
                .arg(v)
                .arg(t)
        }
        ArgError::UnsupportedByKiln(a) => {
            Diag::new(DiagId::drv_unsupported_flag, Span::INVALID).arg(a)
        }
        ArgError::InvalidArgumentToOption(v, o) => {
            Diag::new(DiagId::drv_invalid_argument_to_option, Span::INVALID).arg(v).arg(o)
        }
        ArgError::OnlyAllowedWith(a, b) => {
            Diag::new(DiagId::drv_argument_only_allowed_with, Span::INVALID).arg(a).arg(b)
        }
        ArgError::NotAllowedWith(a, b) => {
            Diag::new(DiagId::drv_argument_not_allowed_with, Span::INVALID).arg(a).arg(b)
        }
        ArgError::NoSuchFile(f) => Diag::new(DiagId::drv_no_such_file, Span::INVALID).arg(f),
        ArgError::MalformedIgnorelist(m) => {
            Diag::new(DiagId::drv_malformed_sanitizer_ignorelist, Span::INVALID).arg(m)
        }
        ArgError::MalformedCoverageList(allow, m) => {
            let id = if *allow {
                DiagId::drv_malformed_sanitizer_coverage_allowlist
            } else {
                DiagId::drv_malformed_sanitizer_coverage_ignorelist
            };
            Diag::new(id, Span::INVALID).arg(m)
        }
        ArgError::DeprecatedArg(a, r) => {
            Diag::new(DiagId::drv_deprecated_arg, Span::INVALID).arg(a).arg(r)
        }
        ArgError::IncompatibleFpEvalMethod(i) => {
            Diag::new(DiagId::drv_incompatible_fp_eval_method_options, Span::INVALID).arg(*i)
        }
        ArgError::MemtagStackRequiresMte => {
            Diag::new(DiagId::drv_stack_tagging_requires_hardware_feature, Span::INVALID)
        }
        ArgError::PatchableEntryOffset => {
            Diag::new(DiagId::drv_unsupported_fpatchable_function_entry_argument, Span::INVALID)
        }
    };
    d.emit(engine);
}

/// clang's `HandleImmediateArgs`: a toolchain probe prints its answer
/// and stops, whatever else is given; the first in clang's order wins
/// (spec/driver.md "Toolchain probes"). `None` when no probe was given.
fn immediate(args: &Args, tc: &Toolchain, io: &mut Io, drv: &DiagEngine<'_>) -> Option<i32> {
    let p = &args.probe;
    if !p.any() && !args.print_resource_dir {
        return None;
    }
    let mut line = |s: &str| {
        let _ = writeln!(io.stdout, "{s}");
        let _ = io.stdout.flush();
        Some(0)
    };
    if p.dumpmachine {
        return line(tc.target.triple);
    }
    if p.dumpversion {
        // The clang compatibility version, as `__clang_major__` says:
        // probes compare it with clang/GCC thresholds.
        return line(args.predef.clang_compat.version());
    }
    if p.search_dirs {
        return Some(delegate(args, tc, io, drv, &["-print-search-dirs".to_owned()]));
    }
    if args.print_resource_dir {
        return line(&tc.resource_dir);
    }
    if let Some(name) = &p.file_name {
        // kiln's own resource directory first (`include`, ...), then
        // what the linking clang++ finds (`libc.so`, `crtbegin.o`).
        let own = std::path::Path::new(&tc.resource_dir).join(name);
        if !name.is_empty() && own.exists() {
            return line(&own.display().to_string());
        }
        // libc++'s module manifest, for build systems' `import std;`
        // (CMake's `CXX_MODULE_STD`; spec/driver.md "Module cache").
        if name == "libc++.modules.json"
            && let Some(json) = tc.libcxx_modules_json()
        {
            return line(&json.display().to_string());
        }
        return Some(delegate(args, tc, io, drv, &[format!("-print-file-name={name}")]));
    }
    if let Some(name) = &p.prog_name {
        return Some(delegate(args, tc, io, drv, &[format!("-print-prog-name={name}")]));
    }
    if p.libgcc_file_name {
        return Some(delegate(args, tc, io, drv, &["-print-libgcc-file-name".to_owned()]));
    }
    if p.target_triple {
        return line(tc.target.triple);
    }
    if p.multiarch {
        return line(tc.target.multiarch);
    }
    // `-print-sysroot` (GCC's): the `--sysroot`, else an empty line.
    line(args.sysroot.as_deref().unwrap_or(""))
}

/// Asks the linking clang++ (with the toolchain flags a link passes it)
/// and relays its answer: the honest one for the libraries and programs
/// a kiln link uses.
fn delegate(
    args: &Args,
    tc: &Toolchain,
    io: &mut Io,
    drv: &DiagEngine<'_>,
    probe: &[String],
) -> i32 {
    let mut cmd = link::Command::new(tc, toolchain::Tool::Linker);
    for a in codegen_cmd::toolchain_link_args(args, tc) {
        cmd.arg(a);
    }
    for a in probe {
        cmd.arg(a.clone());
    }
    let ok = cmd.run(None, &mut io.stdout, &io.stderr, drv);
    drv.flush();
    i32::from(!ok)
}

pub(crate) fn print_version(w: &mut dyn Write, tc: &Toolchain, args: &Args, verbose: bool) {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.display().to_string()))
        .unwrap_or_default();
    let _ = write!(
        w,
        "kiln version {} (C++26 frontend, LLVM IR backend)\nTarget: {}\nThread model: posix\n\
         InstalledDir: {dir}\n",
        version::VERSION,
        tc.target.triple
    );
    // WP-1016: the selected LLVM (spec/driver.md "LLVM discovery").
    let _ = match &tc.llvm {
        Ok(i) => writeln!(w, "LLVM backend: {} ({})", i.major, i.dir.display()),
        Err(_) => writeln!(w, "LLVM backend: none (kiln supports LLVM {})", llvm::supported_text()),
    };
    if verbose {
        let (compat, source) = (args.predef.clang_compat, args.predef.clang_compat_source);
        let _ = writeln!(w, "Clang compat: {} ({})", compat.major(), source.label());
    }
    // A wrapper with an in-process back end names it (spec/driver.md
    // "In-process back end"); the stock binary sets none.
    if let Some(l) = version::built_in_backend() {
        let _ = writeln!(w, "{l}");
    }
    if let Some(reason) = tc.gcc_program_unused.as_ref().filter(|_| verbose) {
        let _ = writeln!(w, "GCC of the command's program '{}' not used: {reason}", args.argv0);
    }
    for option in args.gcc_ignored_options.iter().filter(|_| verbose) {
        let limit = if gcc_options::has_limit(option) {
            "; see the limit in docs/KNOWN_ISSUES.md, \"Flags and attributes\""
        } else {
            ""
        };
        let _ =
            writeln!(w, "GCC option '{option}' of the command's program read and ignored{limit}");
    }
    if verbose && let Some(g) = &tc.gcc {
        for c in &tc.gcc_candidates {
            let _ = writeln!(w, "Found candidate GCC installation: {c}");
        }
        let _ = write!(
            w,
            "Selected GCC installation: {}\n\
             Candidate multilib: .;@m64\nSelected multilib: .;@m64\n",
            g.path
        );
    }
    // Which files this kiln reads back (spec/driver.md "Build identity").
    let _ = writeln!(w, "{}", version::build_line(verbose));
}

/// The standard of an input in `lang`, or the error to report (also the
/// per-input `-cc1` error for an invalid `-fvisibility=` value).
pub(crate) fn input_std(args: &Args, lang: Lang) -> Result<LangStd, Box<Diag>> {
    let cplusplus = lang == Lang::Cxx;
    if let Some(a) = &args.invalid_visibility {
        let v = a.strip_prefix("-fvisibility=").unwrap_or(a);
        return Err(Box::new(Diag::new(DiagId::drv_invalid_value, Span::INVALID).arg(a).arg(v)));
    }
    // clang's cc1: `-fgnu89-inline` is C only.
    if cplusplus && args.predef.gnu89_inline == Some(true) {
        return Err(Box::new(
            Diag::new(DiagId::drv_argument_not_allowed_with, Span::INVALID)
                .arg("-fgnu89-inline")
                .arg("C++"),
        ));
    }
    if args.ansi {
        // `-ansi` (the last of it and `-std=`): `-std=c89` for C,
        // `-std=c++98` for C++ (clang 19/22 `Clang::ConstructJob`).
        let s = if cplusplus { "c++98" } else { "c89" };
        let std = LangStd::parse(s).unwrap_or_else(|| LangStd::default_for(cplusplus));
        return Ok(std);
    }
    let Some(s) = &args.std else { return Ok(LangStd::default_for(cplusplus)) };
    let compat19 = args.predef.clang_compat == kiln_pp::ClangCompat::Clang19;
    // clang 19 has no `iso9899:2024` alias for C23 (clang 20 added it).
    let parsed = LangStd::parse(s).filter(|_| !(compat19 && s == "iso9899:2024"));
    let foreign = toolchain::foreign_std(s, compat19);
    let std = match parsed {
        Some(std) => std,
        // An OpenCL or HLSL standard clang knows but kiln does not
        // compile: clang's wrong-language error, whatever the input.
        None if foreign => {
            return Err(Box::new(
                Diag::new(DiagId::drv_argument_not_allowed_with, Span::INVALID)
                    .arg(format!("-std={s}"))
                    .arg(if cplusplus { "C++" } else { "C" }),
            ));
        }
        None => {
            let mut d =
                Diag::new(DiagId::drv_invalid_value, Span::INVALID).arg(format!("-std={s}")).arg(s);
            for (spell, what) in toolchain::std_notes(cplusplus, compat19) {
                d = d.with_note(
                    Diag::new(DiagId::drv_note_use_std, Span::INVALID).arg(spell).arg(what),
                );
            }
            return Err(Box::new(d));
        }
    };
    if std.cplusplus != cplusplus {
        return Err(Box::new(
            Diag::new(DiagId::drv_argument_not_allowed_with, Span::INVALID)
                .arg(format!("-std={s}"))
                .arg(if cplusplus { "C++" } else { "C" }),
        ));
    }
    Ok(std)
}

/// Writes `text` to `path` (`-` is standard output), a relative path
/// in `args`' working directory. An error if that is an input
/// ([`output_input`]).
pub(crate) fn write_output(
    args: &Args,
    path: Option<&str>,
    text: &str,
    stdout: &mut dyn Write,
) -> Result<(), String> {
    match path {
        None | Some("-") => stdout
            .write_all(text.as_bytes())
            .and_then(|()| stdout.flush())
            .map_err(|e| e.to_string()),
        Some(p) => {
            args.check_output(p)?;
            std::fs::write(args.fs_path(p), text).map_err(|e| {
                if e.kind() == io::ErrorKind::NotFound {
                    "No such file or directory".to_owned()
                } else {
                    e.to_string()
                }
            })
        }
    }
}

/// Reports the command line's action errors. Every action takes every
/// dump and `-verify` (WP-1745): `-fdump-ast` is an action of its own
/// (`Args::parse`), the layout and CFG dumps print beside a codegen
/// job's output and are unused by `-E`, and `-verify` checks the
/// diagnostics of any job (spec/driver.md "-verify").
fn check_action(args: &Args, drv: &DiagEngine<'_>) {
    // WP-813: clang's `XRayArgs` checks.
    for d in args.codegen.xray_errors() {
        d.emit(drv);
    }
}

/// Writes the main output (to `-o` only with `to_output`, see
/// [`output_input::writes_output`]) and the side dependency files; returns
/// the exit status.
fn write_results(
    args: &Args,
    diag_opts: &DiagOptions,
    io: &mut Io,
    output: &str,
    errors: u32,
    side_deps: Vec<(String, String)>,
    to_output: bool,
) -> i32 {
    let mut status = i32::from(errors > 0);
    let out_path = if !to_output {
        None
    } else if args.deps.only.is_some() {
        args.deps.file.as_deref().or(args.output.as_deref())
    } else if args.action == Action::Precompile {
        // `-o` names the module file, written by the job.
        None
    } else {
        args.output.as_deref()
    };
    let to_file = out_path.is_some_and(|p| p != "-");
    if !(errors > 0 && to_file)
        && let Err(e) = write_output(args, out_path, output, &mut io.stdout)
    {
        report_output_error(diag_opts, &io.stderr, out_path.unwrap_or("-"), &e);
        status = 1;
    }
    if errors == 0 {
        for (f, text) in side_deps {
            if let Err(e) = write_output(args, Some(&f), &text, &mut io.stdout) {
                report_output_error(diag_opts, &io.stderr, &f, &e);
                status = 1;
            }
        }
    }
    status
}

/// All of standard input as text (lossily decoded).
fn read_stdin(stdin: &mut dyn Read) -> String {
    let mut bytes = Vec::new();
    match stdin.read_to_end(&mut bytes) {
        Ok(_) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

/// Builds each of `units` (header-unit `-x` inputs of a compile or a
/// link) as a header unit, as `--precompile` would (spec/modules.md
/// §11.6): its module file is `-o` for the only input, else
/// `<stem>.pcm`. Returns the errors.
fn build_header_units(
    args: &Args,
    tc: &Toolchain,
    units: &[&args::Input],
    diag_opts: &DiagOptions,
    io: &Io,
) -> u32 {
    let mut a = args.clone();
    a.action = Action::Precompile;
    if units.len() > 1 {
        a.output = None;
    }
    let mut errors = 0;
    for u in units {
        a.header_unit_main = args.header_unit_of(u);
        let std = match input_std(&a, Lang::Cxx) {
            Ok(s) => s,
            Err(d) => {
                let sm = SourceManager::new();
                let e = make_engine(&sm, diag_opts, io.stderr.clone(), None);
                (*d).emit(&e);
                e.flush();
                errors += 1;
                continue;
            }
        };
        errors += syntax_only(&a, tc, std, &u.path, None, diag_opts, io).errors;
    }
    errors
}

/// One `-fsyntax-only` input.
#[allow(clippy::too_many_arguments)]
pub(crate) fn syntax_only(
    args: &Args,
    tc: &Toolchain,
    std: LangStd,
    path: &str,
    stdin_text: Option<String>,
    diag_opts: &DiagOptions,
    io: &Io,
) -> JobResult {
    // `-fkiln-pch-snapshot=check` (WP-1392): the job's results are
    // replay's, after the comparison.
    if let Some(replay) = pch_snapshot::check_replay(args) {
        let diff =
            pch_snapshot::check_difference(args, tc, std, path, stdin_text.as_deref(), diag_opts);
        let job = Job {
            args: &replay,
            toolchain: tc,
            std,
            path,
            stdin_text,
            diag_opts,
            stderr: io.stderr.clone(),
            asm: false,
        };
        let mut r = SyntaxJob(job).run();
        if let Some(d) = diff {
            pch_snapshot::report_mismatch(args, diag_opts, &io.stderr, &d);
            r.errors += 1;
        }
        return r;
    }
    let job = Job {
        args,
        toolchain: tc,
        std,
        path,
        stdin_text,
        diag_opts,
        stderr: io.stderr.clone(),
        asm: false,
    };
    SyntaxJob(job).run()
}

/// The driver's warnings about the command line, with its `-W` options
/// applied, before any job runs: clang's deprecated `treating 'c' input as
/// 'c++' when in C++ mode` once per promoted input (spec/driver.md "Input
/// languages"), then `-Woption-ignored` for `-m[no-]outline-atomics` (the
/// last one written) on a non-`AArch64` target, once per source input, as
/// clang warns once per compile job, and the x86 feature flags' warnings
/// (WP-1000: `argument unused during compilation` for the ones clang
/// claims on `AArch64`, `the clang compiler does not support '-m3dnow'` on
/// x86-64), and clang's `-mlarge-data-threshold=` warning without a
/// medium or large x86-64 code model (WP-1419). `true` when `-Werror`
/// made one an error (clang then runs no job).
/// WP-1795: the FP state machine's overriding warnings, once per compile
/// job (clang `RenderFloatingPointOptions`; not for a `.s` input, which
/// `ClangAs` assembles).
fn fp_warning_diags(args: &Args, inputs: &[&args::Input]) -> Vec<Diag> {
    let jobs = inputs
        .iter()
        .filter(|i| codegen_cmd::is_source(i) && i.asm != Some(args::AsmKind::Plain))
        .count();
    let one: Vec<Diag> = args
        .fp_model()
        .warnings
        .iter()
        .map(|w| match w {
            fp_flags::FpWarning::ComplexRange { implied_by, flag, old, new } => {
                Diag::new(DiagId::drv_overriding_complex_range, Span::INVALID)
                    .arg(implied_by)
                    .arg(flag)
                    .arg(*old)
                    .arg(*new)
            }
            fp_flags::FpWarning::Option(old, new) => {
                Diag::new(DiagId::drv_overriding_option, Span::INVALID).arg(old).arg(new)
            }
        })
        .collect();
    (0..jobs).flat_map(|_| one.iter().cloned()).collect()
}

pub(crate) fn driver_warnings(
    args: &Args,
    tc: &Toolchain,
    inputs: &[&args::Input],
    diag_opts: &DiagOptions,
    engines: &dyn Engines,
) -> bool {
    let promoted = args.promoted_inputs(inputs);
    let ignored = args.outline_atomics.filter(|_| !tc.target.is_aarch64());
    // WP-1422: clang 19 `addMachineOutlinerArgs` warns about `-moutline`
    // (the last of it and `-mno-outline`) off `AArch64`, once per job.
    let no_outline = args.codegen.outline == Some(true) && !tc.target.is_aarch64();
    // WP-813: XRay's options without `-fxray-instrument` (clang claims
    // them only with it).
    let mut unused_xray =
        if args.quiet_unused_arguments { Vec::new() } else { args.codegen.unused_xray_args() };
    // WP-846: clang claims `-msign-return-address=` on `AArch64` only.
    if !args.quiet_unused_arguments && !tc.target.is_aarch64() {
        unused_xray.extend(args.codegen.sign_return_address_written.iter().cloned());
    }
    // WP-1115: the `-ftime-trace` family without a compiler job that
    // writes the trace (`-fsyntax-only`), or the modifiers without
    // `-ftime-trace`.
    if !args.quiet_unused_arguments {
        unused_xray.extend(time_trace::unused(args).iter().cloned());
        // WP-1044: the driver's separate `-ftrapv-handler <name>`.
        unused_xray.extend(args.codegen.trapv_handler_separate.iter().cloned());
        // WP-1801: the phase options a job that ends early leaves unused.
        unused_xray.extend(unused_phase_args(args, inputs));
        // WP-1863: the coverage lists without coverage.
        let san = args.sanitize(!tc.target.is_aarch64(), tc.target.triple).0;
        unused_xray.extend(args.sanitize.unused_coverage_lists(&san));
    }
    // WP-1000: the x86 feature flags clang claims on `AArch64` without an
    // error (`-msse4`, `-msse4.2`, `-m[no-]3dnow[a]`), and on x86 its
    // warning for the dropped `-m3dnow` / `-m3dnowa`.
    let v22 = args.predef.clang_compat == kiln_pp::ClangCompat::Clang22;
    let mut no_3dnow: Vec<&String> = Vec::new();
    let general = |a: &&String| *a == x86_features::GENERAL_REGS_ONLY;
    for a in
        args.x86_feature_flags.iter().filter(|a| !x86_features::unknown_at(a, v22) && !general(a))
    {
        if tc.target.is_aarch64() {
            if !args.quiet_unused_arguments && x86_features::non_x86_spelling(a, v22).is_none() {
                unused_xray.push(a.clone());
            }
        } else if x86_features::is_3dnow(a) && !a.starts_with("-mno-") {
            no_3dnow.push(a);
        }
    }
    // WP-1397: the retired `-fkiln-pch-image`, once per invocation.
    let image = args.pch.image_ignored.as_deref();
    // WP-1419: clang's x86-64 `-mlarge-data-threshold=` without
    // `-mcmodel=medium` / `large`, once per job.
    let threshold_ignored = args.codegen.large_data_threshold_ignored(!tc.target.is_aarch64());
    let fp_warnings = fp_warning_diags(args, inputs);
    if promoted.is_empty()
        && fp_warnings.is_empty()
        && ignored.is_none()
        && !no_outline
        && !threshold_ignored
        && unused_xray.is_empty()
        && no_3dnow.is_empty()
        && image.is_none()
    {
        return false;
    }
    let sm = SourceManager::new();
    let e = engines.make(&sm, &codegen_cmd::driver_diag_options(diag_opts), Some(&args.program));
    for (_, (from, to)) in promoted {
        Diag::new(DiagId::drv_treating_input_as_cxx, Span::INVALID).arg(from).arg(to).emit(&e);
    }
    for d in fp_warnings {
        d.emit(&e);
    }
    if let Some(on) = ignored {
        let flag = if on { "-moutline-atomics" } else { "-mno-outline-atomics" };
        for _ in inputs.iter().filter(|i| codegen_cmd::is_source(i)) {
            Diag::new(DiagId::drv_option_ignored, Span::INVALID)
                .arg(tc.target.arch)
                .arg(flag)
                .emit(&e);
        }
    }
    if no_outline {
        for _ in inputs.iter().filter(|i| codegen_cmd::is_source(i)) {
            Diag::new(DiagId::drv_option_ignored, Span::INVALID)
                .arg(tc.target.arch)
                .arg("-moutline")
                .emit(&e);
        }
        // clang's LTO link job warns again (`addLTOOptions` calls
        // `addMachineOutlinerArgs` for the linker plugin; WP-1449).
        if args.action == Action::Link && args.codegen.lto.is_some() && !args.compile.emit_llvm {
            Diag::new(DiagId::drv_option_ignored, Span::INVALID)
                .arg(tc.target.arch)
                .arg("-moutline")
                .emit(&e);
        }
    }
    if threshold_ignored {
        large_data_threshold_warnings(inputs, &e);
    }
    if let Some(flag) = image {
        Diag::new(DiagId::drv_pch_image_ignored, Span::INVALID).arg(flag).emit(&e);
    }
    for x in unused_xray.iter().filter(|x| !args.no_unused.quiet(x)) {
        Diag::new(DiagId::drv_argument_unused, Span::INVALID).arg(x).emit(&e);
    }
    for _ in inputs.iter().filter(|i| codegen_cmd::is_source(i)) {
        for a in &no_3dnow {
            Diag::new(DiagId::drv_clang_unsupported, Span::INVALID).arg(*a).emit(&e);
        }
    }
    e.flush();
    engines.done(&e);
    e.error_count() > 0
}

/// The `-c`, `-S`, `-fsyntax-only` and `-fmodule-output` that clang's
/// driver leaves unclaimed, in command-line order (WP-1801). With a final
/// phase before the backend (`-E`, `-M`, `-fsyntax-only`, `--precompile`,
/// `-fmodule-header`), clang 22 claims no `-c` or `-S`, and clang 19 no
/// `-S` when `-c` is also given. `-fmodule-header` claims `-fsyntax-only`
/// only when a header is checked, and `-fmodule-output` only with a header
/// or module unit input.
fn unused_phase_args(args: &Args, inputs: &[&args::Input]) -> Vec<String> {
    // `-fdump-ast` makes the job syntax-only as clang's `-cc1 -ast-dump`
    // does, behind a driver phase that claims `-c` and `-S`.
    let dumped = args.dump_ast.is_some() && !args.phase_args.iter().any(|a| a == "-fsyntax-only");
    let early =
        (matches!(args.action, Action::Preprocess | Action::SyntaxOnly | Action::Precompile)
            && !dumped)
            || args.deps.only.is_some();
    let has_c = args.phase_args.iter().any(|a| a == "-c");
    let mh = args.module_header.is_some()
        && args.deps.only.is_none()
        && matches!(args.action, Action::Precompile | Action::SyntaxOnly);
    let builds =
        || inputs.iter().any(|i| args.module_header_job(i) == args::ModuleHeaderJob::Build);
    let module_input = || inputs.iter().any(|i| args.is_module_header_or_unit(i));
    args.phase_args
        .iter()
        .filter(|a| match a.as_str() {
            "-c" => early && args.clang22(),
            "-S" => early && (args.clang22() || has_c),
            "-fsyntax-only" => mh && !builds(),
            _ => mh && !module_input(),
        })
        .cloned()
        .collect()
}

/// clang's x86-64 warning for `-mlarge-data-threshold=` without
/// `-mcmodel=medium` / `large`, once per compile job (WP-1419).
pub(crate) fn large_data_threshold_warnings(inputs: &[&args::Input], e: &DiagEngine<'_>) {
    for _ in inputs.iter().filter(|i| codegen_cmd::is_source(i)) {
        Diag::new(DiagId::drv_large_data_threshold_invalid_code_model, Span::INVALID)
            .arg("mlarge-data-threshold=")
            .emit(e);
    }
}

/// The inputs that exist (`-` is standard input); the others are errors.
/// Under an `overlay` (the library entry's, spec/source.md "Overlay") an
/// input exists in the tree it describes: a created file does, a removed
/// one does not.
pub(crate) fn existing_inputs<'a>(
    args: &'a Args,
    overlay: Option<&kiln_source::Overlay>,
    drv: &DiagEngine<'_>,
) -> Vec<&'a args::Input> {
    args.inputs
        .iter()
        .filter(|i| {
            // A `-fmodule-header=user|system` input names a header the
            // job looks up (spec/modules.md §11.6).
            let looked_up = matches!(
                args.header_unit_of(i),
                Some(args::HeaderUnitLookup::User | args::HeaderUnitLookup::System)
            );
            let exists = |p: &std::path::Path| match overlay {
                None => p.exists(),
                Some(o) => {
                    let mut cache = kiln_source::DirCache::default();
                    !matches!(o.resolve(p, &mut cache), kiln_source::Resolved::Missing)
                }
            };
            let ok = i.path == "-" || looked_up || exists(&args.fs_path(&i.path));
            if !ok {
                Diag::new(DiagId::drv_no_such_file, Span::INVALID).arg(&i.path).emit(drv);
            }
            ok
        })
        .collect()
}

/// The toolchain of `args` (`--target`, `--sysroot`, `-resource-dir`,
/// `--gcc-install-dir` / `--gcc-toolchain`, `--llvm-dir`), reporting a bad
/// target, GCC directory or explicitly named LLVM to `drv`. Shared with the crash reproducer ([`crash`]).
pub(crate) fn toolchain_of(args: &Args, drv: &DiagEngine<'_>) -> Toolchain {
    toolchain_for(args, &CommandProgram::of(args), drv)
}

/// [`toolchain_of`] for `args`, whose program is `program`.
pub(crate) fn toolchain_for(
    args: &Args,
    program: &CommandProgram,
    drv: &DiagEngine<'_>,
) -> Toolchain {
    toolchain_with(args, program, toolchain::DEFAULT_GCC, drv)
}

/// [`toolchain_for`] in a kiln built with `KILN_DEFAULT_GCC=<default_gcc>`.
fn toolchain_with(
    args: &Args,
    program: &CommandProgram,
    default_gcc: Option<&str>,
    drv: &DiagEngine<'_>,
) -> Toolchain {
    let target = match &args.target {
        None => Target::host(),
        Some(t) => Target::parse(t).unwrap_or_else(|| {
            Diag::new(DiagId::drv_unsupported_target, Span::INVALID).arg(t).emit(drv);
            Target::host()
        }),
    };
    // The toolchain's directories of the command line are found from the
    // working directory (spec/driver.md "Working directory").
    let dir =
        |d: &Option<String>| d.as_deref().map(|d| args.fs_path(d).to_string_lossy().into_owned());
    let mut tc = Toolchain::without_gcc(
        target,
        dir(&args.sysroot).as_deref(),
        dir(&args.resource_dir).as_deref(),
        dir(&args.llvm_dir).as_deref(),
        &args.env,
    );
    tc.work_dir = args.work_dir.clone();
    if let Err(e) = &tc.llvm
        && e.is_explicit()
    {
        e.emit(drv);
    }
    let (install_dir, gcc_toolchain) = (dir(&args.gcc_install_dir), dir(&args.gcc_toolchain));
    let header_sysroot = dir(if args.isysroot.is_some() { &args.isysroot } else { &args.sysroot });
    let request = GccRequest {
        install_dir: install_dir.as_deref(),
        toolchain: gcc_toolchain.as_deref(),
        program: Some((&args.argv0, program)),
        header_sysroot: header_sysroot.as_deref(),
        default_gcc,
    };
    if let Err(dir) = tc.choose_gcc(&request, &args.env) {
        Diag::new(DiagId::drv_invalid_gcc_install_dir, Span::INVALID).arg(dir).emit(drv);
    }
    tc
}

/// [`toolchain_of`] with its diagnostics dropped.
pub(crate) fn quiet_toolchain_of(args: &Args) -> Toolchain {
    let dsm = SourceManager::new();
    let diag_opts = DiagOptions::default();
    let drv = make_engine(&dsm, &diag_opts, SharedWriter::new(io::sink()), None);
    toolchain_of(args, &drv)
}

/// The realized header search list of parsed command-line `args` (WP-4220):
/// resolves the toolchain through [`toolchain_of`] and builds the
/// [`kiln_pp::SearchList`] (with each directory's [`kiln_pp::SearchDirOrigin`],
/// WP-4218) using the same implementation as driver jobs (`spec/driver.md`
/// "Toolchain").
///
/// The C++ vs C mode follows the first input's language ([`Args::input_lang`])
/// when an input is present, else `-std=` when recognized, else [`Args::mode`].
pub fn search_list(args: &Args) -> kiln_pp::SearchList {
    let tc = quiet_toolchain_of(args);
    let cplusplus = args
        .inputs
        .first()
        .map(|i| args.input_lang(i) == Lang::Cxx)
        .or_else(|| args.std.as_deref().and_then(LangStd::parse).map(|s| s.cplusplus))
        .unwrap_or(args.mode == args::DriverMode::Gxx);
    pp_cmd::build_search_list(args, &tc, cplusplus, None)
}

/// The hidden `-fkiln-crash-for-testing=` (spec/driver.md "Internal
/// compiler errors"); per thread, so set (or cleared) on every run.
pub(crate) fn crash_for_testing(args: &Args) {
    kiln_source::activity::set_crash_for_testing(args.crash_for_testing);
    if args.crash_for_testing == Some(kiln_source::activity::Phase::Driver) {
        // Entering the requested phase panics: a crash outside any input.
        drop(kiln_source::activity::enter(
            kiln_source::activity::Phase::Driver,
            kiln_source::Loc::INVALID,
        ));
    }
}

/// The diagnostic options of the command line's jobs.
pub(crate) fn diag_options(args: &Args) -> DiagOptions {
    let mut diag_opts = DiagOptions::from_args(&args.diag_args);
    diag_opts.clang_compat = args.predef.clang_compat.major();
    diag_opts
}

/// The options of the driver's main engine: the jobs' without `-W` and
/// `-R`.
pub(crate) fn driver_options(diag_opts: &DiagOptions) -> DiagOptions {
    let mut drv_opts = diag_opts.clone();
    drv_opts.warnings.clear();
    drv_opts.remarks.clear();
    drv_opts
}

/// The driver's checks of the command line before the toolchain is
/// built, reported to `drv`.
pub(crate) fn command_line_checks(args: &Args, drv: &DiagEngine<'_>) {
    for e in &args.errors {
        emit_arg_error(e, drv);
    }
    // spec/driver.md "Back-end selection": a bad `KILN_BACKEND` is a
    // usage error, as a bad `-fkiln-backend=` is.
    if let Err((arg, v)) = hod::selected(args) {
        Diag::new(DiagId::drv_invalid_value, Span::INVALID).arg(arg).arg(v).emit(drv);
    }
    for f in &args.frameworks {
        Diag::new(DiagId::drv_framework_dir_ignored, Span::INVALID).arg(f).emit(drv);
    }
    // spec/driver.md "Time trace": clang checks the granularity only when
    // a compiler job writes the trace.
    if let Err((flag, value)) = time_trace::settings(args) {
        Diag::new(DiagId::drv_invalid_int_value, Span::INVALID).arg(flag).arg(value).emit(drv);
    }
}

pub(crate) fn unsupported_clang_command(args: &Args) -> Option<&ArgError> {
    args.errors
        .iter()
        .find(|e| matches!(e, ArgError::ClangClMode { .. } | ArgError::WindowsResponseFiles))
}

pub(crate) fn refuse_clang_command(
    args: &Args,
    program: &CommandProgram,
    drv: &DiagEngine<'_>,
) -> bool {
    if clang_config::refuse(args, program, drv) {
        return true;
    }
    if let Some(error) = unsupported_clang_command(args) {
        emit_arg_error(error, drv);
        return true;
    }
    false
}

/// The driver's checks of the command line against the toolchain `tc`
/// (target features, sanitizers), reported to `drv`.
pub(crate) fn toolchain_checks(args: &Args, tc: &Toolchain, drv: &DiagEngine<'_>) {
    let (target_features, feature_errors) = features::resolve(args, &tc.target);
    for e in &feature_errors {
        emit_arg_error(e, drv);
    }
    // spec/driver.md "Sanitizers".
    let (sanitize, sanitize_errors) = args.sanitize(!tc.target.is_aarch64(), tc.target.triple);
    // WP-1151: clang's `hasTargetFeatureMTE`, by `-fclang-compat=`.
    let mte = target_features.memtag_hw;
    for e in &sanitize_errors {
        emit_arg_error(e, drv);
    }
    for f in &args.sanitize.ignorelists {
        if !args.fs_path(f).exists() {
            emit_arg_error(&ArgError::NoSuchFile(f.clone()), drv);
        }
    }
    // WP-1032: the lists LLVM's `SpecialCaseList` rejects.
    for e in &args.sanitize.ignorelist_errors(sanitize.opts.kinds, &tc.resource_dir, args.clang22())
    {
        emit_arg_error(e, drv);
    }
    // WP-1863: `-fsanitize-coverage=` and its lists come next in clang.
    for e in &args.sanitize.coverage_errors(sanitize.opts.kinds, args.clang22()) {
        emit_arg_error(e, drv);
    }
    // WP-1138: clang checks the target feature after the option errors.
    for e in &sanitize.hardware_errors(tc.target.is_aarch64(), mte) {
        emit_arg_error(e, drv);
    }
}

/// Whether the command line has no input to run (`inputs` are those that
/// exist): clang counts linker inputs (`-l`, `-Wl,`, `-Xlinker`,
/// `-rpath`, `-z`, `-r`) as inputs, so `clang++ -Wl,--version` runs the
/// linker alone (Meson's linker probe, WP-920).
fn no_inputs(args: &Args, inputs: &[&args::Input]) -> bool {
    let linker_inputs = args.link.iter().any(|l| l.kind.is_input());
    inputs.is_empty() && !(linker_inputs && args.inputs.is_empty())
}

/// The driver's checks of the inputs and the action, reported to `drv`
/// (`inputs` are those that exist).
pub(crate) fn input_checks(
    args: &Args,
    tc: &Toolchain,
    inputs: &[&args::Input],
    drv: &DiagEngine<'_>,
) {
    if no_inputs(args, inputs) {
        Diag::new(DiagId::drv_no_input_files, Span::INVALID).emit(drv);
    }
    // WP-1419: clang 19 reports an unclaimed target-specific option (the
    // x86-only `-mlarge-data-threshold=` on `AArch64`) after building the
    // jobs, and only when the driver saw no error (clang 22 reports it
    // with the target's other errors, `features::resolve`).
    if args.codegen.large_data_threshold.is_some()
        && tc.target.is_aarch64()
        && args.predef.clang_compat != kiln_pp::ClangCompat::Clang22
        && drv.error_count() == 0
    {
        let t = args.target.as_deref().unwrap_or(tc.target.triple);
        emit_arg_error(
            &ArgError::UnsupportedForTarget("-mlarge-data-threshold=".to_owned(), t.into()),
            drv,
        );
    }
    if drv.error_count() == 0 {
        check_action(args, drv);
    }
    if drv.error_count() == 0 && args.deps.missing_generated && args.deps.only.is_none() {
        // clang `Clang::ConstructJob`: `-MG` only lists headers for `-M`/`-MM`.
        Diag::new(DiagId::drv_mg_requires_m_or_mm, Span::INVALID).emit(drv);
    }
}

/// Runs the driver on `argv` (without the program name) as `kiln++`: every
/// input is C++ unless `-x` or `--driver-mode=gcc` says otherwise. Returns
/// the exit code: 0 on success, 1 on any error (clang's convention).
pub fn run(command_line: &[String], io: Io) -> i32 {
    run_as("kiln++", command_line, io)
}

/// Runs the driver on `argv` (without the program name) for the program
/// `argv0`, whose basename is the driver diagnostics' prefix and whose
/// name picks the driver mode (`kiln` or `kiln++`) and default
/// `-fclang-compat` for versioned clang names
/// (`[<triple>-](clang|clang++|clang-cpp|clang-c++|clang-g++)-NN` and
/// `[<triple>-]clang-scan-deps-NN`; spec/driver.md "Driver modes"). Returns
/// the exit code as [`run`].
pub fn run_as(argv0: &str, command_line: &[String], io: Io) -> i32 {
    let prepared = rsp::expand_cli_args(argv0, command_line, &kiln_source::WorkDir::process());
    run_prepared_as(argv0, prepared, io)
}

#[allow(clippy::too_many_lines, reason = "the driver's phases in order, one dispatch per action")]
pub(crate) fn run_prepared_as(
    argv0: &str,
    prepared: Result<rsp::DriverArgs, rsp::RspError>,
    mut io: Io,
) -> i32 {
    // clang prints an `@file` that exists but cannot be read (or that
    // names itself) bare, and stops (spec/driver.md "Response files").
    let rsp::DriverArgs { words: command_line, expanded } = match prepared {
        Ok(prepared) => prepared,
        Err(e) => {
            let _ = writeln!(io.stderr, "{e}");
            let _ = io.stderr.flush();
            return 1;
        }
    };
    // `kiln-scan-deps` and its `clang-scan-deps*` aliases (spec/modules.md
    // §11.9).
    if scan_deps::is_scanner_name(args::program_basename(argv0)) {
        return scan_deps::run(argv0, &command_line, io);
    }
    let mut args = if expanded {
        Args::parse_expanded_as(argv0, &command_line)
    } else {
        Args::parse_as(argv0, &command_line)
    };
    pch_snapshot::phase("arguments");
    crash_for_testing(&args);
    let diag_opts = diag_options(&args);
    let dsm = SourceManager::new();
    let drv =
        make_engine(&dsm, &driver_options(&diag_opts), io.stderr.clone(), Some(&args.program));
    let program = CommandProgram::of(&args);
    if refuse_clang_command(&args, &program, &drv) {
        drv.flush();
        return 1;
    }
    command_line_checks(&args, &drv);
    let tc = toolchain_for(&args, &program, &drv);
    pch_snapshot::phase("toolchain");
    toolchain_checks(&args, &tc, &drv);
    if args.help {
        let _ = io.stdout.write_all(help::HELP.as_bytes());
        return 0;
    }
    // An explicitly named LLVM that is not usable stops everything, before
    // any probe delegates to it (spec/driver.md "LLVM discovery").
    if tc.llvm.as_ref().is_err_and(llvm::LlvmError::is_explicit) {
        drv.flush();
        return 1;
    }
    if let Some(rc) = immediate(&args, &tc, &mut io, &drv) {
        return rc;
    }
    if args.version {
        print_version(&mut io.stdout, &tc, &args, false);
        let _ = io.stdout.flush();
    }
    if args.verbose {
        print_version(&mut io.stderr, &tc, &args, true);
    }
    args.input_files = output_input::InputFiles::of(&args, &tc);
    let inputs = existing_inputs(&args, None, &drv);
    if no_inputs(&args, &inputs)
        && (args.version || args.verbose)
        && args.inputs.is_empty()
        && drv.error_count() == 0
    {
        return 0;
    }
    if !input_stage(&args, &tc, &inputs, &diag_opts, drv, &io.stderr, &|_| {}) {
        return 1;
    }
    match module_header_jobs(&args, &inputs, &diag_opts, &io.stderr) {
        Err(()) => 1,
        Ok(Some(groups)) => groups
            .into_iter()
            .map(|(a, group)| {
                run_jobs(a.as_ref().unwrap_or(&args), &tc, group, &diag_opts, &mut io)
            })
            .max()
            .unwrap_or(0),
        Ok(None) => run_jobs(&args, &tc, inputs, &diag_opts, &mut io),
    }
}

/// The jobs of a `-fmodule-header` run (spec/modules.md §11.6; WP-1801),
/// in command-line order: each run of consecutive inputs that are built
/// (`None`: under `args`) or preprocessed (under a copy of `args` with
/// `-E`'s action, to `-o` or standard output), after clang's warning for
/// each unused input. `Err` after clang's error for `-o` with more than
/// one output. `Ok(None)` without `-fmodule-header` (or under `-M`).
type ModuleHeaderGroups<'a> = Vec<(Option<Args>, Vec<&'a args::Input>)>;

fn module_header_jobs<'a>(
    args: &Args,
    inputs: &[&'a args::Input],
    diag_opts: &DiagOptions,
    stderr: &SharedWriter,
) -> Result<Option<ModuleHeaderGroups<'a>>, ()> {
    use args::ModuleHeaderJob as J;
    if args.module_header.is_none()
        || args.deps.only.is_some()
        || !matches!(args.action, Action::Precompile | Action::SyntaxOnly)
    {
        return Ok(None);
    }
    let sm = SourceManager::new();
    let e = make_engine(
        &sm,
        &codegen_cmd::driver_diag_options(diag_opts),
        stderr.clone(),
        Some(&args.program),
    );
    let jobs: Vec<(J, &args::Input)> =
        inputs.iter().map(|&i| (args.module_header_job(i), i)).collect();
    let outputs = jobs.iter().filter(|(j, _)| !matches!(j, J::Unused(_))).count();
    if outputs > 1 && args.output.is_some() {
        Diag::new(DiagId::drv_out_file_multiple, Span::INVALID).emit(&e);
        e.flush();
        return Err(());
    }
    let mut groups: ModuleHeaderGroups<'a> = Vec::new();
    let mut last: Option<bool> = None;
    for (job, input) in jobs {
        let pp = match job {
            J::Unused(kind) => {
                if !args.quiet_unused_arguments && !args.no_unused.quiet(&input.path) {
                    let d = if kind == "linker" {
                        Diag::new(DiagId::drv_linker_input_unused, Span::INVALID).arg(&input.path)
                    } else {
                        Diag::new(DiagId::drv_input_unused, Span::INVALID)
                            .arg(&input.path)
                            .arg(kind)
                    };
                    d.emit(&e);
                }
                continue;
            }
            J::Build => false,
            J::Preprocess => true,
        };
        if last == Some(pp)
            && let Some((_, g)) = groups.last_mut()
        {
            g.push(input);
            continue;
        }
        let a = pp.then(|| {
            let mut a = args.clone();
            a.action = Action::Preprocess;
            a
        });
        groups.push((a, vec![input]));
        last = Some(pp);
    }
    e.flush();
    Ok(Some(groups))
}

/// The jobs that preprocess, of which clang's driver probes the first
/// `-include <h>` for a PCH (WP-1037): not `.i`/`.ii`, objects, module
/// files.
pub(crate) fn probe_jobs(args: &Args, inputs: &[&args::Input]) -> usize {
    inputs
        .iter()
        .filter(|i| codegen_cmd::is_source(i) || args.is_header_input(i))
        .filter(|i| {
            i.lang.is_some()
                || !matches!(
                    std::path::Path::new(&i.path).extension().and_then(|e| e.to_str()),
                    Some("i" | "ii")
                )
        })
        .count()
}

/// What a library entry ([`front_end`], [`session`]) changes in the
/// stages it shares with [`run_as`] ([`input_stage`], [`jobs_stage`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct EntryRules {
    /// Whether clang's PCH probe of the first `-include` runs.
    pub(crate) pch_probe: bool,
}

/// The end of the driver's checks (`run_as`, shared with the library
/// entries): the inputs and the action, then `refuse` (the entry's own
/// refusals, reported to `drv`), then the driver's warnings. `inputs`
/// are those that exist. `false` once an error was reported.
pub(crate) fn input_stage(
    args: &Args,
    tc: &Toolchain,
    inputs: &[&args::Input],
    diag_opts: &DiagOptions,
    drv: DiagEngine<'_>,
    engines: &dyn Engines,
    refuse: &dyn Fn(&DiagEngine<'_>),
) -> bool {
    input_checks(args, tc, inputs, &drv);
    refuse(&drv);
    drv.flush();
    let failed = drv.error_count() > 0;
    engines.done(&drv);
    drop(drv);
    if failed {
        // WP-1419: clang's compile jobs warn about an unused x86-64
        // `-mlarge-data-threshold=` after a driver error too (an
        // unsupported `-mcmodel=`).
        if args.codegen.large_data_threshold_ignored(!tc.target.is_aarch64()) {
            let sm = SourceManager::new();
            let e = engines.make(
                &sm,
                &codegen_cmd::driver_diag_options(diag_opts),
                Some(&args.program),
            );
            large_data_threshold_warnings(inputs, &e);
            e.flush();
            engines.done(&e);
        }
        return false;
    }
    !driver_warnings(args, tc, inputs, diag_opts, engines)
}

/// The steps of [`run_jobs`] before its jobs, shared with the library
/// entries (`entry`): clang's PCH probe, the `-include-pch` consumer and
/// the host-call artifact check. The arguments the jobs run under when
/// they change (`Ok(None)`: `args`); `Err` once an error was reported.
/// The consumer's job reports go to `stderr`. A library entry refuses an `-include-pch`, written or made by the
/// probe, with `drv_front_end_unsupported` (before the consumer, so its
/// reports never reach `stderr`).
pub(crate) fn jobs_stage(
    args: &Args,
    tc: &Toolchain,
    inputs: &[&args::Input],
    diag_opts: &DiagOptions,
    engines: &dyn Engines,
    stderr: &SharedWriter,
    entry: Option<EntryRules>,
) -> Result<Option<Args>, ()> {
    // WP-1037: clang's driver turns the first `-include <h>` into
    // `-include-pch <h>.pch` (or `.gch`) when there is one; it probes once
    // per job that preprocesses (not for `.i`/`.ii`, objects, module files).
    let jobs = if entry.is_some_and(|e| !e.pch_probe) { 0 } else { probe_jobs(args, inputs) };
    let probed = pch::probe(args, jobs, diag_opts, engines)?;
    let args1: &Args = probed.as_ref().unwrap_or(args);
    let report = |id: DiagId, what: &str| {
        let sm = SourceManager::new();
        let e =
            engines.make(&sm, &codegen_cmd::driver_diag_options(diag_opts), Some(&args.program));
        Diag::new(id, Span::INVALID).arg(what).emit(&e);
        e.flush();
        engines.done(&e);
    };
    if entry.is_some() && args1.pch.include.is_some() {
        report(DiagId::drv_front_end_unsupported, "-include-pch");
        return Err(());
    }
    // `-include-pch` (spec/driver.md "Precompiled headers", WP-1023): the
    // checked PCH replays as `-include`s.
    if entry.is_none() {
        pch_snapshot::phase("driver checks");
    }
    let consumed = pch::consumer(args1, tc, inputs, diag_opts, stderr)?;
    if entry.is_none() {
        pch_snapshot::phase("pch record and snapshot validation");
    }
    let args2: &Args = consumed.as_ref().unwrap_or(args1);
    if args2.host_call_test_handler
        && let Some(what) = host_test::artifact(args2, inputs)
    {
        // spec/host-calls.md §6: what a host call produced belongs to
        // this compilation.
        report(DiagId::drv_host_calls_artifact, what);
        return Err(());
    }
    Ok(consumed.or(probed))
}

/// The language standard of `input`'s job under `args`, or `None` once
/// its error is reported (an engine of its own, as each job's).
pub(crate) fn job_std(
    args: &Args,
    input: &args::Input,
    diag_opts: &DiagOptions,
    engines: &dyn Engines,
) -> Option<LangStd> {
    match input_std(args, args.input_lang(input)) {
        Ok(s) => Some(s),
        Err(d) => {
            let sm = SourceManager::new();
            let e = engines.make(&sm, diag_opts, None);
            (*d).emit(&e);
            e.flush();
            engines.done(&e);
            None
        }
    }
}

/// The arguments of a `-fsyntax-only` / `--precompile` job on a header
/// unit `input`: a header unit's job knows its lookup (spec/modules.md
/// §11.6). `None` for any other input.
pub(crate) fn header_unit_args(args: &Args, input: &args::Input) -> Option<Args> {
    args.header_unit_of(input).map(|k| {
        let mut a = args.clone();
        a.header_unit_main = Some(k);
        a
    })
}

/// The jobs of `inputs` under `args` (the action's in-process steps, or
/// the code generation of `codegen_cmd`); returns the exit status.
#[allow(clippy::too_many_lines, reason = "the driver's phases in order, one dispatch per action")]
fn run_jobs(
    args: &Args,
    tc: &Toolchain,
    inputs: Vec<&args::Input>,
    diag_opts: &DiagOptions,
    io: &mut Io,
) -> i32 {
    let Ok(job_args) = jobs_stage(args, tc, &inputs, diag_opts, &io.stderr, &io.stderr, None)
    else {
        return 1;
    };
    let args: &Args = job_args.as_ref().unwrap_or(args);

    if args.action == Action::Precompile && inputs.len() > 1 && args.output.is_some() {
        let sm = SourceManager::new();
        let e = make_engine(
            &sm,
            &codegen_cmd::driver_diag_options(diag_opts),
            io.stderr.clone(),
            Some(&args.program),
        );
        Diag::new(DiagId::drv_out_file_multiple, Span::INVALID).emit(&e);
        e.flush();
        return 1;
    }
    // spec/modules.md §11.6: a header-unit `-x` input is built as a
    // header unit (its module file `<stem>.pcm`); the other inputs go on.
    let (units, inputs): (Vec<&args::Input>, Vec<&args::Input>) =
        inputs.into_iter().partition(|i| {
            matches!(args.action, Action::Compile | Action::Link)
                && args.deps.only.is_none()
                && args.header_unit_of(i).is_some()
        });
    if !units.is_empty() {
        // clang writes one output to `-o`: a lone header unit's module
        // file goes there, and `-o` with more outputs is an error
        // (WP-1801).
        if args.output.is_some() && units.len() + inputs.len() > 1 {
            let sm = SourceManager::new();
            let e = make_engine(
                &sm,
                &codegen_cmd::driver_diag_options(diag_opts),
                io.stderr.clone(),
                Some(&args.program),
            );
            Diag::new(DiagId::drv_out_file_multiple, Span::INVALID).emit(&e);
            e.flush();
            return 1;
        }
        let errors = build_header_units(args, tc, &units, diag_opts, io);
        if errors > 0 || inputs.is_empty() {
            return i32::from(errors > 0);
        }
    }
    // Headers (and every input with `-emit-pch`) are precompiled; the
    // other inputs go on (WP-1023).
    let all_inputs = inputs.len();
    let (producers, inputs): (Vec<&args::Input>, Vec<&args::Input>) =
        inputs.into_iter().partition(|i| pch::is_producer(args, i));
    if !producers.is_empty() {
        let errors = pch::produce(args, tc, &producers, all_inputs, diag_opts, io);
        if errors > 0 || inputs.is_empty() {
            return i32::from(errors > 0);
        }
    }
    let codegen = matches!(args.action, Action::Compile | Action::Link) && args.deps.only.is_none();
    if args.print_commands && !codegen && args.action != Action::Precompile {
        // WP-1745: `-###` with `-E`, `-M` or `-fsyntax-only`: the version
        // block, then the in-process step of each input (spec/driver.md
        // "`-###`"); nothing runs.
        print_version(&mut io.stderr, tc, args, false);
        let mut err = io.stderr.clone();
        for input in inputs.iter().filter(|i| i.asm != Some(args::AsmKind::Plain)) {
            let line = if args.action == Action::SyntaxOnly && input.asm.is_none() {
                format!(" (in-process) frontend \"{}\" -fsyntax-only\n", input.path)
            } else {
                let to = args.deps.file.as_deref().filter(|_| args.deps.only.is_some());
                let to = to.or(args.output.as_deref()).unwrap_or("-");
                format!(" (in-process) preprocessor \"{}\" -> \"{to}\"\n", input.path)
            };
            let _ = err.write_all(line.as_bytes());
        }
        let _ = err.flush();
        return 0;
    }
    let stdin_text = inputs.iter().any(|i| i.path == "-").then(|| read_stdin(&mut io.stdin));
    if codegen {
        return codegen_cmd::compile(args, tc, &inputs, stdin_text.as_deref(), diag_opts, io);
    }

    let to_output = output_input::writes_output(args, &inputs);
    let mut output = String::new();
    let mut errors = 0u32;
    // An error that keeps no other output from being written.
    let mut refused_trace = false;
    let mut side_deps: Vec<(String, String)> = Vec::new();
    let stats_log = matches!(args.action, Action::SyntaxOnly | Action::Precompile)
        .then(|| stats::log_path(&args.env))
        .flatten();
    if args.deps.cdb_fragment.is_some() {
        // `-E`/`-M` write to `-o` or standard output; `-fsyntax-only`
        // has no output.
        let out = (args.action != Action::SyntaxOnly)
            .then(|| args.output.clone().unwrap_or_else(|| "-".to_owned()));
        let jobs: Vec<_> =
            inputs.iter().map(|&input| cdb::CdbJob { input, output: out.clone() }).collect();
        let sm = SourceManager::new();
        let e = make_engine(&sm, diag_opts, io.stderr.clone(), Some(&args.program));
        let written = cdb::write(args, tc, &jobs, &e);
        e.flush();
        // As clang, no job runs without it.
        if !written {
            return 1;
        }
    }
    for input in inputs {
        // spec/driver.md "Assembler inputs": `-E`, `-M` and
        // `-fsyntax-only` stop before a plain `.s` is assembled.
        if input.asm == Some(args::AsmKind::Plain) {
            if !args.quiet_unused_arguments && !args.no_unused.quiet(&input.path) {
                let sm = SourceManager::new();
                let e = make_engine(
                    &sm,
                    &codegen_cmd::driver_diag_options(diag_opts),
                    io.stderr.clone(),
                    Some(&args.program),
                );
                Diag::new(DiagId::drv_input_unused, Span::INVALID)
                    .arg(&input.path)
                    .arg(args::AsmKind::Plain.type_name())
                    .emit(&e);
                e.flush();
            }
            continue;
        }
        // spec/modules.md §11.6: a module file is already preprocessed;
        // `-E` and `-M` leave it alone, with clang's warning.
        if !matches!(args.action, Action::SyntaxOnly | Action::Precompile)
            && input.path != "-"
            && is_module_file_input(args, input)
        {
            if !args.quiet_unused_arguments && !args.no_unused.quiet(&input.path) {
                let sm = SourceManager::new();
                let e = make_engine(
                    &sm,
                    &codegen_cmd::driver_diag_options(diag_opts),
                    io.stderr.clone(),
                    Some(&args.program),
                );
                Diag::new(DiagId::drv_preprocessed_input_unused, Span::INVALID)
                    .arg(&input.path)
                    .emit(&e);
                e.flush();
            }
            continue;
        }
        let Some(std) = job_std(args, input, diag_opts, &io.stderr) else {
            errors += 1;
            continue;
        };
        // A `.S` under `-fsyntax-only` is only preprocessed, and the text
        // written (to `-o`, else standard output), as clang's phases stop
        // there for assembler-with-cpp.
        if matches!(args.action, Action::SyntaxOnly | Action::Precompile) && input.asm.is_none() {
            let stdin = if input.path == "-" { stdin_text.clone() } else { None };
            // spec/driver.md "Time trace": `--precompile` traces its job
            // (`Frontend`, then the module file's `WriteAST`), named
            // after the module file.
            let trace = time_trace::settings(args).ok().flatten().map(|s| {
                let out = pp_cmd::precompile_output(args, &input.path);
                time_trace::InputTrace::start(s, time_trace::path(args, None, &input.path, &out))
            });
            // spec/driver.md "Compile statistics log": the job's record.
            let stats = stats_log.as_ref().map(|_| stats::Job::start(Some(&input.path)));
            let unit_args = header_unit_args(args, input);
            let r = {
                let _frontend = kiln_source::trace::Phase::new("Frontend");
                let a = unit_args.as_ref().unwrap_or(args);
                syntax_only(a, tc, std, &input.path, stdin, diag_opts, io)
            };
            if let (Some(mut j), Some(log)) = (stats, &stats_log) {
                j.failed = r.errors > 0;
                j.finish(args, log);
            }
            if let Some(mut t) = trace {
                t.failed = r.errors > 0;
                refused_trace |= t.finish_or_report(args, diag_opts, &io.stderr);
            }
            errors += r.errors;
            output.push_str(&r.output);
            if let Some(list) = r.dep_list
                && !deps::write_side_file(args, &input.path, &list.borrow(), diag_opts, io)
            {
                errors += 1;
            }
            continue;
        }
        let job = Job {
            args,
            toolchain: tc,
            std,
            path: &input.path,
            stdin_text: if input.path == "-" { stdin_text.clone() } else { None },
            diag_opts,
            stderr: io.stderr.clone(),
            asm: input.asm == Some(args::AsmKind::Cpp),
        };
        // spec/driver.md "Time trace": `-E` / `-M` trace the
        // preprocessor job alone (`ExecuteCompiler`), as clang.
        let trace = time_trace::settings(args).ok().flatten().map(|s| {
            let out = args.output.as_deref().unwrap_or("-");
            let mut t =
                time_trace::InputTrace::start(s, time_trace::path(args, None, &input.path, out));
            t.no_sources = true;
            t
        });
        let r = job.run();
        errors += r.errors;
        if let Some(mut t) = trace {
            t.failed = r.errors > 0;
            refused_trace |= t.finish_or_report(args, diag_opts, &io.stderr);
        }
        output.push_str(&r.output);
        if let Some(files) = r.deps {
            let text = deps::deps_text(args, &input.path, &files);
            match deps::dep_destination(args, &input.path) {
                deps::DepDest::Main => output.push_str(&text),
                deps::DepDest::File(f) => side_deps.push((f, text)),
            }
        }
    }

    write_results(args, diag_opts, io, &output, errors, side_deps, to_output)
        .max(i32::from(refused_trace))
}

/// A module file input (spec/modules.md §11.6): a `.pcm` with no `-x`
/// (clang's input type), or a file starting with kiln's module-file magic
/// (what the job's `load_main` reads as one).
fn is_module_file_input(args: &Args, input: &args::Input) -> bool {
    let path = std::path::Path::new(&input.path);
    (input.lang.is_none() && input.asm.is_none() && path.extension().is_some_and(|e| e == "pcm"))
        || kiln_pp::bmi::sniff(&args.fs_path(&input.path)) == kiln_pp::bmi::Sniffed::Kiln
}

pub(crate) fn report_output_error(opts: &DiagOptions, stderr: &SharedWriter, path: &str, e: &str) {
    let sm = SourceManager::new();
    let engine = make_engine(&sm, opts, stderr.clone(), None);
    Diag::new(DiagId::drv_cannot_open_output, Span::INVALID).arg(path).arg(e).emit(&engine);
    engine.flush();
}
