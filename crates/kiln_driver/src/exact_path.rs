//! Exact-path front-end re-run on an edited program `P'` (spec/driver.md
//! "Exact-path edited re-run", spec/ast.md §4.3.2–§4.3.3, WP-3994).
//!
//! When a view lookup refuses a query, a tooling client applies the text edit
//! for real through Kiln's source [`Overlay`], re-runs Kiln's front end on
//! `P'` under the exact same TU configuration, verifies configuration
//! equivalence against `P`, constructs a total 1-to-1 old-to-new declaration
//! map ([`DeclMap`]) from `P` to `P'`, and runs Kiln's unified plain
//! namespace-qualified lookup on `P'` returning `P'` `DeclId`s annotated with
//! their `P` pre-images.
//!
//! Parallel-safe, deterministic, and bounded: zero global mutable state; every
//! `P'` AST, source manager, preprocessor, and evaluator is dropped when
//! [`run_exact_path`] returns, and [`DeclMap`] is reclaimed when dropped.
#![warn(missing_docs)]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::DeclKind;
pub use kiln_ast::exact_map::{
    AnswerLog, DeclAnswers, DeclMap, EditValidationError, FileEdit, FileIdentity, FloorViolation,
    MappedNsLookupEntry, MappedNsLookupResult, MovedDecl, NsLookupEntry, NsLookupKind,
    NsLookupResult, ReferentReadKind, TextReplacement, UnmappedReason, UnmappedReferent,
};
use kiln_ast::exact_map::{
    ResolvedFileEdit, ResolvedMove, build_file_id_map, file_identity_in_sm, file_identity_of_path,
    is_before_in_tu, validate_and_apply_replacements, validate_paste_floor_in_p,
    validate_paste_floor_in_p_prime,
};
use kiln_ast::ids::{AttrId, DeclId, RawId as _, StringLitId};
use kiln_ast::names::DeclName;
use kiln_diag::DiagId;
use kiln_lex::{Interner, LexOptions, Lexer, TokKind};
use kiln_parse::ParseOptions;
use kiln_pp::{
    CoordinateBuiltinKind, LookupLog, MacroDefDigest, ObservedBuiltinMacroKind,
    ObservedDirectiveKind,
};
pub use kiln_sema::AmbientField;
use kiln_sema::target::Target;
use kiln_sema::{AmbientLog, ModulePhase, OrderedPragmaEvent, PosChannel};
use kiln_source::symbol::Symbol;
use kiln_source::{DirCache, FileId, Loc, Overlay, Resolved, SourceManager, SourcePathStyle};

use crate::args::DriverMode;
use crate::constexpr_opts::ConstexprOpts;
use crate::front_end::{
    ConsultedKind, Content, FrontEnd, FrontEndError, FrontEndOptions, FrontEndReport, entry_args,
    run_front_end_with_fixed_clock,
};
use crate::toolchain::{LangStd, StdLib};

/// Environment variables captured in [`ExactPathConfig`] to enforce complete
/// TU configuration equivalence: C/C++ include-path / SDK variables plus every
/// environment variable read by the driver during preprocessing, toolchain
/// discovery, and parsing.
const CONFIG_ENV_VARS: &[&str] = &[
    "CPATH",
    "C_INCLUDE_PATH",
    "CPLUS_INCLUDE_PATH",
    "OBJC_INCLUDE_PATH",
    "OBJCPLUS_INCLUDE_PATH",
    "SDKROOT",
    "KILN_RESOURCE_DIR",
    "KILN_REPRODUCIBLE_TIME",
    "SOURCE_DATE_EPOCH",
    "TZ",
    "XDG_CACHE_HOME",
    "HOME",
    "KILN_LLVM_DIR",
    "PATH",
];

/// Thread-safe snapshot of the complete translation-unit configuration of `P`,
/// extracted from a parsed [`FrontEnd`] via [`ExactPathConfig::from_front_end`]
/// and verified unconditionally by [`run_exact_path`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExactPathConfig {
    driver_mode: DriverMode,
    expanded_argv: Vec<String>,
    work_dir: PathBuf,
    search_identity: String,
    embed_dirs: Vec<String>,
    sysroot: Option<PathBuf>,
    isysroot: Option<PathBuf>,
    resource_dir: Option<PathBuf>,
    gcc_toolchain: Option<PathBuf>,
    gcc_install_dir: Option<PathBuf>,
    stdlib: Option<StdLib>,
    module_files: Vec<(String, PathBuf)>,
    nameless_module_files: Vec<PathBuf>,
    prebuilt_module_paths: Vec<PathBuf>,
    modules_cache_path: Option<PathBuf>,
    module_cache: Option<bool>,
    env_vars: BTreeMap<&'static str, Option<OsString>>,
    lang: LangStd,
    target: Target,
    parse: SemanticParseOptions,
    trigraphs: Option<bool>,
    dollars: Option<bool>,
    reproducible_time: bool,
    macro_prefix_map: Vec<(String, String)>,
    source_path_style: SourcePathStyle,
    constexpr: ConstexprOpts,
    /// D1: complete lookup log recorded during `P` (`FrontEndOptions::record_lookups = true`).
    /// `None` if `P` was run without lookup recording (refused with
    /// [`ExactPathError::LookupLogDisabled`]).
    lookup_log: Option<LookupLog>,
    /// D2: non-synthetic source files loaded during `P`, keyed by physical /
    /// overlay [`FileIdentity`] (NEVER by lexically collapsed path) -> display
    /// path and content digest captured when `P` finished.
    loaded_files: BTreeMap<FileIdentity, (PathBuf, Content)>,
    /// D2 symlink-switch guard: every raw resolved path loaded during `P`
    /// (without collapsing `..`) mapped to its load-time [`FileIdentity`].
    loaded_path_identities: BTreeMap<PathBuf, FileIdentity>,
    /// D3: consulted resources (`#embed`, `__has_embed`, non-entered
    /// `__has_include` probes) observed during `P`, keyed by physical /
    /// overlay [`FileIdentity`] (NEVER by lexically collapsed path).
    consulted_resources: ConsultedMap,
    /// D3 symlink-switch guard: every raw resolved consulted path mapped to
    /// its [`FileIdentity`].
    consulted_path_identities: BTreeMap<PathBuf, FileIdentity>,
    /// D4: load-time `(size, fnv1a_128)` digests of every module file (`.pcm`)
    /// actually loaded during `P`, keyed by physical [`FileIdentity`] (zero
    /// second disk read / zero TOCTOU window).
    loaded_bmis: BTreeMap<FileIdentity, (PathBuf, u64, u128)>,
    /// D4 symlink-switch guard: raw resolved `.pcm` paths mapped to their
    /// [`FileIdentity`].
    loaded_bmi_path_identities: BTreeMap<PathBuf, FileIdentity>,
    /// D5: `(__DATE__, __TIME__)` spellings captured from `P` (injected into
    /// `P'` so clock ticks between `P` and `P'` never cause drift).
    fixed_date_time: (String, String),
    /// D5: files in which `__TIMESTAMP__` was expanded during `P`, keyed by
    /// physical [`FileIdentity`] -> `(display_path, sorted unquoted spellings)`.
    timestamp_expansions: BTreeMap<FileIdentity, (PathBuf, Vec<String>)>,
    /// D6: preprocessor-observed `#` directives (active + skipped groups) and
    /// `_Pragma(...)` operators in execution order during `P`, with physical
    /// [`FileIdentity`], file-local byte span, kind, active/taken state, and
    /// 128-bit payload digest.
    observed_directives: Vec<ObservedDirectiveEntry>,
    /// Declaration-entry/exit ambient-state log recorded during `P` (Rule
    /// A-sample), compared at every entry of every [`MovedDecl`] (Rule A-equal)
    /// and checked for ambient mutations by moved declarations (Rule A-inert).
    ambient_log: AmbientLog,
    /// `ORDERED` pragmas (`#pragma weak`, `#pragma redefine_extname`, and
    /// `#pragma unused` with any non-local target) recorded in TU order during
    /// `P`.
    ordered_pragmas: Vec<OrderedPragmaEvent>,
    /// Macro definition/undefinition events recorded during `P`, grouped by
    /// macro name in execution order.
    macro_events: BTreeMap<String, Vec<CompactMacroEvent>>,
    /// Direct and transitive macro mentions/expansions recorded during `P`,
    /// grouped by physical [`FileIdentity`] as sorted deduplicated
    /// `(offset, name_idx)` pairs into `macro_use_names`.
    macro_uses: BTreeMap<FileIdentity, Vec<(u32, u32)>>,
    /// Interned macro name table for `macro_uses`.
    macro_use_names: Vec<String>,
    /// `__COUNTER__` expansions recorded in execution order during `P`.
    counter_uses: Vec<PortableCounterUse>,
    /// Preprocessor coordinate builtin expansions (`__LINE__`, `__FILE__`,
    /// `__FILE_NAME__`, `__BASE_FILE__`, `__INCLUDE_LEVEL__`) recorded during
    /// `P` with their exact expanded-spelling digests (Rule C-pp).
    pp_coord_uses: Vec<PortableCoordUse>,
    /// Semantic coordinate reads (`__builtin_LINE`/`COLUMN`/`FILE`/`FILE_NAME`,
    /// `std::source_location`, contracts, `std::meta::source_location_of`,
    /// `[[gnu::annotate]]`) recorded during `P` (Rule C-sema).
    sema_pos_reads: Vec<PortablePosRead>,
    /// Per-declaration semantic answer log recorded on `P` (`R-value`,
    /// `R-layout`, `R-sat`) for `DeclMap` `R-equal` comparison (WP-3994 r7).
    answers: AnswerLog,
    /// Ordered `#pragma clang diagnostic` / `#pragma GCC diagnostic` state
    /// transition points recorded during `P` (Rule S-state).
    diag_pragma_points: Vec<(Loc, u128)>,
    /// Error count emitted while parsing `P`.
    p_error_count: u32,
    /// Multiset of `(DiagId, message)` error diagnostics emitted while parsing
    /// `P` (empty on clean compiles). Any difference from `P'` in either
    /// direction refuses with [`ExactPathError::InvalidMove`].
    p_error_diags: BTreeMap<(Option<DiagId>, String), u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CompactMacroEvent {
    loc: Loc,
    def: Option<MacroDefDigest>,
    def_file: Option<PathBuf>,
    def_offset: Option<u32>,
}

impl CompactMacroEvent {
    fn to_binding_state(&self) -> MacroBindingState {
        match self.def {
            None => MacroBindingState::Undefined,
            Some(d) => MacroBindingState::Defined {
                is_function_like: d.is_function_like,
                digest: d.digest,
                def_file: self.def_file.clone(),
                def_offset: self.def_offset,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PortableCounterUse {
    exp_loc: Loc,
    file: FileIdentity,
    display_path: PathBuf,
    offset: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PortableCoordUse {
    exp_loc: Loc,
    file: FileIdentity,
    display_path: PathBuf,
    offset: u32,
    kind: CoordinateBuiltinKind,
    value_digest: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PortablePosRead {
    exp_loc: Loc,
    file: FileIdentity,
    display_path: PathBuf,
    offset: u32,
    channel: PosChannel,
    presumed_file: String,
    presumed_line: u32,
    presumed_col: u32,
}

/// One preprocessor-observed `#` directive (active or inside a skipped
/// conditional group) or `_Pragma(...)` operator portable across `P` and `P'`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ObservedDirectiveEntry {
    file: FileIdentity,
    start: u32,
    end: u32,
    kind: ObservedDirectiveKind,
    active: bool,
    taken: bool,
    digest: u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "mirrors ParseOptions semantic flags")]
struct SemanticParseOptions {
    std: kiln_lex::Std,
    c: Option<kiln_lex::CStd>,
    exceptions: bool,
    rtti: bool,
    access_control: bool,
    gnu: bool,
    gnu89_inline: bool,
    inst_limits: kiln_sema::templ::stack::InstLimits,
    reflection: bool,
    coro_aligned_allocation: bool,
    lax_vector_conversions: kiln_sema::LaxVectorConversions,
    clang_compat: u32,
    cf_protection_branch: bool,
    gnu_lib_builtins: bool,
    no_builtin: bool,
    no_builtin_fns: Vec<String>,
    freestanding: bool,
    sized_deallocation: bool,
    aligned_allocation: bool,
    short_enums: bool,
    char8: Option<bool>,
    fp: kiln_ast::fp::FpOptions,
    fp_eval_on_command_line: bool,
    complex_promoted: bool,
    sve: bool,
    sve_vector_bits: Option<u32>,
    target_features: Vec<String>,
    x86_features: Vec<String>,
    permissive: bool,
    range_for_ext_temps: Option<bool>,
    contract_semantic: kiln_ast::stmt::ContractSemantic,
    contract_checks: kiln_ast::stmt::ContractChecks,
    contracts: Option<bool>,
    header_unit: bool,
}

impl SemanticParseOptions {
    fn from_parse_options(o: &ParseOptions) -> Self {
        Self {
            std: o.std,
            c: o.c,
            exceptions: o.exceptions,
            rtti: o.rtti,
            access_control: o.access_control,
            gnu: o.gnu,
            gnu89_inline: o.gnu89_inline,
            inst_limits: o.inst_limits,
            reflection: o.reflection,
            coro_aligned_allocation: o.coro_aligned_allocation,
            lax_vector_conversions: o.lax_vector_conversions,
            clang_compat: o.clang_compat,
            cf_protection_branch: o.cf_protection_branch,
            gnu_lib_builtins: o.gnu_lib_builtins,
            no_builtin: o.no_builtin,
            no_builtin_fns: o.no_builtin_fns.clone(),
            freestanding: o.freestanding,
            sized_deallocation: o.sized_deallocation,
            aligned_allocation: o.aligned_allocation,
            short_enums: o.short_enums,
            char8: o.char8,
            fp: o.fp,
            fp_eval_on_command_line: o.fp_eval_on_command_line,
            complex_promoted: o.complex_promoted,
            sve: o.sve,
            sve_vector_bits: o.sve_vector_bits,
            target_features: o.target_features.clone(),
            x86_features: o.x86_features.clone(),
            permissive: o.permissive,
            range_for_ext_temps: o.range_for_ext_temps,
            contract_semantic: o.contract_semantic,
            contract_checks: o.contract_checks,
            contracts: o.contracts,
            header_unit: o.header_unit,
        }
    }
}

impl ExactPathConfig {
    /// Captures the complete translation-unit configuration of a parsed
    /// front-end unit `fe` (`Send + Sync`, shareable across threads): expanded
    /// `argv`, driver mode, working directory, resolved header-search list,
    /// sysroot/toolchain paths, `-fmodule-file` map, environment variables,
    /// language standard, target, semantic parser options, and preprocessor
    /// options.
    pub fn from_front_end(fe: &FrontEnd<'_, '_>) -> Self {
        let a = fe.args;
        let resolve = |p: &str| a.fs_path(p).into_owned();
        let env_vars = CONFIG_ENV_VARS.iter().map(|&name| (name, a.env.var_os(name))).collect();
        let (loaded_files, loaded_path_identities) = collect_loaded_files(fe.sm, &a.work_dir);
        let (consulted_resources, consulted_path_identities) = collect_consulted_resources(fe);
        let (loaded_bmis, loaded_bmi_path_identities) = collect_loaded_bmis(fe);
        let macro_events = collect_macro_events(fe);
        let (macro_uses, macro_use_names) = collect_macro_uses(fe);
        let (counter_uses, pp_coord_uses) = collect_builtin_macro_uses(fe);
        let sema_pos_reads = collect_sema_pos_reads(fe);
        let answers = fe.answers.clone();
        let diag_pragma_points = fe.diags.pragma_state_digest_points();
        Self {
            driver_mode: a.mode,
            expanded_argv: a.argv.clone(),
            work_dir: a.work_dir.current().unwrap_or_default(),
            search_identity: fe.search_identity.to_owned(),
            embed_dirs: a.embed_dirs.clone(),
            sysroot: a.sysroot.as_deref().map(resolve),
            isysroot: a.isysroot.as_deref().map(resolve),
            resource_dir: a.resource_dir.as_deref().map(resolve),
            gcc_toolchain: a.gcc_toolchain.as_deref().map(resolve),
            gcc_install_dir: a.gcc_install_dir.as_deref().map(resolve),
            stdlib: a.stdlib,
            module_files: a.module_files.iter().map(|(n, p)| (n.clone(), resolve(p))).collect(),
            nameless_module_files: a.nameless_module_files.iter().map(|p| resolve(p)).collect(),
            prebuilt_module_paths: a.prebuilt_module_paths.iter().map(|p| resolve(p)).collect(),
            modules_cache_path: a.modules_cache_path.as_deref().map(resolve),
            module_cache: a.module_cache,
            env_vars,
            lang: *fe.lang,
            target: fe.target.clone(),
            parse: SemanticParseOptions::from_parse_options(fe.parse_options),
            trigraphs: a.trigraphs,
            dollars: a.dollars,
            reproducible_time: a.reproducible_time,
            macro_prefix_map: a.macro_prefix_map.clone(),
            source_path_style: a.source_path_style,
            constexpr: a.constexpr.clone(),
            lookup_log: fe.lookups.cloned(),
            loaded_files,
            loaded_path_identities,
            consulted_resources,
            consulted_path_identities,
            loaded_bmis,
            loaded_bmi_path_identities,
            fixed_date_time: fe.pp.date_time().cloned().unwrap_or_else(current_utc_date_time),
            timestamp_expansions: collect_timestamp_expansions(fe),
            observed_directives: collect_observed_directives(fe),
            ambient_log: fe.ambient_log.clone(),
            ordered_pragmas: fe.ordered_pragmas.to_vec(),
            macro_events,
            macro_uses,
            macro_use_names,
            counter_uses,
            pp_coord_uses,
            sema_pos_reads,
            answers,
            diag_pragma_points,
            p_error_count: fe.diags.error_count(),
            p_error_diags: collect_error_multiset(fe.error_diags),
        }
    }

    /// Whether this configuration captured a [`LookupLog`] from `P`
    /// (`FrontEndOptions::record_lookups = true`).
    #[must_use]
    pub fn has_lookup_log(&self) -> bool {
        self.lookup_log.is_some()
    }

    /// Test helper: overrides the captured `(__DATE__, __TIME__)` pair to
    /// verify D5 clock injection into `P'` without sleeping across wall-clock
    /// boundaries.
    #[doc(hidden)]
    pub fn override_date_time_for_test(
        &mut self,
        date: impl Into<String>,
        time: impl Into<String>,
    ) {
        self.fixed_date_time = (date.into(), time.into());
    }
}

fn current_utc_date_time() -> (String, String) {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let (date, time, _) = crate::time::spellings(secs);
    (date, time)
}

type LoadedFilesMap = BTreeMap<FileIdentity, (PathBuf, Content)>;
type ConsultedMap = BTreeMap<FileIdentity, (PathBuf, BTreeSet<(ConsultedKind, Option<Content>)>)>;
type LoadedBmisMap = BTreeMap<FileIdentity, (PathBuf, u64, u128)>;
type PathIdentityMap = BTreeMap<PathBuf, FileIdentity>;

/// Resolves `raw_path` (against `work_dir` WITHOUT collapsing `..` across
/// symlinks) to `(abs_raw_path, FileIdentity)`, consulting `sm`'s load-time
/// keys first, then `overlay` if present, then OS `stat`.
fn resolve_path_identity(
    sm: &SourceManager,
    work_dir: &kiln_source::WorkDir,
    overlay: Option<&Overlay>,
    raw_path: &Path,
) -> (PathBuf, FileIdentity) {
    let abs = work_dir.absolute(raw_path).unwrap_or_else(|_| raw_path.to_path_buf());
    if let Some(fid) = sm.loaded_file(&abs)
        && let Some(ident) = file_identity_in_sm(sm, fid)
    {
        return (abs, ident);
    }
    if let Some(ov) = overlay
        && !ov.is_empty()
    {
        let mut cache = DirCache::default();
        match ov.resolve(&abs, &mut cache) {
            Resolved::Created { key, .. } => {
                return (abs, FileIdentity::Virtual(format!("overlay:{}", key.identity())));
            }
            Resolved::Disk { meta, redirected, .. } => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    let _ = redirected;
                    return (abs, FileIdentity::Disk(meta.dev(), meta.ino()));
                }
                #[cfg(not(unix))]
                {
                    let _ = meta;
                    let p = redirected.as_deref().unwrap_or(&abs);
                    return (abs, file_identity_of_path(p));
                }
            }
            _ => {}
        }
    }
    let ident = file_identity_of_path(&abs);
    (abs, ident)
}

fn raw_loaded_abs_path(
    sm: &SourceManager,
    work_dir: &kiln_source::WorkDir,
    fid: FileId,
) -> Option<PathBuf> {
    if sm.is_virtual(fid) {
        return None;
    }
    sm.disk_path(fid).or_else(|| work_dir.absolute(Path::new(sm.file_name(fid))).ok())
}

fn collect_loaded_files(
    sm: &SourceManager,
    work_dir: &kiln_source::WorkDir,
) -> (LoadedFilesMap, PathIdentityMap) {
    let id_map = build_file_id_map(sm);
    let mut files = BTreeMap::new();
    let mut paths = BTreeMap::new();
    for fid in sm.file_ids() {
        if !sm.is_loaded(fid) || sm.is_virtual(fid) {
            continue;
        }
        let Some(ident) = id_map.get(&fid).cloned() else {
            continue;
        };
        let display = raw_loaded_abs_path(sm, work_dir, fid)
            .unwrap_or_else(|| PathBuf::from(sm.file_name(fid)));
        let content = Content::of(sm.text(fid).as_bytes());
        paths.insert(display.clone(), ident.clone());
        files.entry(ident).or_insert((display, content));
    }
    (files, paths)
}

fn collect_loaded_bmis(fe: &FrontEnd<'_, '_>) -> (LoadedBmisMap, PathIdentityMap) {
    let a = fe.args;
    let mut bmis = BTreeMap::new();
    let mut paths = BTreeMap::new();
    for bmi in fe.pp.loaded_bmis() {
        let abs = a.work_dir.absolute(&bmi.path).unwrap_or_else(|_| bmi.path.clone());
        let ident = file_identity_of_path(&abs);
        paths.insert(abs.clone(), ident.clone());
        bmis.insert(ident, (abs, bmi.size, bmi.digest));
    }
    (bmis, paths)
}

fn collect_consulted_resources(fe: &FrontEnd<'_, '_>) -> (ConsultedMap, PathIdentityMap) {
    let overlay = fe.sm.overlay().map(Arc::as_ref);
    let mut resources: ConsultedMap = BTreeMap::new();
    let mut paths = BTreeMap::new();
    for c in fe.consulted {
        let (abs, ident) =
            resolve_path_identity(fe.sm, &fe.args.work_dir, overlay, Path::new(&c.path));
        paths.insert(abs.clone(), ident.clone());
        let entry = resources.entry(ident).or_insert_with(|| (abs, BTreeSet::new()));
        entry.1.insert((c.kind, c.content));
    }
    (resources, paths)
}

fn collect_timestamp_expansions(
    fe: &FrontEnd<'_, '_>,
) -> BTreeMap<FileIdentity, (PathBuf, Vec<String>)> {
    let id_map = build_file_id_map(fe.sm);
    let mut out: BTreeMap<FileIdentity, (PathBuf, Vec<String>)> = BTreeMap::new();
    for (fid, spelling) in fe.pp.timestamp_expansions() {
        let Some(ident) = id_map.get(fid).cloned() else {
            continue;
        };
        let display = raw_loaded_abs_path(fe.sm, &fe.args.work_dir, *fid)
            .unwrap_or_else(|| PathBuf::from(fe.sm.file_name(*fid)));
        let entry = out.entry(ident).or_insert_with(|| (display, Vec::new()));
        if !entry.1.contains(spelling) {
            entry.1.push(spelling.clone());
            entry.1.sort();
        }
    }
    out
}

fn collect_error_multiset(
    diags: &[(Option<DiagId>, String)],
) -> BTreeMap<(Option<DiagId>, String), u32> {
    let mut out = BTreeMap::new();
    for (id, msg) in diags {
        *out.entry((*id, msg.clone())).or_insert(0) += 1;
    }
    out
}

fn collect_observed_directives(fe: &FrontEnd<'_, '_>) -> Vec<ObservedDirectiveEntry> {
    let id_map = build_file_id_map(fe.sm);
    fe.pp
        .observed_directives()
        .iter()
        .filter_map(|ev| {
            let file = id_map.get(&ev.file)?.clone();
            Some(ObservedDirectiveEntry {
                file,
                start: ev.start,
                end: ev.end,
                kind: ev.kind,
                active: ev.active,
                taken: ev.taken,
                digest: ev.digest,
            })
        })
        .collect()
}

fn collect_macro_events(fe: &FrontEnd<'_, '_>) -> BTreeMap<String, Vec<CompactMacroEvent>> {
    let mut out: BTreeMap<String, Vec<CompactMacroEvent>> = BTreeMap::new();
    for ev in fe.pp.observed_macro_events() {
        let name = fe.pp.symbol_str(ev.name).to_owned();
        let (def_file, def_offset) = match ev.def_loc {
            Some((fid, off)) => {
                let p = raw_loaded_abs_path(fe.sm, &fe.args.work_dir, fid)
                    .unwrap_or_else(|| PathBuf::from(fe.sm.file_name(fid)));
                (Some(p), Some(off))
            }
            None => (None, None),
        };
        out.entry(name).or_default().push(CompactMacroEvent {
            loc: ev.loc,
            def: ev.def,
            def_file,
            def_offset,
        });
    }
    out
}

type MacroUsesMap = BTreeMap<FileIdentity, Vec<(u32, u32)>>;

fn collect_macro_uses(fe: &FrontEnd<'_, '_>) -> (MacroUsesMap, Vec<String>) {
    let id_map = build_file_id_map(fe.sm);
    let mut name_to_idx: HashMap<Symbol, u32> = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    let mut by_file: MacroUsesMap = BTreeMap::new();
    for u in fe.pp.observed_macro_uses() {
        let Some(ident) = id_map.get(&u.file) else {
            continue;
        };
        let idx = *name_to_idx.entry(u.name).or_insert_with(|| {
            let i = u32::try_from(names.len()).unwrap_or(u32::MAX);
            names.push(fe.pp.symbol_str(u.name).to_owned());
            i
        });
        by_file.entry(ident.clone()).or_default().push((u.offset, idx));
    }
    for v in by_file.values_mut() {
        v.sort_unstable();
        v.dedup();
    }
    (by_file, names)
}

fn collect_builtin_macro_uses(
    fe: &FrontEnd<'_, '_>,
) -> (Vec<PortableCounterUse>, Vec<PortableCoordUse>) {
    let id_map = build_file_id_map(fe.sm);
    let mut counters: Vec<PortableCounterUse> = Vec::new();
    let mut coords: Vec<PortableCoordUse> = Vec::new();
    for u in fe.pp.observed_builtin_uses() {
        let Some(ident) = id_map.get(&u.file) else {
            continue;
        };
        let display_path = raw_loaded_abs_path(fe.sm, &fe.args.work_dir, u.file)
            .unwrap_or_else(|| PathBuf::from(fe.sm.file_name(u.file)));
        match u.kind {
            ObservedBuiltinMacroKind::Counter => {
                counters.push(PortableCounterUse {
                    exp_loc: u.exp_loc,
                    file: ident.clone(),
                    display_path,
                    offset: u.offset,
                });
            }
            ObservedBuiltinMacroKind::Line => {
                coords.push(PortableCoordUse {
                    exp_loc: u.exp_loc,
                    file: ident.clone(),
                    display_path,
                    offset: u.offset,
                    kind: CoordinateBuiltinKind::Line,
                    value_digest: u.value_digest,
                });
            }
            ObservedBuiltinMacroKind::File => {
                coords.push(PortableCoordUse {
                    exp_loc: u.exp_loc,
                    file: ident.clone(),
                    display_path,
                    offset: u.offset,
                    kind: CoordinateBuiltinKind::File,
                    value_digest: u.value_digest,
                });
            }
            ObservedBuiltinMacroKind::FileName => {
                coords.push(PortableCoordUse {
                    exp_loc: u.exp_loc,
                    file: ident.clone(),
                    display_path,
                    offset: u.offset,
                    kind: CoordinateBuiltinKind::FileName,
                    value_digest: u.value_digest,
                });
            }
            ObservedBuiltinMacroKind::BaseFile => {
                coords.push(PortableCoordUse {
                    exp_loc: u.exp_loc,
                    file: ident.clone(),
                    display_path,
                    offset: u.offset,
                    kind: CoordinateBuiltinKind::BaseFile,
                    value_digest: u.value_digest,
                });
            }
            ObservedBuiltinMacroKind::IncludeLevel => {
                coords.push(PortableCoordUse {
                    exp_loc: u.exp_loc,
                    file: ident.clone(),
                    display_path,
                    offset: u.offset,
                    kind: CoordinateBuiltinKind::IncludeLevel,
                    value_digest: u.value_digest,
                });
            }
            // `__TIMESTAMP__`, `__DATE__`, `__TIME__` are enforced by D5.
            ObservedBuiltinMacroKind::Timestamp
            | ObservedBuiltinMacroKind::Date
            | ObservedBuiltinMacroKind::Time => {}
        }
    }
    (counters, coords)
}

fn collect_sema_pos_reads(fe: &FrontEnd<'_, '_>) -> Vec<PortablePosRead> {
    if fe.pos_reads.is_empty() {
        return Vec::new();
    }
    let id_map = build_file_id_map(fe.sm);
    let mut out = Vec::with_capacity(fe.pos_reads.len());
    for &r in fe.pos_reads {
        let exp_loc = fe.sm.expansion_loc(r.loc);
        let Some((fid, offset)) = fe.sm.offset_of(exp_loc) else {
            continue;
        };
        let Some(ident) = id_map.get(&fid) else {
            continue;
        };
        let display_path = raw_loaded_abs_path(fe.sm, &fe.args.work_dir, fid)
            .unwrap_or_else(|| PathBuf::from(fe.sm.file_name(fid)));
        let (presumed_file, presumed_line, presumed_col) =
            match fe.sm.builtin_presumed_line_col(r.loc) {
                Some(p) => (
                    fe.sm.remap_macro_path(&fe.sm.builtin_presumed_file_name(&p, r.loc)),
                    p.line,
                    p.col,
                ),
                None => (String::new(), 0, 0),
            };
        out.push(PortablePosRead {
            exp_loc,
            file: ident.clone(),
            display_path,
            offset,
            channel: r.channel,
            presumed_file,
            presumed_line,
            presumed_col,
        });
    }
    out
}

/// The text edits and moved declarations describing the transformation from
/// `P` to `P'`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExactPathEdit {
    /// Per-file non-overlapping byte-range text replacements applied to `P` to
    /// form `P'`.
    pub file_edits: Vec<FileEdit>,
    /// Declarations explicitly moved from `P` to a pasted §19 byte range in
    /// `P'`.
    pub moves: Vec<MovedDecl>,
    /// Optional WP-4032 paste floor (`F` in `P`): when `Some(F)`, certifies
    /// that `F` is a valid namespace-scope declaration in `P` and that in `P'`
    /// no pasted token, moved target, or new namespace opening precedes `F`'s
    /// first token (refusing violations with [`ExactPathError::FloorViolation`]).
    pub paste_floor: Option<DeclId>,
}

/// Active macro binding state of an identifier at a translation-unit position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MacroBindingState {
    /// The identifier is not defined as a macro at this position.
    Undefined,
    /// The identifier is defined as a macro at this position.
    Defined {
        /// Whether the macro is function-like (`#define F(...)`).
        is_function_like: bool,
        /// 128-bit canonical digest of the macro's signature and replacement
        /// token stream (location-independent).
        digest: u128,
        /// Source file where this definition appeared, if user-defined.
        def_file: Option<PathBuf>,
        /// Byte offset of the macro name in `def_file`, if user-defined.
        def_offset: Option<u32>,
    },
}

impl MacroBindingState {
    /// Returns `true` iff `self` and `other` have the exact same definedness,
    /// function-like kind, and canonical definition digest (ignoring shifted
    /// definition offsets in edited files).
    #[must_use]
    pub fn same_binding(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) => true,
            (
                Self::Defined { is_function_like: f1, digest: d1, .. },
                Self::Defined { is_function_like: f2, digest: d2, .. },
            ) => f1 == f2 && d1 == d2,
            _ => false,
        }
    }
}

/// How a `__COUNTER__` expansion conflicts with a moved declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CounterConflictKind {
    /// `__COUNTER__` appears directly in or expands transitively inside the
    /// moved declaration's source or target span.
    InMovedSpan,
    /// A kept `__COUNTER__` expansion lies strictly between the moved
    /// declaration's source and destination in translation-unit order.
    CrossedKeptUse,
}

/// Details of a macro-binding mismatch between a moved declaration's source in
/// `P` and destination in `P'`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroBindingMismatch {
    /// Identifier whose active macro binding differs.
    pub ident: String,
    /// Active macro binding at the declaration's original site in `P`.
    pub source: MacroBindingState,
    /// Active macro binding at the declaration's pasted target in `P'`.
    pub target: MacroBindingState,
}

/// Closed component of a moved declaration's enclosing lexical context that
/// differed between `P` and `P'` (spec/ast.md §4.3.3, Rule A-chain).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LexicalContextComponent {
    /// Translation-unit module region (none, global module fragment, purview of
    /// module `M` + partition, or private module fragment).
    ModuleRegion,
    /// Enclosing `export` declaration (`export { ... }` or `export namespace`).
    Export,
    /// Enclosing linkage specification (`extern "C"` / `extern "C++"`).
    LinkageSpec,
    /// Attribute list on an enclosing namespace definition (`visibility`,
    /// `type_visibility`, `abi_tag`, `deprecated`, ...).
    NamespaceAttributes,
    /// `inline` modifier on an enclosing namespace definition.
    InlineNamespace,
    /// Unnamed namespace (`namespace { ... }`) vs named namespace.
    UnnamedNamespace,
    /// Any other enclosing non-namespace declaration scope.
    EnclosingScope,
}

impl LexicalContextComponent {
    /// Stable lowercase identifier for structured diagnostics and reports.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ModuleRegion => "module_region",
            Self::Export => "export",
            Self::LinkageSpec => "linkage_spec",
            Self::NamespaceAttributes => "namespace_attributes",
            Self::InlineNamespace => "inline_namespace",
            Self::UnnamedNamespace => "unnamed_namespace",
            Self::EnclosingScope => "enclosing_scope",
        }
    }
}

impl fmt::Display for LexicalContextComponent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Closed position-dependent builtin macro whose changed value refuses an
/// exact-path edit (spec/ast.md §4.3.3, Rule C-pp).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PositionBuiltin {
    /// `__INCLUDE_LEVEL__` changed between `P` and `P'`.
    IncludeLevel,
}

impl PositionBuiltin {
    /// Stable lowercase identifier for structured diagnostics and reports.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IncludeLevel => "include_level",
        }
    }
}

impl fmt::Display for PositionBuiltin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Closed, structured reason why an edit or moved declaration was refused with
/// [`ExactPathError::InvalidMove`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InvalidMoveReason {
    /// Move descriptor, target span, or source extent is structurally invalid.
    MalformedMove,
    /// A preprocessing directive or `_Pragma` overlaps an edit or moved span,
    /// or the preprocessed directive sequence diverged in an edited file (D6).
    DirectiveConflict,
    /// The `P'` error diagnostic multiset differed from `P`'s in either
    /// direction.
    DiagnosticErrorMismatch,
    /// Active `#pragma clang diagnostic` / `#pragma GCC diagnostic` severity
    /// mapping differed between a moved declaration's source in `P` and
    /// destination in `P'` (Rule S-state).
    DiagnosticStateMismatch,
    /// Active ambient state (including pragma stacks, module visibility, or
    /// system-header status) differed at an entry of a moved declaration
    /// between `P` and `P'` (Rule A-equal).
    AmbientStateMismatch {
        /// Closed ambient-state field that differed.
        field: AmbientField,
    },
    /// A moved declaration itself mutated ambient state in `P` or `P'` (Rule
    /// A-inert), which would alter later kept declarations.
    MovedDeclChangesAmbientState {
        /// Closed ambient-state field mutated by the moved declaration.
        field: AmbientField,
    },
    /// Enclosing lexical block chain (with plain namespace names erased) or
    /// TU module region differed between source in `P` and destination in `P'`
    /// (Rule A-chain).
    LexicalContextMismatch {
        /// Closed lexical-context component that differed.
        component: LexicalContextComponent,
    },
    /// A position-dependent builtin macro whose changed value is not admitted
    /// as a note (e.g. `__INCLUDE_LEVEL__`) evaluated differently between `P`
    /// and `P'` (Rule C-pp).
    BuiltinValueChanged {
        /// Closed builtin identifier whose expanded value changed.
        builtin: PositionBuiltin,
    },
    /// An `ORDERED` pragma (`#pragma weak`, `#pragma redefine_extname`, or
    /// `#pragma unused` with any non-local target) lies between the moved
    /// declaration's source and destination in TU order, lies inside the moved
    /// declaration itself, or names an identifier the moved declaration
    /// declares.
    OrderedPragmaConflict {
        /// The pragma kind name (`"weak"`, `"redefine_extname"`, or `"unused"`).
        pragma: &'static str,
        /// Target identifier(s) named by the pragma.
        targets: Vec<String>,
    },
    /// An identifier written in or transitively expanded from the moved
    /// declaration has a different active macro binding (definedness or
    /// definition) at its source in `P` vs its destination in `P'`.
    MacroBindingMismatch(Box<MacroBindingMismatch>),
    /// A `__COUNTER__` expansion conflicts with the moved declaration or
    /// changed count/order across an in-place edit.
    CounterConflict {
        /// File containing the conflicting `__COUNTER__` expansion site.
        use_file: PathBuf,
        /// Byte offset of the conflicting `__COUNTER__` expansion site.
        use_offset: u32,
        /// Whether the use was inside the moved span or a kept use crossed by
        /// the move.
        kind: CounterConflictKind,
    },
}

/// Which source-coordinate channel changed inside a moved declaration
/// (directly or transitively, via preprocessor macros or semantic builtins).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LineFileMacroKind {
    /// Line coordinate (`__LINE__`, `__builtin_LINE()`, `source_location::line`,
    /// contract site, `std::meta::source_location_of`, `[[gnu::annotate]]`).
    Line,
    /// Column coordinate (`__builtin_COLUMN()`, `source_location::column`,
    /// contract site, `std::meta::source_location_of`).
    Column,
    /// File coordinate (`__FILE__`, `__FILE_NAME__`, `__builtin_FILE()`,
    /// `__builtin_FILE_NAME()`, `source_location::file_name`, contract site,
    /// `std::meta::source_location_of`, `[[gnu::annotate]]`).
    File,
    /// `__BASE_FILE__`.
    BaseFile,
}

/// Closed, counted note attached to a moved declaration for coordinate reads
/// whose evaluated value actually changed between `P` and `P'` (spec/ast.md
/// §4.3.3, Rule C).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MovedLineFileNote {
    /// The moved declaration in `P`.
    pub decl: DeclId,
    /// Which coordinate channel changed value for `decl`.
    pub kind: LineFileMacroKind,
    /// Number of coordinate reads of `kind` for `decl` whose value actually
    /// changed between `P` and `P'`.
    pub count: u32,
}

/// Per-file aggregate for kept declarations whose observed source coordinates
/// actually changed between `P` and `P'` (spec/ast.md §4.3.3, Rule C).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptLineShift {
    /// Source file containing the kept declarations whose coordinates changed.
    pub file: PathBuf,
    /// Number of coordinate reads in kept declarations in `file` whose value
    /// actually changed between `P` and `P'`.
    pub uses: u32,
    /// Number of distinct kept declarations in `file` with at least one changed
    /// coordinate read.
    pub declarations: u32,
    /// Up to 5 sample `(line, col)` source locations (in `P`) of changed
    /// coordinate reads in kept declarations in `file`.
    pub sample_locations: Vec<(u32, u32)>,
}

/// Why [`run_exact_path`] refused to run or failed before producing `P'`.
#[derive(Debug)]
#[non_exhaustive]
pub enum ExactPathError {
    /// `P`'s AST was not parsed with §19 declaration extents enabled
    /// (`FrontEndOptions::decl_extents` / `-fkiln-decl-extents`).
    DeclExtentsDisabled,
    /// `P` was not run with header/embed/module lookup recording enabled
    /// (`FrontEndOptions::record_lookups = true`), so D1 input-drift
    /// verification cannot be performed.
    LookupLogDisabled,
    /// A PCH flag (`-include-pch`, `-Xclang -include-pch`, `-emit-pch`, or a
    /// probed `<h>.pch`/`.gch`) was active and PCH equivalence with the edited
    /// overlay cannot be established (snapshot-prefix loading is a later work
    /// package).
    PchRefused {
        /// The PCH flag or probe that triggered the refusal.
        flag: String,
    },
    /// Two [`FileEdit`] entries refer to the same physical file.
    DuplicateFileEdit {
        /// The duplicated file path.
        path: PathBuf,
    },
    /// A [`TextReplacement`] has `start > end` or `end > file_len`.
    OutOfBoundsReplacement {
        /// The file being edited.
        path: PathBuf,
        /// Start byte offset of the invalid replacement.
        start: u32,
        /// End byte offset of the invalid replacement.
        end: u32,
        /// Byte length of the original file.
        file_len: usize,
    },
    /// Two [`TextReplacement`]s in the same file overlap or target the exact
    /// same empty insertion point.
    OverlappingReplacements {
        /// The file being edited.
        path: PathBuf,
        /// First replacement `[start, end)`.
        first: (u32, u32),
        /// Second replacement `[start, end)`.
        second: (u32, u32),
    },
    /// `P'` was configured differently from `P` (differing `<built-in>`
    /// predefines, `<command line>` defines/includes, target, or language
    /// options).
    ConfigMismatch {
        /// Human-readable description of what differed between `P` and `P'`.
        detail: String,
    },
    /// An unedited source file, edited file (against `P + edit`), consulted
    /// `#embed` resource, or loaded BMI file drifted between `P` and `P'`.
    InputDrift {
        /// Path of the source file, resource, or BMI whose content drifted.
        path: PathBuf,
        /// Human-readable description of the drift.
        detail: String,
    },
    /// A [`MovedDecl`] entry or edit violated exact-path move/directive/pragma/
    /// macro/diagnostic invariants (classified by closed [`InvalidMoveReason`]).
    InvalidMove {
        /// The declaration id from `P` (or `p_ast.tu` for TU-level conflicts).
        decl: DeclId,
        /// Closed, structured refusal reason (no free-text parsing required).
        reason: InvalidMoveReason,
        /// Human-readable diagnostic detail.
        detail: String,
    },
    /// A caller-supplied WP-4032 paste floor (`ExactPathEdit::paste_floor`)
    /// was invalid or violated by a pasted token, moved target, or new
    /// namespace opening preceding the floor's first token.
    FloorViolation(FloorViolation),
    /// Reading an edited file's original bytes or updating the source overlay
    /// failed.
    OverlayIo {
        /// The path involved.
        path: PathBuf,
        /// The underlying I/O error.
        source: std::io::Error,
    },
    /// The underlying [`run_front_end`] invocation failed.
    FrontEnd(FrontEndError),
}

impl fmt::Display for ExactPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeclExtentsDisabled => f.write_str(
                "exact-path re-run requires P to be parsed with declaration extents enabled",
            ),
            Self::LookupLogDisabled => f.write_str(
                "exact-path re-run requires P to be parsed with FrontEndOptions::record_lookups enabled",
            ),
            Self::PchRefused { flag } => write!(
                f,
                "exact-path re-run refused '{flag}': PCH equivalence cannot be established"
            ),
            Self::DuplicateFileEdit { path } => {
                write!(f, "duplicate file edit for '{}'", path.display())
            }
            Self::OutOfBoundsReplacement { path, start, end, file_len } => write!(
                f,
                "replacement [{start}, {end}) out of bounds for '{}' ({file_len} bytes)",
                path.display()
            ),
            Self::OverlappingReplacements { path, first, second } => write!(
                f,
                "overlapping replacements [{}, {}) and [{}, {}) in '{}'",
                first.0,
                first.1,
                second.0,
                second.1,
                path.display()
            ),
            Self::ConfigMismatch { detail } => {
                write!(f, "exact-path re-run configuration mismatch between P and P': {detail}")
            }
            Self::InputDrift { path, detail } => {
                write!(f, "exact-path re-run input drift for '{}': {detail}", path.display())
            }
            Self::InvalidMove { decl, reason, detail } => {
                write!(f, "invalid moved declaration {decl:?} ({reason:?}): {detail}")
            }
            Self::FloorViolation(v) => write!(f, "paste floor violation: {v}"),
            Self::OverlayIo { path, source } => {
                write!(f, "cannot apply overlay edit for '{}': {source}", path.display())
            }
            Self::FrontEnd(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ExactPathError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::FloorViolation(v) => Some(v),
            Self::OverlayIo { source, .. } => Some(source),
            Self::FrontEnd(e) => Some(e),
            _ => None,
        }
    }
}

/// What the [`run_exact_path`] closure sees: the parsed `P'` front-end state
/// alongside the total 1-to-1 [`DeclMap`] from `P` to `P'`.
#[derive(Debug)]
#[non_exhaustive]
pub struct ExactPathUnit<'r, 'sm> {
    /// The parsed `P'` translation unit.
    pub front_end: &'r FrontEnd<'r, 'sm>,
    /// The total 1-to-1 old-to-new declaration map from `P` to `P'`.
    pub decl_map: &'r DeclMap,
    /// Closed, counted notes for moved declarations whose coordinate reads
    /// actually changed value between `P` and `P'` (Rule C).
    pub line_file_notes: &'r [MovedLineFileNote],
    /// Per-file aggregates for kept declarations whose observed coordinates
    /// actually changed value between `P` and `P'` (Rule C).
    pub kept_line_shifts: &'r [KeptLineShift],
    /// Plain audit count of all coordinate reads observed in `P` (preprocessor
    /// coordinate builtins + semantic coordinate reads, whether or not their
    /// value changed).
    pub coordinate_read_count: u64,
    /// Per-unit count of unmapped declarations with
    /// [`UnmappedReason::ReferentUnmapped`] whose referent is
    /// [`UnmappedReferent::Unattributed`].
    pub unattributed_referent_count: u32,
}

impl ExactPathUnit<'_, '_> {
    /// Runs plain namespace-qualified lookup of `name` in `P'` namespace
    /// `ns_in_p_prime`, returning `P'` `DeclId`s annotated with `P` pre-images.
    pub fn lookup_ns_qualified(
        &self,
        ns_in_p_prime: DeclId,
        name: DeclName,
        kind: NsLookupKind,
    ) -> MappedNsLookupResult {
        self.decl_map.lookup_ns_qualified(self.front_end.ast, ns_in_p_prime, name, kind)
    }

    /// Runs plain namespace-qualified lookup of identifier `name` in `P'`
    /// namespace `ns_in_p_prime`, annotated with `P` pre-images.
    pub fn lookup_ns_qualified_name(
        &self,
        ns_in_p_prime: DeclId,
        name: &str,
        kind: NsLookupKind,
    ) -> MappedNsLookupResult {
        self.decl_map.lookup_ns_qualified_name(self.front_end.ast, ns_in_p_prime, name, kind)
    }

    /// Maps `ns_in_p` (a namespace `DeclId` from `P`) through [`Self::decl_map`]
    /// and runs plain namespace-qualified lookup of `name` in `P'`. Returns
    /// `None` if `ns_in_p` is unmapped in `P'`.
    pub fn lookup_ns_qualified_from_p(
        &self,
        ns_in_p: DeclId,
        name: &str,
        kind: NsLookupKind,
    ) -> Option<MappedNsLookupResult> {
        let ns_prime = self.decl_map.get(ns_in_p)?;
        Some(self.lookup_ns_qualified_name(ns_prime, name, kind))
    }

    /// Resolves namespace path `ns_path` from `::` in `P'` and runs plain
    /// namespace-qualified lookup of `name`, annotated with `P` pre-images.
    pub fn lookup_ns_path(
        &self,
        ns_path: &[&str],
        name: &str,
        kind: NsLookupKind,
    ) -> MappedNsLookupResult {
        self.decl_map.annotate_lookup(self.front_end.ast.lookup_ns_path(ns_path, name, kind))
    }
}

/// The outcome of [`run_exact_path`]: `P'`'s front-end report and the total
/// [`DeclMap`] from `P` to `P'`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExactPathReport<R> {
    /// The underlying `P'` front-end report (closure value, diagnostic counts,
    /// first error, overlay failures).
    pub report: FrontEndReport<R>,
    /// The total 1-to-1 old-to-new declaration map (`None` if `P'` did not
    /// parse, e.g. because of a driver error).
    pub decl_map: Option<DeclMap>,
    /// Closed, counted notes for moved declarations whose coordinate reads
    /// actually changed value between `P` and `P'` (Rule C).
    pub line_file_notes: Vec<MovedLineFileNote>,
    /// Per-file aggregates for kept declarations whose observed coordinates
    /// actually changed value between `P` and `P'` (Rule C).
    pub kept_line_shifts: Vec<KeptLineShift>,
    /// Plain audit count of all coordinate reads observed in `P` (preprocessor
    /// coordinate builtins + semantic coordinate reads, whether or not their
    /// value changed).
    pub coordinate_read_count: u64,
    /// Per-unit count of unmapped declarations with
    /// [`UnmappedReason::ReferentUnmapped`] whose referent is
    /// [`UnmappedReferent::Unattributed`].
    pub unattributed_referent_count: u32,
}

/// Re-parses the edited program `P'` under the exact same TU configuration as
/// `P` using [`Overlay`], unconditionally verifies full configuration
/// equivalence against `p_config` (captured from `P`'s [`FrontEnd`] via
/// [`ExactPathConfig::from_front_end`]), builds the total 1-to-1 [`DeclMap`]
/// from `P` to `P'`, and invokes `f` with [`ExactPathUnit`].
///
/// # Configuration and PCH equivalence
///
/// `P'` runs with the exact `argv0`, `command_line`, `options.environment`,
/// `options.working_directory`, and `options.pch_probe` passed here (with
/// `decl_extents` enabled so `P'` records §19 extents without altering C++
/// language semantics). Before building [`DeclMap`] or invoking `f`,
/// `run_exact_path` verifies that `P'` matches `p_config` in every
/// configuration dimension: expanded `argv` (after `@response` file
/// expansion), driver mode, working directory, realized header-search list,
/// sysroot/toolchain paths, `-fmodule-file` map, environment variables,
/// `<built-in>` predefines, `<command line>` buffer, language standard,
/// target, semantic parser options, and preprocessor options. Any difference
/// returns [`ExactPathError::ConfigMismatch`].
///
/// Any PCH flag (`-include-pch`, `-Xclang -include-pch`, `-emit-pch`, or a
/// probed `<h>.pch`/`.gch`) is refused with [`ExactPathError::PchRefused`]
/// because PCH equivalence cannot be established without snapshot-prefix
/// support.
///
/// # Errors
///
/// Returns [`ExactPathError`] when `P` lacks declaration extents, a PCH flag
/// is refused, any configuration dimension differs between `P` and `P'`, any
/// text replacement or moved declaration is invalid, reading or overlaying an
/// edited file fails, or [`run_front_end`] fails.
#[allow(
    clippy::needless_pass_by_value,
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "matches run_front_end: options own the caller's base overlay and environment"
)]
pub fn run_exact_path<R: Send>(
    p_ast: &Ast,
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    argv0: &str,
    command_line: &[String],
    options: FrontEndOptions,
    edit: &ExactPathEdit,
    f: impl FnOnce(&ExactPathUnit<'_, '_>) -> R + Send,
) -> Result<ExactPathReport<R>, ExactPathError> {
    if !p_ast.decl_extents.is_on() {
        return Err(ExactPathError::DeclExtentsDisabled);
    }
    if p_config.lookup_log.is_none() {
        return Err(ExactPathError::LookupLogDisabled);
    }

    let mut options = options;
    let base = options.base_work_dir().map_err(ExactPathError::FrontEnd)?;
    let prepared;
    let expanded_cl = if options.response_files {
        prepared = crate::rsp::expand_driver_args(argv0, command_line, &base)
            .map_err(|e| ExactPathError::FrontEnd(FrontEndError::ResponseFile(e)))?;
        options.response_files = prepared.expanded;
        &prepared.words
    } else {
        command_line
    };

    let args = entry_args(argv0, expanded_cl, &options.environment, &base, options.response_files);
    if args.pch.xclang_include.is_some() {
        return Err(ExactPathError::PchRefused { flag: "-Xclang -include-pch".to_owned() });
    }
    if args.pch.include.is_some() {
        return Err(ExactPathError::PchRefused { flag: "-include-pch".to_owned() });
    }
    if args.pch.emit {
        return Err(ExactPathError::PchRefused { flag: "-emit-pch".to_owned() });
    }

    let base_overlay = options.overlay.as_deref();
    let mut overlay = base_overlay.cloned().unwrap_or_default();
    let (resolved_edits, edited_meta) =
        apply_file_edits(p_sm, &args.work_dir, base_overlay, &mut overlay, &edit.file_edits)?;

    // Pre-flight check: base overlay must not remove an unedited file that P loaded
    // (catches removing even the main source file before front-end parsing).
    if let Some(base_ov) = base_overlay
        && !base_ov.is_empty()
    {
        let mut cache = DirCache::default();
        for (p_path, p_ident) in &p_config.loaded_path_identities {
            if edited_meta.contains_key(p_ident) {
                continue;
            }
            if matches!(base_ov.resolve(p_path, &mut cache), Resolved::Missing) {
                return Err(ExactPathError::InputDrift {
                    path: p_path.clone(),
                    detail: "base overlay removes an unedited file that was loaded in P".to_owned(),
                });
            }
        }
    }

    let resolved_moves = resolve_moves(
        p_ast,
        p_sm,
        &args.work_dir,
        base_overlay,
        &resolved_edits,
        &edited_meta,
        &edit.moves,
    )?;
    // D6 (pre-parse): refuse any edit or moved declaration in P whose removed
    // span or original extent overlaps a preprocessor-observed `#` directive
    // (active or skipped) or `_Pragma(...)` operator.
    check_p_directives_against_edits(
        p_ast,
        p_sm,
        p_config,
        &resolved_edits,
        &resolved_moves,
        &edit.file_edits,
    )?;

    if let Some(floor) = edit.paste_floor {
        let floor_edits: Vec<(FileIdentity, PathBuf, &[TextReplacement])> = resolved_edits
            .iter()
            .zip(&edit.file_edits)
            .map(|(re, fe)| (re.file.clone(), fe.path.clone(), re.replacements.as_slice()))
            .collect();
        validate_paste_floor_in_p(p_ast, p_sm, floor, &floor_edits)
            .map_err(ExactPathError::FloorViolation)?;
    }

    let mut p_prime_options = options;
    p_prime_options.decl_extents = true;
    p_prime_options.record_lookups = true;
    p_prime_options.overlay = if overlay.is_empty() { None } else { Some(Arc::new(overlay)) };

    let raw = run_front_end_with_fixed_clock(
        argv0,
        expanded_cl,
        p_prime_options,
        &base,
        Some(p_config.fixed_date_time.clone()),
        None,
        |fe_prime| {
            check_config_equivalence(p_ast, p_sm, p_config, fe_prime)?;
            // D6 step 1: check P' directives/_Pragmas against inserted spans and
            // moved target extents FIRST so edits that insert `#include`/`#define`/
            // `_Pragma` report `InvalidMove` rather than `InputDrift`.
            let pp_dirs =
                check_p_prime_directives_inserted(p_ast, fe_prime, &edited_meta, &resolved_moves)?;
            // D1-D5: input-drift checks (catches `__has_include`/`__has_embed`
            // probe flips, unedited file/resource/BMI/timestamp drift -> InputDrift).
            check_input_drift(p_sm, p_config, fe_prime, &edited_meta)?;
            // D6 step 2: exact shifted directive + _Pragma sequence equality
            // across the full TU (catches line-spliced or block-comment-swallowed
            // directives in edited files -> InvalidMove, unedited -> InputDrift).
            check_full_directive_sequence(
                p_ast,
                p_config,
                &resolved_edits,
                &pp_dirs,
                &edited_meta,
            )?;
            validate_moves_in_p_prime(fe_prime.sm, &resolved_moves)?;
            // Certify that no `ORDERED` pragma (`#pragma weak`,
            // `#pragma redefine_extname`, or `#pragma unused` with any
            // non-local target) lies between a moved declaration's source and
            // destination, lies inside it, or names an identifier it declares.
            check_moved_ordered_pragmas(p_ast, p_sm, p_config, fe_prime, &resolved_moves)?;
            // Rules A-chain, A-inert, and A-equal: enclosing lexical context
            // (with plain namespace names erased) + TU module region,
            // declaration ambient inertness, and sampled ambient-state +
            // system-header equality across every entry of every moved decl.
            check_moved_ambient_and_lexical(
                p_ast,
                p_sm,
                p_config,
                fe_prime,
                &resolved_edits,
                &edited_meta,
                &resolved_moves,
            )?;
            // Rule S-state: active `#pragma clang diagnostic` / `#pragma GCC
            // diagnostic` severity mapping must match between source and
            // destination for every moved declaration.
            check_moved_diag_state(p_ast, p_sm, p_config, fe_prime, &resolved_moves)?;
            // Deny-by-default macro-environment, `__COUNTER__`, and Rule C
            // (C-pp + C-sema) coordinate verification across moved and kept
            // declarations.
            let (line_file_notes, kept_line_shifts, coordinate_read_count) =
                check_moved_macro_env_and_coords(
                    p_ast,
                    p_sm,
                    p_config,
                    fe_prime,
                    &resolved_edits,
                    &resolved_moves,
                )?;
            // Deny by default (symmetric multiset): refuse if P's error
            // diagnostic multiset differs from P's in either direction.
            check_p_prime_error_multiset(p_ast, p_config, fe_prime)?;
            let decl_map = DeclMap::build_with_answers(
                p_ast,
                p_sm,
                fe_prime.ast,
                fe_prime.sm,
                &resolved_edits,
                &resolved_moves,
                &p_config.answers,
                fe_prime.answers,
            );
            if let Some(floor) = edit.paste_floor {
                validate_paste_floor_in_p_prime(
                    p_ast,
                    p_sm,
                    fe_prime.ast,
                    fe_prime.sm,
                    &decl_map,
                    &resolved_edits,
                    &resolved_moves,
                    floor,
                )
                .map_err(ExactPathError::FloorViolation)?;
            }
            let unattributed_referent_count = decl_map.unattributed_referent_count();
            let unit = ExactPathUnit {
                front_end: fe_prime,
                decl_map: &decl_map,
                line_file_notes: &line_file_notes,
                kept_line_shifts: &kept_line_shifts,
                coordinate_read_count,
                unattributed_referent_count,
            };
            let value = f(&unit);
            Ok::<(R, DeclMap, Vec<MovedLineFileNote>, Vec<KeptLineShift>, u64), ExactPathError>((
                value,
                decl_map,
                line_file_notes,
                kept_line_shifts,
                coordinate_read_count,
            ))
        },
    )
    .map_err(ExactPathError::FrontEnd)?;

    if raw.value.is_none()
        && let Some(fe_err) = &raw.first_error
        && fe_err.id == Some(DiagId::drv_front_end_unsupported)
        && fe_err.args.first().map(String::as_str) == Some("-include-pch")
    {
        return Err(ExactPathError::PchRefused { flag: "-include-pch (probed)".to_owned() });
    }
    if raw.value.is_none() && raw.errors != p_config.p_error_count {
        let detail = raw.first_error.as_ref().map_or_else(
            || "P' failed with error diagnostic count differing from P".to_owned(),
            |e| format!("P' failed with error diagnostic: {}", e.message),
        );
        return Err(ExactPathError::InvalidMove {
            decl: p_ast.tu,
            reason: InvalidMoveReason::DiagnosticErrorMismatch,
            detail,
        });
    }

    let (value, decl_map, line_file_notes, kept_line_shifts, coordinate_read_count) =
        match raw.value {
            Some(Ok((v, m, notes, shifts, coord_reads))) => {
                (Some(v), Some(m), notes, shifts, coord_reads)
            }
            Some(Err(e)) => return Err(e),
            None => (None, None, Vec::new(), Vec::new(), 0),
        };
    let report = FrontEndReport {
        value,
        errors: raw.errors,
        warnings: raw.warnings,
        fatal: raw.fatal,
        driver_errors: raw.driver_errors,
        first_error: raw.first_error,
        overlay_failures: raw.overlay_failures,
        thread_cpu: raw.thread_cpu,
    };
    let unattributed_referent_count =
        decl_map.as_ref().map_or(0, DeclMap::unattributed_referent_count);
    Ok(ExactPathReport {
        report,
        decl_map,
        line_file_notes,
        kept_line_shifts,
        coordinate_read_count,
        unattributed_referent_count,
    })
}

struct EditedFileMeta {
    display_path: PathBuf,
    edited_bytes: Arc<[u8]>,
    inserted_spans: Vec<(u32, u32)>,
}

/// True iff directive/pragma span `[ev_s, ev_e)` overlaps non-empty range
/// `[range_s, range_e)`.
fn directive_overlaps_range(ev_s: u32, ev_e: u32, range_s: u32, range_e: u32) -> bool {
    if range_s >= range_e {
        return false;
    }
    if ev_s < ev_e { ev_s < range_e && range_s < ev_e } else { range_s <= ev_s && ev_s < range_e }
}

/// Shifts the start offset of a kept directive/pragma span in an edited file
/// across all non-overlapping replacements `reps` that end at or before `pos`
/// (including pure insertions at `pos`, since text starting at `pos` moves
/// after the inserted text).
fn shift_directive_start(pos: u32, reps: &[TextReplacement]) -> u32 {
    let mut delta: i64 = 0;
    for r in reps {
        if r.end <= pos {
            delta += (r.text.len() as i64) - i64::from(r.end - r.start);
        } else {
            break;
        }
    }
    u32::try_from(i64::from(pos) + delta).unwrap_or(u32::MAX)
}

/// D6 (pre-parse): refuses any edit or moved declaration in `P` whose removed
/// span, split boundary, or moved original extent overlaps a preprocessor-observed
/// `#` directive (active or skipped) or `_Pragma(...)` operator.
fn check_p_directives_against_edits(
    p_ast: &Ast,
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    resolved_edits: &[ResolvedFileEdit],
    resolved_moves: &[ResolvedMove],
    file_edits: &[FileEdit],
) -> Result<(), ExactPathError> {
    // 1. Check moved declarations' original extents first so errors name `m.decl`.
    for m in resolved_moves {
        let Ok(orig_fr) = p_ast.decl_extents.decl_file_range(m.decl, p_sm) else {
            continue;
        };
        let Some(orig_file) = file_identity_in_sm(p_sm, orig_fr.file) else {
            continue;
        };
        if p_config.observed_directives.iter().any(|ev| {
            ev.file == orig_file
                && directive_overlaps_range(ev.start, ev.end, orig_fr.start, orig_fr.end)
        }) {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                reason: InvalidMoveReason::DirectiveConflict,
                detail: "moved declaration contains a preprocessing directive or _Pragma in P (D6)"
                    .to_owned(),
            });
        }
    }

    // 2. Check every observed directive / _Pragma in P against replacements in its file.
    let edit_map: BTreeMap<&FileIdentity, (&Path, &[TextReplacement])> = resolved_edits
        .iter()
        .zip(file_edits)
        .map(|(re, fe)| (&re.file, (fe.path.as_path(), re.replacements.as_slice())))
        .collect();
    for ev in &p_config.observed_directives {
        let Some(&(path, reps)) = edit_map.get(&ev.file) else {
            continue;
        };
        for r in reps {
            if r.start < r.end && directive_overlaps_range(ev.start, ev.end, r.start, r.end) {
                return Err(ExactPathError::InvalidMove {
                    decl: p_ast.tu,
                    reason: InvalidMoveReason::DirectiveConflict,
                    detail: format!(
                        "edit removes or modifies a {:?} directive/_Pragma in '{}' at [{}, {}) (D6)",
                        ev.kind,
                        path.display(),
                        r.start,
                        r.end
                    ),
                });
            }
            if r.start == r.end && ev.start < r.start && r.start < ev.end {
                return Err(ExactPathError::InvalidMove {
                    decl: p_ast.tu,
                    reason: InvalidMoveReason::DirectiveConflict,
                    detail: format!(
                        "edit splits a {:?} directive/_Pragma in '{}' at byte {} (D6)",
                        ev.kind,
                        path.display(),
                        r.start
                    ),
                });
            }
        }
    }

    Ok(())
}

/// D6 (post-parse step 1): collects `P'`'s observed directives + `_Pragma`s and
/// refuses with `InvalidMove` if any overlaps an inserted replacement span or a
/// moved declaration's target extent (runs before D1/D2 so adding `#include` in
/// an edit reports `InvalidMove` rather than `InputDrift`).
fn check_p_prime_directives_inserted(
    p_ast: &Ast,
    fe_prime: &FrontEnd<'_, '_>,
    edited_meta: &BTreeMap<FileIdentity, EditedFileMeta>,
    resolved_moves: &[ResolvedMove],
) -> Result<Vec<ObservedDirectiveEntry>, ExactPathError> {
    let pp_dirs = collect_observed_directives(fe_prime);

    // 1. Check moved declarations' target extents in P'.
    for m in resolved_moves {
        if pp_dirs.iter().any(|ev| {
            ev.file == m.target_file
                && directive_overlaps_range(ev.start, ev.end, m.target_start, m.target_end)
        }) {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                reason: InvalidMoveReason::DirectiveConflict,
                detail:
                    "moved declaration contains a preprocessing directive or _Pragma in P' (D6)"
                        .to_owned(),
            });
        }
    }

    // 2. Check every P' directive / _Pragma against inserted spans in edited files.
    for ev in &pp_dirs {
        let Some(meta) = edited_meta.get(&ev.file) else {
            continue;
        };
        if let Some(&(ins_s, ins_e)) = meta
            .inserted_spans
            .iter()
            .find(|&&(is, ie)| directive_overlaps_range(ev.start, ev.end, is, ie))
        {
            return Err(ExactPathError::InvalidMove {
                decl: p_ast.tu,
                reason: InvalidMoveReason::DirectiveConflict,
                detail: format!(
                    "edit inserts or modifies a {:?} directive/_Pragma in '{}' at P' [{ins_s}, {ins_e}) (D6)",
                    ev.kind,
                    meta.display_path.display()
                ),
            });
        }
    }

    Ok(pp_dirs)
}

/// D6 (post-parse step 2): projects `P`'s observed directive + `_Pragma`
/// sequence through the exact edit shift and verifies exact sequence equality
/// against `P'` across the entire TU (count, order, file identity, span, kind,
/// active/taken state, and payload digest). Any mismatch in an edited file
/// refuses with `InvalidMove`; any mismatch in an unedited file refuses with
/// `InputDrift`.
fn check_full_directive_sequence(
    p_ast: &Ast,
    p_config: &ExactPathConfig,
    resolved_edits: &[ResolvedFileEdit],
    pp_dirs: &[ObservedDirectiveEntry],
    edited_meta: &BTreeMap<FileIdentity, EditedFileMeta>,
) -> Result<(), ExactPathError> {
    let edit_reps: BTreeMap<&FileIdentity, &[TextReplacement]> =
        resolved_edits.iter().map(|re| (&re.file, re.replacements.as_slice())).collect();
    let p_shifted: Vec<ObservedDirectiveEntry> = p_config
        .observed_directives
        .iter()
        .map(|ev| {
            if let Some(&reps) = edit_reps.get(&ev.file) {
                let s = shift_directive_start(ev.start, reps);
                let e = s.saturating_add(ev.end.saturating_sub(ev.start));
                ObservedDirectiveEntry { start: s, end: e, ..ev.clone() }
            } else {
                ev.clone()
            }
        })
        .collect();

    if p_shifted == pp_dirs {
        return Ok(());
    }
    let idx = p_shifted
        .iter()
        .zip(pp_dirs.iter())
        .position(|(a, b)| a != b)
        .unwrap_or_else(|| p_shifted.len().min(pp_dirs.len()));
    let old_ev = p_shifted.get(idx);
    let new_ev = pp_dirs.get(idx);
    let in_edited = old_ev.is_some_and(|e| edited_meta.contains_key(&e.file))
        || new_ev.is_some_and(|e| edited_meta.contains_key(&e.file));
    if in_edited {
        let file_disp = old_ev
            .or(new_ev)
            .and_then(|ev| edited_meta.get(&ev.file))
            .map_or_else(|| "<edited>".to_owned(), |m| m.display_path.display().to_string());
        return Err(ExactPathError::InvalidMove {
            decl: p_ast.tu,
            reason: InvalidMoveReason::DirectiveConflict,
            detail: format!(
                "preprocessed directive/_Pragma sequence diverged at event #{idx} in edited file '{file_disp}' (D6)"
            ),
        });
    }
    Err(ExactPathError::InputDrift {
        path: PathBuf::from("<directives>"),
        detail: format!(
            "preprocessed directive/_Pragma sequence diverged at event #{idx} in an unedited file (D6)"
        ),
    })
}

/// Refuses with [`ExactPathError::InvalidMove`] if `P'`'s error diagnostic
/// multiset differs from `P`'s in EITHER direction (symmetric multiset check;
/// deny by default).
fn check_p_prime_error_multiset(
    p_ast: &Ast,
    p_config: &ExactPathConfig,
    fe_prime: &FrontEnd<'_, '_>,
) -> Result<(), ExactPathError> {
    let pp_count = fe_prime.diags.error_count();
    let pp_diags = collect_error_multiset(fe_prime.error_diags);
    if pp_diags != p_config.p_error_diags {
        for ((id, msg), &new_n) in &pp_diags {
            let old_n = p_config.p_error_diags.get(&(*id, msg.clone())).copied().unwrap_or(0);
            if new_n != old_n {
                return Err(ExactPathError::InvalidMove {
                    decl: p_ast.tu,
                    reason: InvalidMoveReason::DiagnosticErrorMismatch,
                    detail: format!(
                        "P' error diagnostic multiset differs from P for '{msg}' (P={old_n}, P'={new_n})"
                    ),
                });
            }
        }
        for ((id, msg), &old_n) in &p_config.p_error_diags {
            let new_n = pp_diags.get(&(*id, msg.clone())).copied().unwrap_or(0);
            if new_n != old_n {
                return Err(ExactPathError::InvalidMove {
                    decl: p_ast.tu,
                    reason: InvalidMoveReason::DiagnosticErrorMismatch,
                    detail: format!(
                        "P' error diagnostic multiset differs from P for '{msg}' (P={old_n}, P'={new_n})"
                    ),
                });
            }
        }
    }
    if pp_count != p_config.p_error_count {
        return Err(ExactPathError::InvalidMove {
            decl: p_ast.tu,
            reason: InvalidMoveReason::DiagnosticErrorMismatch,
            detail: format!(
                "P' emitted {pp_count} error diagnostic(s), differing from P's {}",
                p_config.p_error_count
            ),
        });
    }
    Ok(())
}

type PortableAttrEntry = (u16, u32, u32, Option<Vec<u8>>);

/// One semantically active enclosing lexical block frame along a declaration's
/// lexical chain (plain named namespaces with no attributes/`inline` are erased
/// so moves across namespaces of any nesting depth remain `Ok`; spec/ast.md
/// §4.3.3, Rule A-chain).
#[derive(Clone, Debug, PartialEq, Eq)]
enum LexicalFrame {
    /// Non-plain namespace block (carries `inline`, unnamed, or attributes).
    Namespace { inline: bool, unnamed: bool, attrs: Vec<PortableAttrEntry> },
    /// `extern "C"` / `extern "C++"` linkage specification.
    LinkageSpec { lang: Option<kiln_ast::decl::LinkageLang> },
    /// `export { ... }` / `export <decl>`.
    Export,
    /// Any other enclosing declaration scope (class, enum, function, requires-body).
    OtherScope(DeclKind),
}

/// Translation-unit module region for Rule A-chain (spec/ast.md §4.3.3).
#[derive(Clone, Debug, PartialEq, Eq)]
enum ModuleRegion {
    None,
    GlobalModuleFragment,
    Purview {
        module: Option<String>,
        partition: Option<String>,
        kind: kiln_ast::modules::UnitKind,
    },
    PrivateFragment {
        module: Option<String>,
        partition: Option<String>,
        kind: kiln_ast::modules::UnitKind,
    },
}

/// Portable digest of all semantic attributes attached to namespace `ns`
/// (zero `Loc`/`AttrId` values).
fn portable_namespace_attrs(ast: &Ast, ns: DeclId) -> Vec<PortableAttrEntry> {
    let mut out = Vec::new();
    for a in ast.lists.iter::<AttrId>(ast.attrs.of_decl(ns)) {
        let n = ast.attrs.get(a);
        let (a_val, b_val, bytes) =
            if n.kind == AttrKind::VISIBILITY || n.kind == AttrKind::TYPE_VISIBILITY {
                if n.a == u32::MAX {
                    continue;
                }
                (n.a, n.b, None)
            } else if n.kind == AttrKind::ABI_TAG {
                let s = if n.a != 0 {
                    Some(ast.symbols().as_str(Symbol::from_index(n.a)).as_bytes().to_vec())
                } else {
                    None
                };
                (0, 0, s)
            } else if n.kind == AttrKind::DEPRECATED || n.kind == AttrKind::UNAVAILABLE {
                let msg = StringLitId::from_raw(n.a).map(|s| ast.strings.bytes(s).to_vec());
                (0, 0, msg)
            } else {
                (0, 0, None)
            };
        out.push((n.kind.0, a_val, b_val, bytes));
    }
    out
}

/// Walks outwards from `decl` through its enclosing lexical contexts, matching
/// exhaustively on [`DeclKind`] (zero wildcard arm) so any new block-like kind
/// must be classified for Rule A-chain.
fn build_lexical_chain(
    ast: &Ast,
    ambient_log: &AmbientLog,
    decl: DeclId,
) -> (ModuleRegion, Vec<LexicalFrame>) {
    let mut frames = Vec::new();
    let mut cur = ast.decls.lexical_ctx(decl);
    while let Some(d) = cur {
        let node = ast.decls.get(d);
        match node.kind() {
            DeclKind::TranslationUnit => break,
            DeclKind::Namespace => {
                let inline =
                    ast.decls.namespace(d).is_some_and(kiln_ast::decl::NamespaceData::is_inline);
                let unnamed = node.name() == DeclName::EMPTY;
                let attrs = portable_namespace_attrs(ast, d);
                if inline || unnamed || !attrs.is_empty() {
                    frames.push(LexicalFrame::Namespace { inline, unnamed, attrs });
                }
            }
            DeclKind::LinkageSpec => {
                let lang = ast.decls.scope(d).and_then(kiln_ast::decl::ScopeData::linkage_lang);
                frames.push(LexicalFrame::LinkageSpec { lang });
            }
            DeclKind::Export => {
                frames.push(LexicalFrame::Export);
            }
            kind @ (DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::Enum
            | DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
            | DeclKind::CXXDeductionGuide
            | DeclKind::RequiresExprBody) => {
                frames.push(LexicalFrame::OtherScope(kind));
            }
            DeclKind::NamespaceAlias
            | DeclKind::Empty
            | DeclKind::FileScopeAsm
            | DeclKind::UsingDirective
            | DeclKind::Using
            | DeclKind::UsingEnum
            | DeclKind::UsingShadow
            | DeclKind::ConstructorUsingShadow
            | DeclKind::UsingPack
            | DeclKind::UnresolvedUsingValue
            | DeclKind::UnresolvedUsingTypename
            | DeclKind::UnresolvedUsingIfExists
            | DeclKind::Typedef
            | DeclKind::TypeAlias
            | DeclKind::EnumConstant
            | DeclKind::Field
            | DeclKind::IndirectField
            | DeclKind::AccessSpec
            | DeclKind::Friend
            | DeclKind::FriendTemplate
            | DeclKind::Var
            | DeclKind::ParmVar
            | DeclKind::ImplicitParam
            | DeclKind::Binding
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization
            | DeclKind::ClassTemplate
            | DeclKind::FunctionTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::Concept
            | DeclKind::BuiltinTemplate
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
            | DeclKind::ImplicitConceptSpecialization
            | DeclKind::LifetimeExtendedTemporary
            | DeclKind::TemplateParamObject
            | DeclKind::StaticAssert
            | DeclKind::Label
            | DeclKind::ContractResultName
            | DeclKind::ConstevalBlock => {}
        }
        cur = ast.decls.lexical_ctx(d);
    }
    frames.reverse();
    let ms = &ambient_log.snapshot(ambient_log.primary_snap_idx(decl)).module_state;
    let region = match ms.phase {
        ModulePhase::Start => ModuleRegion::None,
        ModulePhase::Gmf => ModuleRegion::GlobalModuleFragment,
        ModulePhase::Purview => ModuleRegion::Purview {
            module: ms.module.clone(),
            partition: ms.partition.clone(),
            kind: ms.unit_kind,
        },
        ModulePhase::Private => ModuleRegion::PrivateFragment {
            module: ms.module.clone(),
            partition: ms.partition.clone(),
            kind: ms.unit_kind,
        },
    };
    (region, frames)
}

fn ns_attrs_of_chain(v: &[LexicalFrame]) -> Vec<&[PortableAttrEntry]> {
    v.iter()
        .filter_map(|f| match f {
            LexicalFrame::Namespace { attrs, .. } if !attrs.is_empty() => Some(attrs.as_slice()),
            _ => None,
        })
        .collect()
}

/// Identifies the first [`LexicalContextComponent`] where two lexical chains
/// differ, or `None` if identical.
fn first_lexical_diff(
    src: &(ModuleRegion, Vec<LexicalFrame>),
    dst: &(ModuleRegion, Vec<LexicalFrame>),
) -> Option<LexicalContextComponent> {
    if src.0 != dst.0 {
        return Some(LexicalContextComponent::ModuleRegion);
    }
    if src.1 == dst.1 {
        return None;
    }
    let has_export = |v: &[LexicalFrame]| v.iter().any(|f| matches!(f, LexicalFrame::Export));
    if has_export(&src.1) != has_export(&dst.1) {
        return Some(LexicalContextComponent::Export);
    }
    let linkage_of = |v: &[LexicalFrame]| -> Vec<Option<kiln_ast::decl::LinkageLang>> {
        v.iter()
            .filter_map(|f| match f {
                LexicalFrame::LinkageSpec { lang } => Some(*lang),
                _ => None,
            })
            .collect()
    };
    if linkage_of(&src.1) != linkage_of(&dst.1) {
        return Some(LexicalContextComponent::LinkageSpec);
    }
    let inline_count = |v: &[LexicalFrame]| {
        v.iter().filter(|f| matches!(f, LexicalFrame::Namespace { inline: true, .. })).count()
    };
    if inline_count(&src.1) != inline_count(&dst.1) {
        return Some(LexicalContextComponent::InlineNamespace);
    }
    let unnamed_count = |v: &[LexicalFrame]| {
        v.iter().filter(|f| matches!(f, LexicalFrame::Namespace { unnamed: true, .. })).count()
    };
    if unnamed_count(&src.1) != unnamed_count(&dst.1) {
        return Some(LexicalContextComponent::UnnamedNamespace);
    }
    if ns_attrs_of_chain(&src.1) != ns_attrs_of_chain(&dst.1) {
        return Some(LexicalContextComponent::NamespaceAttributes);
    }
    // Same counts in different nesting order (e.g. `export` inside vs outside
    // `extern "C"` or differing non-namespace enclosing scope).
    for (a, b) in src.1.iter().zip(dst.1.iter()) {
        if a != b {
            return Some(match (a, b) {
                (LexicalFrame::Export, _) | (_, LexicalFrame::Export) => {
                    LexicalContextComponent::Export
                }
                (LexicalFrame::LinkageSpec { .. }, _) | (_, LexicalFrame::LinkageSpec { .. }) => {
                    LexicalContextComponent::LinkageSpec
                }
                (LexicalFrame::Namespace { .. }, _) | (_, LexicalFrame::Namespace { .. }) => {
                    LexicalContextComponent::NamespaceAttributes
                }
                (LexicalFrame::OtherScope(_), _) => LexicalContextComponent::EnclosingScope,
            });
        }
    }
    Some(LexicalContextComponent::EnclosingScope)
}

/// Enumerates every active (lexed) file-range base `Loc` in `sm` grouped by
/// [`FileIdentity`]. For included headers, skips the unlexed buffer-own range
/// (`!sm.include_loc(lo).is_valid()`) so only real inclusion instances (plus
/// the main file's own range) are returned.
fn file_range_bases_in_sm(
    sm: &SourceManager,
    main_file: Option<FileId>,
) -> BTreeMap<FileIdentity, Vec<Loc>> {
    let id_map = build_file_id_map(sm);
    let mut active: BTreeMap<FileIdentity, Vec<Loc>> = BTreeMap::new();
    let mut fallback: BTreeMap<FileIdentity, Vec<Loc>> = BTreeMap::new();
    let limit = sm.file_loc_space_used();
    let mut cur: u64 = 1;
    while cur < limit {
        let Ok(loc_raw) = u32::try_from(cur) else {
            break;
        };
        let probe = Loc::from_raw(loc_raw);
        let Some((lo, hi)) = sm.entry_bounds(probe) else {
            cur += 1;
            continue;
        };
        if let Some((fid, _)) = sm.offset_of(lo)
            && let Some(ident) = id_map.get(&fid)
        {
            if Some(fid) == main_file || sm.include_loc(lo).is_valid() {
                active.entry(ident.clone()).or_default().push(lo);
            } else {
                fallback.entry(ident.clone()).or_default().push(lo);
            }
        }
        cur = u64::from(hi.to_raw()) + 1;
    }
    for (ident, locs) in fallback {
        active.entry(ident).or_insert(locs);
    }
    active
}

/// Collects declarations with an extent falling inside `(file, [start, end])`,
/// returning `(DeclId, start_offset, DeclKind, optional_ident_name)`.
fn decls_in_file_span(
    ast: &Ast,
    sm: &SourceManager,
    id_map: &BTreeMap<FileId, FileIdentity>,
    target_file: &FileIdentity,
    start: u32,
    end: u32,
) -> Vec<(DeclId, u32, DeclKind, Option<String>)> {
    let mut out = Vec::new();
    for d in ast.decls.ids() {
        let Ok(fr) = ast.decl_extents.decl_file_range(d, sm) else {
            continue;
        };
        if id_map.get(&fr.file) != Some(target_file) {
            continue;
        }
        if fr.start >= start && fr.end <= end {
            let n = ast.decls.get(d);
            let name = n.name().as_ident().map(|s| ast.symbols().as_str(s).to_owned());
            out.push((d, fr.start, n.kind(), name));
        }
    }
    out
}

/// Enforces Rules **A-chain**, **A-inert**, and **A-equal** (plus system-header
/// region equality) across every moved declaration and every edit span
/// (spec/ast.md §4.3.3).
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    reason = "cohesive A-chain + A-inert + A-equal certification over moved declarations (P vs P')"
)]
fn check_moved_ambient_and_lexical(
    p_ast: &Ast,
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    fe_prime: &FrontEnd<'_, '_>,
    resolved_edits: &[ResolvedFileEdit],
    edited_meta: &BTreeMap<FileIdentity, EditedFileMeta>,
    moves: &[ResolvedMove],
) -> Result<(), ExactPathError> {
    let p_id_map = build_file_id_map(p_sm);
    let pp_id_map = build_file_id_map(fe_prime.sm);

    // Rule A-inert (non-DeclId mutations such as dropped `typedef __float128 _Float128;`):
    // if an edit's removed span in P or inserted span in P' contains a recorded
    // declaration-driven ambient mutation, refuse immediately.
    for &(loc, field) in &p_config.ambient_log.decl_mutations {
        if let Some((fid, off)) = p_sm.offset_of(loc)
            && let Some(ident) = p_id_map.get(&fid)
        {
            for re in resolved_edits {
                if &re.file == ident
                    && re.replacements.iter().any(|r| r.start <= off && off < r.end)
                {
                    return Err(ExactPathError::InvalidMove {
                        decl: moves.first().map_or(p_ast.tu, |m| m.decl),
                        reason: InvalidMoveReason::MovedDeclChangesAmbientState { field },
                        detail: format!(
                            "edited span removes a declaration that mutates ambient state `{field}`"
                        ),
                    });
                }
            }
        }
    }
    for &(loc, field) in &fe_prime.ambient_log.decl_mutations {
        if let Some((fid, off)) = fe_prime.sm.offset_of(loc)
            && let Some(ident) = pp_id_map.get(&fid)
            && let Some(meta) = edited_meta.get(ident)
            && meta.inserted_spans.iter().any(|&(s, e)| s <= off && off < e)
        {
            return Err(ExactPathError::InvalidMove {
                decl: moves.first().map_or(p_ast.tu, |m| m.decl),
                reason: InvalidMoveReason::MovedDeclChangesAmbientState { field },
                detail: format!(
                    "edited span inserts a declaration that mutates ambient state `{field}`"
                ),
            });
        }
    }

    if moves.is_empty() {
        return Ok(());
    }

    let pp_bases = file_range_bases_in_sm(fe_prime.sm, fe_prime.main_file);
    for m in moves {
        let Ok(orig_fr) = p_ast.decl_extents.decl_file_range(m.decl, p_sm) else {
            continue;
        };
        let Some(orig_file) = p_id_map.get(&orig_fr.file).cloned() else {
            continue;
        };
        let Some(ext) = p_ast.decl_extents.get(m.decl) else {
            continue;
        };
        let orig_loc = p_sm.expansion_loc(ext.full.lo);
        if !orig_loc.is_file() {
            continue;
        }

        // Check Rule A-inert for every declaration inside `m`'s source extent in P
        // and target extent in P', plus any non-DeclId decl_mutation inside them.
        let p_in_move =
            decls_in_file_span(p_ast, p_sm, &p_id_map, &orig_file, orig_fr.start, orig_fr.end);
        for &(pd, _, _, _) in &p_in_move {
            if let Some(field) = p_config.ambient_log.changed_by_decl(pd) {
                return Err(ExactPathError::InvalidMove {
                    decl: m.decl,
                    reason: InvalidMoveReason::MovedDeclChangesAmbientState { field },
                    detail: format!(
                        "moved declaration mutates ambient state `{field}` in P (Rule A-inert)"
                    ),
                });
            }
        }
        for &(loc, field) in &p_config.ambient_log.decl_mutations {
            if let Some((fid, off)) = p_sm.offset_of(loc)
                && p_id_map.get(&fid) == Some(&orig_file)
                && orig_fr.start <= off
                && off < orig_fr.end
            {
                return Err(ExactPathError::InvalidMove {
                    decl: m.decl,
                    reason: InvalidMoveReason::MovedDeclChangesAmbientState { field },
                    detail: format!(
                        "moved declaration contains a side effect mutating ambient state `{field}` in P (Rule A-inert)"
                    ),
                });
            }
        }

        let pp_in_move = decls_in_file_span(
            fe_prime.ast,
            fe_prime.sm,
            &pp_id_map,
            &m.target_file,
            m.target_start,
            m.target_end,
        );
        for &(ppd, _, _, _) in &pp_in_move {
            if let Some(field) = fe_prime.ambient_log.changed_by_decl(ppd) {
                return Err(ExactPathError::InvalidMove {
                    decl: m.decl,
                    reason: InvalidMoveReason::MovedDeclChangesAmbientState { field },
                    detail: format!(
                        "moved declaration mutates ambient state `{field}` in P' (Rule A-inert)"
                    ),
                });
            }
        }
        for &(loc, field) in &fe_prime.ambient_log.decl_mutations {
            if let Some((fid, off)) = fe_prime.sm.offset_of(loc)
                && pp_id_map.get(&fid) == Some(&m.target_file)
                && m.target_start <= off
                && off < m.target_end
            {
                return Err(ExactPathError::InvalidMove {
                    decl: m.decl,
                    reason: InvalidMoveReason::MovedDeclChangesAmbientState { field },
                    detail: format!(
                        "moved declaration contains a side effect mutating ambient state `{field}` in P' (Rule A-inert)"
                    ),
                });
            }
        }

        // Locate primary counterpart `d'` in `P'` inside the moved target span.
        let p_kind = p_ast.decls.get(m.decl).kind();
        let p_name =
            p_ast.decls.get(m.decl).name().as_ident().map(|s| p_ast.symbols().as_str(s).to_owned());
        let primary_pp = pp_in_move
            .iter()
            .filter(|&&(_, _, k, ref nm)| k == p_kind && nm == &p_name)
            .min_by_key(|&&(_, s, _, _)| s.saturating_sub(m.target_start))
            .map(|&(d, _, _, _)| d);

        // Rule A-chain: compare enclosing lexical context chain (plain
        // namespace names erased) + TU module region.
        if let Some(pp_decl) = primary_pp {
            let src_chain = build_lexical_chain(p_ast, &p_config.ambient_log, m.decl);
            let dst_chain = build_lexical_chain(fe_prime.ast, fe_prime.ambient_log, pp_decl);
            if let Some(component) = first_lexical_diff(&src_chain, &dst_chain) {
                return Err(ExactPathError::InvalidMove {
                    decl: m.decl,
                    reason: InvalidMoveReason::LexicalContextMismatch { component },
                    detail: format!(
                        "enclosing lexical context `{component}` differs between source ({src_chain:?}) and destination ({dst_chain:?})"
                    ),
                });
            }
        }

        // Region flag treated as ambient (spec/ast.md §4.3.3): system-header status.
        let orig_sys = p_sm.is_in_system_header(orig_loc);
        if let Some(bases) = pp_bases.get(&m.target_file) {
            for &base in bases {
                let Some(target_loc) = fe_prime.sm.loc_in_range_of(base, m.target_start) else {
                    continue;
                };
                let target_sys = fe_prime.sm.is_in_system_header(target_loc);
                if orig_sys != target_sys {
                    return Err(ExactPathError::InvalidMove {
                        decl: m.decl,
                        reason: InvalidMoveReason::AmbientStateMismatch {
                            field: AmbientField::SystemHeader,
                        },
                        detail: format!(
                            "system-header state differs between moved declaration's source ({orig_sys}) and destination ({target_sys})"
                        ),
                    });
                }
            }
        }

        // Rule A-equal: compare entry ambient-state sequences for the moved
        // declaration (and every matched nested declaration inside the move).
        if let Some(pp_decl) = primary_pp {
            compare_ambient_sequences(
                m.decl,
                m.decl,
                pp_decl,
                &p_config.ambient_log,
                fe_prime.ambient_log,
            )?;
        }
        for &(pd, p_start, k, ref nm) in &p_in_move {
            if pd == m.decl {
                continue;
            }
            let rel = p_start.saturating_sub(orig_fr.start);
            if let Some(&(ppd, _, _, _)) = pp_in_move.iter().find(|&&(_, s, pk, ref pnm)| {
                pk == k && pnm == nm && s.saturating_sub(m.target_start) == rel
            }) {
                compare_ambient_sequences(
                    m.decl,
                    pd,
                    ppd,
                    &p_config.ambient_log,
                    fe_prime.ambient_log,
                )?;
            }
        }
    }
    Ok(())
}

#[allow(clippy::similar_names, reason = "paired P (src) and P' (dst) ambient logs")]
fn compare_ambient_sequences(
    moved_decl: DeclId,
    p_decl: DeclId,
    pp_decl: DeclId,
    p_log: &AmbientLog,
    pp_log: &AmbientLog,
) -> Result<(), ExactPathError> {
    let p_seq = p_log.entry_sequence(p_decl);
    let pp_seq = pp_log.entry_sequence(pp_decl);
    let len = p_seq.len().max(pp_seq.len());
    for i in 0..len {
        let p_snap = p_seq.get(i).map_or_else(|| p_seq[0].1, |x| x.1);
        let pp_snap = pp_seq.get(i).map_or_else(|| pp_seq[0].1, |x| x.1);
        if let Some(field) = p_snap.first_diff(pp_snap) {
            return Err(ExactPathError::InvalidMove {
                decl: moved_decl,
                reason: InvalidMoveReason::AmbientStateMismatch { field },
                detail: format!(
                    "ambient state `{field}` differs at declaration entry #{i} between P and P'"
                ),
            });
        }
    }
    Ok(())
}

/// Collects every identifier declared by `root` or any nested declaration
/// transitively contained in `root`'s lexical/semantic context chain in `ast`.
fn declared_ident_names_in_subtree(ast: &Ast, root: DeclId) -> BTreeSet<String> {
    let mut owned: BTreeSet<DeclId> = BTreeSet::new();
    owned.insert(root);
    let mut names = BTreeSet::new();
    if let Some(sym) = ast.decls.get(root).name().as_ident() {
        names.insert(ast.symbols().as_str(sym).to_owned());
    }
    // Single pass: check whether any decl's ancestor chain reaches `root`.
    for d in ast.decls.ids() {
        if d == root {
            continue;
        }
        let mut cur = ast.decls.get(d).ctx();
        while let Some(c) = cur {
            if owned.contains(&c) {
                owned.insert(d);
                if let Some(sym) = ast.decls.get(d).name().as_ident() {
                    names.insert(ast.symbols().as_str(sym).to_owned());
                }
                break;
            }
            if c == ast.tu {
                break;
            }
            cur = ast.decls.get(c).ctx();
        }
    }
    names
}

/// Returns the first `ORDERED` pragma whose expansion location lies within
/// `[start, end)` of `file` in `sm`.
fn find_ordered_pragma_in_span<'a>(
    pragmas: &'a [OrderedPragmaEvent],
    sm: &SourceManager,
    file_ids: &BTreeMap<FileId, FileIdentity>,
    file: &FileIdentity,
    start: u32,
    end: u32,
) -> Option<&'a OrderedPragmaEvent> {
    pragmas.iter().find(|ev| {
        sm.offset_of(ev.loc)
            .is_some_and(|(fid, off)| file_ids.get(&fid) == Some(file) && start <= off && off < end)
    })
}

fn ordered_pragma_conflict(
    decl: DeclId,
    ev: &OrderedPragmaEvent,
    detail: String,
) -> ExactPathError {
    ExactPathError::InvalidMove {
        decl,
        reason: InvalidMoveReason::OrderedPragmaConflict {
            pragma: ev.kind.as_str(),
            targets: ev.targets.clone(),
        },
        detail,
    }
}

fn check_ordered_pragma_containment(
    p_ast: &Ast,
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    fe_prime: &FrontEnd<'_, '_>,
    orig_file_ids: &BTreeMap<FileId, FileIdentity>,
    edited_file_ids: &BTreeMap<FileId, FileIdentity>,
    m: &ResolvedMove,
) -> Result<(), ExactPathError> {
    if let Ok(orig_fr) = p_ast.decl_extents.decl_file_range(m.decl, p_sm)
        && let Some(orig_file) = orig_file_ids.get(&orig_fr.file)
        && let Some(ev) = find_ordered_pragma_in_span(
            &p_config.ordered_pragmas,
            p_sm,
            orig_file_ids,
            orig_file,
            orig_fr.start,
            orig_fr.end,
        )
    {
        return Err(ordered_pragma_conflict(
            m.decl,
            ev,
            format!(
                "moved declaration contains #pragma {} ({:?}) in P",
                ev.kind.as_str(),
                ev.targets
            ),
        ));
    }
    if let Some(ev) = find_ordered_pragma_in_span(
        fe_prime.ordered_pragmas,
        fe_prime.sm,
        edited_file_ids,
        &m.target_file,
        m.target_start,
        m.target_end,
    ) {
        return Err(ordered_pragma_conflict(
            m.decl,
            ev,
            format!(
                "moved declaration contains #pragma {} ({:?}) in P'",
                ev.kind.as_str(),
                ev.targets
            ),
        ));
    }
    Ok(())
}

/// Refuses any [`MovedDecl`] if an `ORDERED` pragma (`#pragma weak`,
/// `#pragma redefine_extname`, or `#pragma unused` with any non-local target)
/// lies between source and target in TU translation order, lies inside the
/// moved declaration itself, or names an identifier that the moved declaration
/// declares.
fn check_moved_ordered_pragmas(
    p_ast: &Ast,
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    fe_prime: &FrontEnd<'_, '_>,
    moves: &[ResolvedMove],
) -> Result<(), ExactPathError> {
    if moves.is_empty()
        || (p_config.ordered_pragmas.is_empty() && fe_prime.ordered_pragmas.is_empty())
    {
        return Ok(());
    }
    let orig_file_ids = build_file_id_map(p_sm);
    let edited_file_ids = build_file_id_map(fe_prime.sm);
    let pp_bases = file_range_bases_in_sm(fe_prime.sm, fe_prime.main_file);
    for m in moves {
        let declared = declared_ident_names_in_subtree(p_ast, m.decl);
        for ev in p_config.ordered_pragmas.iter().chain(fe_prime.ordered_pragmas.iter()) {
            if ev.targets.iter().any(|t| declared.contains(t)) {
                return Err(ordered_pragma_conflict(
                    m.decl,
                    ev,
                    format!(
                        "moved declaration declares an identifier named by #pragma {} ({:?})",
                        ev.kind.as_str(),
                        ev.targets
                    ),
                ));
            }
        }
        check_ordered_pragma_containment(
            p_ast,
            p_sm,
            p_config,
            fe_prime,
            &orig_file_ids,
            &edited_file_ids,
            m,
        )?;
        if p_config.ordered_pragmas.len() != fe_prime.ordered_pragmas.len() {
            let ev = p_config
                .ordered_pragmas
                .first()
                .or_else(|| fe_prime.ordered_pragmas.first())
                .expect("non-empty checked above");
            return Err(ordered_pragma_conflict(
                m.decl,
                ev,
                format!(
                    "ordered pragma count differed between P ({}) and P' ({})",
                    p_config.ordered_pragmas.len(),
                    fe_prime.ordered_pragmas.len()
                ),
            ));
        }
        let Some(ext) = p_ast.decl_extents.get(m.decl) else {
            continue;
        };
        let orig_loc = p_sm.expansion_loc(ext.full.lo);
        if !orig_loc.is_file() {
            continue;
        }
        let Some(bases) = pp_bases.get(&m.target_file) else {
            continue;
        };
        for &base in bases {
            let Some(target_loc) = fe_prime.sm.loc_in_range_of(base, m.target_start) else {
                continue;
            };
            for (p_ev, pp_ev) in
                p_config.ordered_pragmas.iter().zip(fe_prime.ordered_pragmas.iter())
            {
                let was_before = is_before_in_tu(p_sm, p_ev.loc, orig_loc);
                let now_before = is_before_in_tu(fe_prime.sm, pp_ev.loc, target_loc);
                if was_before != now_before {
                    return Err(ordered_pragma_conflict(
                        m.decl,
                        p_ev,
                        format!(
                            "moved declaration crossed #pragma {} ({:?}) in translation-unit order",
                            p_ev.kind.as_str(),
                            p_ev.targets
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}

fn lex_options_from_config(p_config: &ExactPathConfig) -> LexOptions {
    let mut opts = LexOptions::new(p_config.parse.std);
    opts.c = p_config.parse.c;
    opts.gnu = p_config.parse.gnu;
    if let Some(t) = p_config.trigraphs {
        opts.trigraphs = t;
    }
    if let Some(d) = p_config.dollars {
        opts.dollar_in_identifiers = d;
    }
    opts.keep_comments = false;
    opts.reflection = p_config.parse.reflection;
    opts
}

/// Lexes `[start, end)` in `file` with Kiln's real lexer (ignoring comments
/// and string/char literals) and returns `(ident, byte_offset)` pairs.
fn lex_identifiers_in_slice(
    sm: &SourceManager,
    file: FileId,
    base: Loc,
    start: u32,
    end: u32,
    lex_opts: LexOptions,
) -> Vec<(String, u32)> {
    let interner = Interner::new();
    let mut lx = Lexer::new_in_range(sm, &interner, file, start..end, base, lex_opts);
    let mut out = Vec::new();
    loop {
        let tok = lx.next();
        match tok.kind {
            TokKind::Eof => break,
            TokKind::Identifier(sym) => {
                let off = sm.offset_of(tok.span.lo).map_or(start, |(_, o)| o);
                out.push((interner.as_str(sym).to_owned(), off));
            }
            _ => {}
        }
    }
    out
}

/// Active macro binding of an identifier immediately before `loc` in TU order.
fn macro_binding_at(
    sm: &SourceManager,
    events: Option<&[CompactMacroEvent]>,
    loc: Loc,
) -> MacroBindingState {
    let Some(events) = events else {
        return MacroBindingState::Undefined;
    };
    let mut active = MacroBindingState::Undefined;
    for ev in events {
        if !ev.loc.is_valid() || is_before_in_tu(sm, ev.loc, loc) {
            active = ev.to_binding_state();
        }
    }
    active
}

fn collect_macro_uses_in_range(
    uses: &MacroUsesMap,
    names: &[String],
    file: &FileIdentity,
    start: u32,
    end: u32,
    out: &mut BTreeSet<String>,
) {
    let Some(slice) = uses.get(file) else {
        return;
    };
    let lo = slice.partition_point(|&(off, _)| off < start);
    for &(off, name_idx) in &slice[lo..] {
        if off >= end {
            break;
        }
        if let Some(name) = names.get(name_idx as usize) {
            out.insert(name.clone());
        }
    }
}

/// Rule S-state: active `#pragma clang diagnostic` / `#pragma GCC diagnostic`
/// severity mapping must match between source in `P` and destination in `P'`
/// for every moved declaration (spec/ast.md §4.3.3).
fn check_moved_diag_state(
    p_ast: &Ast,
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    fe_prime: &FrontEnd<'_, '_>,
    moves: &[ResolvedMove],
) -> Result<(), ExactPathError> {
    if moves.is_empty()
        || (p_config.diag_pragma_points.is_empty()
            && fe_prime.diags.pragma_state_digest_points().is_empty())
    {
        return Ok(());
    }
    let pp_bases = file_range_bases_in_sm(fe_prime.sm, fe_prime.main_file);
    for m in moves {
        let Some(ext) = p_ast.decl_extents.get(m.decl) else {
            continue;
        };
        let orig_loc = p_sm.expansion_loc(ext.full.lo);
        if !orig_loc.is_file() {
            continue;
        }
        let src_digest =
            kiln_diag::pragma_state_digest_at_in(p_sm, &p_config.diag_pragma_points, orig_loc);
        let Some(bases) = pp_bases.get(&m.target_file) else {
            continue;
        };
        for &base in bases {
            let Some(target_loc) = fe_prime.sm.loc_in_range_of(base, m.target_start) else {
                continue;
            };
            let dst_digest = fe_prime.diags.pragma_state_digest_at(target_loc);
            if src_digest != dst_digest {
                return Err(ExactPathError::InvalidMove {
                    decl: m.decl,
                    reason: InvalidMoveReason::DiagnosticStateMismatch,
                    detail: "active #pragma diagnostic severity mapping differs between moved declaration's source and destination (Rule S-state)".to_owned(),
                });
            }
        }
    }
    Ok(())
}

fn coord_kind_to_note_kind(kind: CoordinateBuiltinKind) -> Option<LineFileMacroKind> {
    match kind {
        CoordinateBuiltinKind::Line => Some(LineFileMacroKind::Line),
        CoordinateBuiltinKind::File | CoordinateBuiltinKind::FileName => {
            Some(LineFileMacroKind::File)
        }
        CoordinateBuiltinKind::BaseFile => Some(LineFileMacroKind::BaseFile),
        CoordinateBuiltinKind::IncludeLevel => None,
    }
}

fn file_basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn mapped_replacement_span(reps: &[TextReplacement], rep_idx: usize) -> (u32, u32) {
    let mut delta: i64 = 0;
    for (idx, r) in reps.iter().enumerate() {
        let new_start = u32::try_from(i64::from(r.start) + delta).unwrap_or(u32::MAX);
        let ins_len = u32::try_from(r.text.len()).unwrap_or(u32::MAX);
        let new_end = new_start.saturating_add(ins_len);
        if idx == rep_idx {
            return (new_start, new_end);
        }
        delta += (r.text.len() as i64) - i64::from(r.end - r.start);
    }
    (0, 0)
}

fn include_depth_of(sm: &SourceManager, mut loc: Loc) -> u32 {
    let mut depth = 0u32;
    loop {
        let inc = sm.include_loc(loc);
        if !inc.is_valid() {
            return depth;
        }
        depth += 1;
        loc = inc;
    }
}

fn inclusion_index_of(
    bases: &BTreeMap<FileIdentity, Vec<Loc>>,
    sm: &SourceManager,
    file: &FileIdentity,
    exp_loc: Loc,
) -> usize {
    let Some((lo, _)) = sm.entry_bounds(exp_loc) else {
        return 0;
    };
    bases.get(file).and_then(|v| v.iter().position(|&b| b == lo)).unwrap_or(0)
}

fn enclosing_kept_decl_in_p(
    p_ast: &Ast,
    p_sm: &SourceManager,
    p_id_map: &BTreeMap<FileId, FileIdentity>,
    cache: &mut BTreeMap<FileIdentity, Vec<(u32, u32, DeclId, bool)>>,
    file: &FileIdentity,
    offset: u32,
) -> DeclId {
    let entries = cache.entry(file.clone()).or_insert_with(|| {
        let mut v = Vec::new();
        for d in p_ast.decls.ids() {
            let kind = p_ast.decls.get(d).kind();
            if matches!(
                kind,
                DeclKind::TranslationUnit
                    | DeclKind::Namespace
                    | DeclKind::LinkageSpec
                    | DeclKind::Export
            ) {
                continue;
            }
            let Ok(fr) = p_ast.decl_extents.decl_file_range(d, p_sm) else {
                continue;
            };
            if p_id_map.get(&fr.file) != Some(file) {
                continue;
            }
            let is_top_level = p_ast.decls.lexical_ctx(d).is_none_or(|parent| {
                matches!(
                    p_ast.decls.get(parent).kind(),
                    DeclKind::TranslationUnit
                        | DeclKind::Namespace
                        | DeclKind::LinkageSpec
                        | DeclKind::Export
                )
            });
            v.push((fr.start, fr.end, d, is_top_level));
        }
        v
    });
    // Prefer the innermost namespace-scope (top-level) declaration containing
    // `offset`, falling back to any innermost non-namespace declaration, then TU.
    let mut best_top: Option<(u32, DeclId)> = None;
    let mut best_any: Option<(u32, DeclId)> = None;
    for &(s, e, d, top) in entries.iter() {
        if s <= offset && offset < e {
            let len = e - s;
            if top && best_top.is_none_or(|(bl, _)| len < bl) {
                best_top = Some((len, d));
            }
            if best_any.is_none_or(|(bl, _)| len < bl) {
                best_any = Some((len, d));
            }
        }
    }
    best_top.or(best_any).map_or(p_ast.tu, |(_, d)| d)
}

#[derive(Default)]
struct KeptShiftAcc {
    display_path: PathBuf,
    uses: u32,
    decls: BTreeSet<DeclId>,
    samples: Vec<(u32, u32)>,
}

impl KeptShiftAcc {
    fn record(&mut self, decl: DeclId, line: u32, col: u32) {
        self.uses = self.uses.saturating_add(1);
        self.decls.insert(decl);
        if self.samples.len() < 5 {
            self.samples.push((line, col));
        }
    }
}

struct MoveInfo {
    decl: DeclId,
    orig_file: FileIdentity,
    orig_start: u32,
    orig_end: u32,
    orig_loc: Loc,
    orig_bounds: Option<(Loc, Loc)>,
    orig_fid: FileId,
    target_file: FileIdentity,
    target_start: u32,
    target_end: u32,
}

/// Deny-by-default macro-environment, `__COUNTER__`, and Rule C (C-pp + C-sema)
/// coordinate verification across moved and kept declarations.
#[allow(
    clippy::too_many_lines,
    clippy::similar_names,
    reason = "cohesive macro-env, __COUNTER__, and Rule C coordinate pass (P vs P')"
)]
fn check_moved_macro_env_and_coords(
    p_ast: &Ast,
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    fe_prime: &FrontEnd<'_, '_>,
    resolved_edits: &[ResolvedFileEdit],
    moves: &[ResolvedMove],
) -> Result<(Vec<MovedLineFileNote>, Vec<KeptLineShift>, u64), ExactPathError> {
    let coordinate_read_count =
        (p_config.pp_coord_uses.len() as u64).saturating_add(p_config.sema_pos_reads.len() as u64);
    let (pp_counter_uses, pp_coord_uses) = collect_builtin_macro_uses(fe_prime);
    let pp_pos_reads = collect_sema_pos_reads(fe_prime);

    let edit_reps: BTreeMap<&FileIdentity, &[TextReplacement]> =
        resolved_edits.iter().map(|re| (&re.file, re.replacements.as_slice())).collect();

    // Pure in-place edit `__COUNTER__` check (even when `moves` is empty):
    // refuse ONLY when count or mapped order changes (in-place opening rename
    // stays `Ok`).
    if moves.is_empty() && (!p_config.counter_uses.is_empty() || !pp_counter_uses.is_empty()) {
        if p_config.counter_uses.len() != pp_counter_uses.len() {
            let u = p_config
                .counter_uses
                .first()
                .or_else(|| pp_counter_uses.first())
                .expect("differing lengths implies non-empty");
            return Err(ExactPathError::InvalidMove {
                decl: p_ast.tu,
                reason: InvalidMoveReason::CounterConflict {
                    use_file: u.display_path.clone(),
                    use_offset: u.offset,
                    kind: CounterConflictKind::CrossedKeptUse,
                },
                detail: format!(
                    "__COUNTER__ expansion count differed between P ({}) and P' ({})",
                    p_config.counter_uses.len(),
                    pp_counter_uses.len()
                ),
            });
        }
        for (pu, ppu) in p_config.counter_uses.iter().zip(pp_counter_uses.iter()) {
            let same_file = pu.file == ppu.file;
            let mapped_ok = same_file
                && match edit_reps.get(&pu.file) {
                    None => pu.offset == ppu.offset,
                    Some(&reps) => {
                        let in_rep = reps.iter().any(|r| r.start <= pu.offset && pu.offset < r.end);
                        in_rep || shift_directive_start(pu.offset, reps) == ppu.offset
                    }
                };
            if !mapped_ok {
                return Err(ExactPathError::InvalidMove {
                    decl: p_ast.tu,
                    reason: InvalidMoveReason::CounterConflict {
                        use_file: pu.display_path.clone(),
                        use_offset: pu.offset,
                        kind: CounterConflictKind::CrossedKeptUse,
                    },
                    detail: format!(
                        "__COUNTER__ expansion order or site changed at '{}':{}",
                        pu.display_path.display(),
                        pu.offset
                    ),
                });
            }
        }
    }

    let p_main_file = p_sm.file_ids().find(|&fid| {
        fe_prime
            .main_file
            .and_then(|mf| file_identity_in_sm(fe_prime.sm, mf))
            .is_some_and(|m_id| file_identity_in_sm(p_sm, fid).as_ref() == Some(&m_id))
    });
    let p_bases = file_range_bases_in_sm(p_sm, p_main_file);
    let pp_bases = file_range_bases_in_sm(fe_prime.sm, fe_prime.main_file);

    // Precompute moved declaration source extents in P so both moved and kept
    // coordinate attribution share exact membership.
    let mut move_infos: Vec<MoveInfo> = Vec::with_capacity(moves.len());
    for m in moves {
        let Ok(orig_fr) = p_ast.decl_extents.decl_file_range(m.decl, p_sm) else {
            continue;
        };
        let Some(orig_file) = file_identity_in_sm(p_sm, orig_fr.file) else {
            continue;
        };
        let Some(ext) = p_ast.decl_extents.get(m.decl) else {
            continue;
        };
        let orig_loc = p_sm.expansion_loc(ext.full.lo);
        if !orig_loc.is_file() {
            continue;
        }
        move_infos.push(MoveInfo {
            decl: m.decl,
            orig_file,
            orig_start: orig_fr.start,
            orig_end: orig_fr.end,
            orig_loc,
            orig_bounds: p_sm.entry_bounds(orig_loc),
            orig_fid: orig_fr.file,
            target_file: m.target_file.clone(),
            target_start: m.target_start,
            target_end: m.target_end,
        });
    }

    if !move_infos.is_empty() {
        let pp_macro_events = collect_macro_events(fe_prime);
        let (pp_macro_uses, pp_macro_use_names) = collect_macro_uses(fe_prime);
        let lex_opts = lex_options_from_config(p_config);

        for mi in &move_infos {
            let orig_display = raw_loaded_abs_path(p_sm, &fe_prime.args.work_dir, mi.orig_fid)
                .unwrap_or_else(|| PathBuf::from(p_sm.file_name(mi.orig_fid)));
            let orig_base = mi.orig_bounds.map_or(Loc::INVALID, |(lo, _)| lo);

            // 1. Refuse `__COUNTER__` expanded (directly or transitively) inside
            //    the moved declaration's original span in P or target span in P'.
            if let Some(u) = p_config.counter_uses.iter().find(|u| {
                u.file == mi.orig_file && mi.orig_start <= u.offset && u.offset < mi.orig_end
            }) {
                return Err(ExactPathError::InvalidMove {
                    decl: mi.decl,
                    reason: InvalidMoveReason::CounterConflict {
                        use_file: u.display_path.clone(),
                        use_offset: u.offset,
                        kind: CounterConflictKind::InMovedSpan,
                    },
                    detail: format!(
                        "moved declaration expands __COUNTER__ at '{}':{}",
                        u.display_path.display(),
                        u.offset
                    ),
                });
            }
            if let Some(u) = pp_counter_uses.iter().find(|u| {
                u.file == mi.target_file && mi.target_start <= u.offset && u.offset < mi.target_end
            }) {
                return Err(ExactPathError::InvalidMove {
                    decl: mi.decl,
                    reason: InvalidMoveReason::CounterConflict {
                        use_file: u.display_path.clone(),
                        use_offset: u.offset,
                        kind: CounterConflictKind::InMovedSpan,
                    },
                    detail: format!(
                        "moved declaration expands __COUNTER__ in P' at '{}':{}",
                        u.display_path.display(),
                        u.offset
                    ),
                });
            }

            // 2. Collect every identifier written in the moved declaration (real
            //    lexer, skipping comments & string/char literals) AND every macro
            //    expanded directly or transitively inside its source span in P or
            //    target span in P'.
            let mut idents: BTreeSet<String> = BTreeSet::new();
            for (id, off) in lex_identifiers_in_slice(
                p_sm,
                mi.orig_fid,
                orig_base,
                mi.orig_start,
                mi.orig_end,
                lex_opts,
            ) {
                if id == "__COUNTER__" {
                    return Err(ExactPathError::InvalidMove {
                        decl: mi.decl,
                        reason: InvalidMoveReason::CounterConflict {
                            use_file: orig_display.clone(),
                            use_offset: off,
                            kind: CounterConflictKind::InMovedSpan,
                        },
                        detail: format!(
                            "moved declaration names __COUNTER__ at '{}':{off}",
                            orig_display.display()
                        ),
                    });
                }
                idents.insert(id);
            }
            collect_macro_uses_in_range(
                &p_config.macro_uses,
                &p_config.macro_use_names,
                &mi.orig_file,
                mi.orig_start,
                mi.orig_end,
                &mut idents,
            );
            collect_macro_uses_in_range(
                &pp_macro_uses,
                &pp_macro_use_names,
                &mi.target_file,
                mi.target_start,
                mi.target_end,
                &mut idents,
            );

            let Some(bases) = pp_bases.get(&mi.target_file) else {
                continue;
            };
            for &base in bases {
                let Some(target_loc) = fe_prime.sm.loc_in_range_of(base, mi.target_start) else {
                    continue;
                };
                if let Some((target_fid, _)) = fe_prime.sm.offset_of(base) {
                    for (id, off) in lex_identifiers_in_slice(
                        fe_prime.sm,
                        target_fid,
                        base,
                        mi.target_start,
                        mi.target_end,
                        lex_opts,
                    ) {
                        if id == "__COUNTER__" {
                            let tdisp = raw_loaded_abs_path(
                                fe_prime.sm,
                                &fe_prime.args.work_dir,
                                target_fid,
                            )
                            .unwrap_or_else(|| PathBuf::from(fe_prime.sm.file_name(target_fid)));
                            return Err(ExactPathError::InvalidMove {
                                decl: mi.decl,
                                reason: InvalidMoveReason::CounterConflict {
                                    use_file: tdisp.clone(),
                                    use_offset: off,
                                    kind: CounterConflictKind::InMovedSpan,
                                },
                                detail: format!(
                                    "moved declaration target names __COUNTER__ at '{}':{off}",
                                    tdisp.display()
                                ),
                            });
                        }
                        idents.insert(id);
                    }
                }

                // 3. Refuse if any kept `__COUNTER__` expansion lies strictly
                //    between source and destination in TU translation order.
                if p_config.counter_uses.len() != pp_counter_uses.len() {
                    let u = p_config
                        .counter_uses
                        .first()
                        .or_else(|| pp_counter_uses.first())
                        .expect("differing lengths implies at least one is non-empty");
                    return Err(ExactPathError::InvalidMove {
                        decl: mi.decl,
                        reason: InvalidMoveReason::CounterConflict {
                            use_file: u.display_path.clone(),
                            use_offset: u.offset,
                            kind: CounterConflictKind::CrossedKeptUse,
                        },
                        detail: format!(
                            "__COUNTER__ expansion count differed between P ({}) and P' ({})",
                            p_config.counter_uses.len(),
                            pp_counter_uses.len()
                        ),
                    });
                }
                for (pu, ppu) in p_config.counter_uses.iter().zip(pp_counter_uses.iter()) {
                    let was_before = is_before_in_tu(p_sm, pu.exp_loc, mi.orig_loc);
                    let now_before = is_before_in_tu(fe_prime.sm, ppu.exp_loc, target_loc);
                    if was_before != now_before {
                        return Err(ExactPathError::InvalidMove {
                            decl: mi.decl,
                            reason: InvalidMoveReason::CounterConflict {
                                use_file: pu.display_path.clone(),
                                use_offset: pu.offset,
                                kind: CounterConflictKind::CrossedKeptUse,
                            },
                            detail: format!(
                                "moved declaration crossed kept __COUNTER__ expansion at '{}':{}",
                                pu.display_path.display(),
                                pu.offset
                            ),
                        });
                    }
                }

                // 4. For every identifier (direct OR transitively expanded,
                //    including function-like macros without `(`), verify identical
                //    active macro binding at source in P vs destination in P'.
                for id in &idents {
                    let old_events = p_config.macro_events.get(id).map(Vec::as_slice);
                    let new_events = pp_macro_events.get(id).map(Vec::as_slice);
                    if old_events.is_none() && new_events.is_none() {
                        continue;
                    }
                    let src_binding = macro_binding_at(p_sm, old_events, mi.orig_loc);
                    let dst_binding = macro_binding_at(fe_prime.sm, new_events, target_loc);
                    if !src_binding.same_binding(&dst_binding) {
                        return Err(ExactPathError::InvalidMove {
                            decl: mi.decl,
                            reason: InvalidMoveReason::MacroBindingMismatch(Box::new(
                                MacroBindingMismatch {
                                    ident: id.clone(),
                                    source: src_binding.clone(),
                                    target: dst_binding.clone(),
                                },
                            )),
                            detail: format!(
                                "macro binding for '{id}' differs between moved declaration's source ({src_binding:?}) and destination ({dst_binding:?})"
                            ),
                        });
                    }
                }
            }
        }
    }

    // 5. Rule C (C-pp + C-sema): evaluate all coordinate reads on P and P'.
    //    - Changed `__INCLUDE_LEVEL__` -> refuse `BuiltinValueChanged { IncludeLevel }`.
    //    - Changed moved-decl coordinate reads -> closed counted `MovedLineFileNote`.
    //    - Changed kept-decl coordinate reads -> per-file `KeptLineShift`.
    if coordinate_read_count == 0 && pp_coord_uses.is_empty() && pp_pos_reads.is_empty() {
        return Ok((Vec::new(), Vec::new(), 0));
    }

    let mut notes_map: BTreeMap<(DeclId, LineFileMacroKind), u32> = BTreeMap::new();
    let mut kept_acc: BTreeMap<FileIdentity, KeptShiftAcc> = BTreeMap::new();
    let p_id_map = build_file_id_map(p_sm);
    let mut kept_decl_cache: BTreeMap<FileIdentity, Vec<(u32, u32, DeclId, bool)>> =
        BTreeMap::new();

    // 5a. Moved declarations: PP coordinate builtins + Sema coordinate reads.
    for mi in &move_infos {
        let p_pp: Vec<&PortableCoordUse> = p_config
            .pp_coord_uses
            .iter()
            .filter(|u| {
                u.file == mi.orig_file
                    && mi.orig_start <= u.offset
                    && u.offset < mi.orig_end
                    && p_sm.entry_bounds(u.exp_loc) == mi.orig_bounds
            })
            .collect();
        let p_sema: Vec<&PortablePosRead> = p_config
            .sema_pos_reads
            .iter()
            .filter(|r| {
                r.file == mi.orig_file
                    && mi.orig_start <= r.offset
                    && r.offset < mi.orig_end
                    && p_sm.entry_bounds(r.exp_loc) == mi.orig_bounds
            })
            .collect();
        if p_pp.is_empty() && p_sema.is_empty() {
            continue;
        }
        let Some(bases) = pp_bases.get(&mi.target_file) else {
            continue;
        };
        // Check all target inclusion instances for `__INCLUDE_LEVEL__` refusal,
        // and count changed notes against the primary (first) target instance
        // so repeated header inclusions don't double-count the same move.
        for (inst_idx, &base) in bases.iter().enumerate() {
            let target_bounds = fe_prime.sm.entry_bounds(base);
            let target_loc = fe_prime.sm.loc_in_range_of(base, mi.target_start);

            // PP coordinate builtins inside this moved declaration.
            let pp_pp: Vec<&PortableCoordUse> = pp_coord_uses
                .iter()
                .filter(|u| {
                    u.file == mi.target_file
                        && mi.target_start <= u.offset
                        && u.offset < mi.target_end
                        && fe_prime.sm.entry_bounds(u.exp_loc) == target_bounds
                })
                .collect();
            let mut p_by_kind: BTreeMap<CoordinateBuiltinKind, Vec<&PortableCoordUse>> =
                BTreeMap::new();
            for &u in &p_pp {
                p_by_kind.entry(u.kind).or_default().push(u);
            }
            let mut pp_by_kind: BTreeMap<CoordinateBuiltinKind, Vec<&PortableCoordUse>> =
                BTreeMap::new();
            for &u in &pp_pp {
                pp_by_kind.entry(u.kind).or_default().push(u);
            }
            for (kind, p_list) in &p_by_kind {
                let pp_list = pp_by_kind.get(kind).map_or(&[][..], Vec::as_slice);
                for (i, pu) in p_list.iter().enumerate() {
                    let changed = match pp_list.get(i) {
                        Some(ppu) => pu.value_digest != ppu.value_digest,
                        None => match kind {
                            CoordinateBuiltinKind::IncludeLevel => target_loc.is_some_and(|tloc| {
                                include_depth_of(p_sm, pu.exp_loc)
                                    != include_depth_of(fe_prime.sm, tloc)
                            }),
                            _ => true,
                        },
                    };
                    if !changed {
                        continue;
                    }
                    if *kind == CoordinateBuiltinKind::IncludeLevel {
                        return Err(ExactPathError::InvalidMove {
                            decl: mi.decl,
                            reason: InvalidMoveReason::BuiltinValueChanged {
                                builtin: PositionBuiltin::IncludeLevel,
                            },
                            detail: format!(
                                "__INCLUDE_LEVEL__ changed for moved declaration at '{}':{} (p_digest={:#x}, pp={:?}, p_depth={}, pp_depth={:?}) (Rule C-pp)",
                                pu.display_path.display(),
                                pu.offset,
                                pu.value_digest,
                                pp_list.get(i).map(|u| (u.offset, u.value_digest)),
                                include_depth_of(p_sm, pu.exp_loc),
                                target_loc.map(|tloc| include_depth_of(fe_prime.sm, tloc))
                            ),
                        });
                    }
                    if inst_idx == 0
                        && let Some(nk) = coord_kind_to_note_kind(*kind)
                    {
                        *notes_map.entry((mi.decl, nk)).or_insert(0) += 1;
                    }
                }
            }

            // Sema coordinate reads inside this moved declaration (counted on
            // first target instance).
            if inst_idx == 0 && !p_sema.is_empty() {
                let pp_sema: Vec<&PortablePosRead> = pp_pos_reads
                    .iter()
                    .filter(|r| {
                        r.file == mi.target_file
                            && mi.target_start <= r.offset
                            && r.offset < mi.target_end
                            && fe_prime.sm.entry_bounds(r.exp_loc) == target_bounds
                    })
                    .collect();
                let mut p_by_ch: BTreeMap<PosChannel, Vec<&PortablePosRead>> = BTreeMap::new();
                for &r in &p_sema {
                    p_by_ch.entry(r.channel).or_default().push(r);
                }
                let mut pp_by_ch: BTreeMap<PosChannel, Vec<&PortablePosRead>> = BTreeMap::new();
                for &r in &pp_sema {
                    pp_by_ch.entry(r.channel).or_default().push(r);
                }
                for (ch, p_list) in &p_by_ch {
                    let pp_list = pp_by_ch.get(ch).map_or(&[][..], Vec::as_slice);
                    for (i, pr) in p_list.iter().enumerate() {
                        let (pp_file, pp_line, pp_col) = if let Some(ppr) = pp_list.get(i) {
                            (ppr.presumed_file.as_str(), ppr.presumed_line, ppr.presumed_col)
                        } else {
                            let rel = pr.offset.saturating_sub(mi.orig_start);
                            let tlen = mi.target_end.saturating_sub(mi.target_start);
                            let mapped_off =
                                mi.target_start.saturating_add(rel.min(tlen.saturating_sub(1)));
                            let fallback = fe_prime
                                .sm
                                .loc_in_range_of(base, mapped_off)
                                .and_then(|loc| {
                                    fe_prime.sm.builtin_presumed_line_col(loc).map(|p| {
                                        (
                                            fe_prime.sm.remap_macro_path(
                                                &fe_prime.sm.builtin_presumed_file_name(&p, loc),
                                            ),
                                            p.line,
                                            p.col,
                                        )
                                    })
                                })
                                .unwrap_or_else(|| (String::new(), 0, 0));
                            record_sema_moved_diff(
                                mi.decl,
                                *ch,
                                pr,
                                &fallback.0,
                                fallback.1,
                                fallback.2,
                                &mut notes_map,
                            );
                            continue;
                        };
                        record_sema_moved_diff(
                            mi.decl,
                            *ch,
                            pr,
                            pp_file,
                            pp_line,
                            pp_col,
                            &mut notes_map,
                        );
                    }
                }
            }
        }
    }

    // 5b. Kept PP coordinate builtins.
    let is_in_any_move = |file: &FileIdentity, offset: u32, bounds: Option<(Loc, Loc)>| -> bool {
        move_infos.iter().any(|mi| {
            mi.orig_file == *file
                && mi.orig_start <= offset
                && offset < mi.orig_end
                && mi.orig_bounds == bounds
        })
    };

    // Index P' PP coord uses by `(file, inclusion_idx, offset, kind)` -> queue of digests.
    let mut pp_coord_idx: BTreeMap<(FileIdentity, usize, u32, CoordinateBuiltinKind), Vec<u64>> =
        BTreeMap::new();
    for u in &pp_coord_uses {
        let k = inclusion_index_of(&pp_bases, fe_prime.sm, &u.file, u.exp_loc);
        pp_coord_idx.entry((u.file.clone(), k, u.offset, u.kind)).or_default().push(u.value_digest);
    }
    let mut pp_coord_cursor: BTreeMap<(FileIdentity, usize, u32, CoordinateBuiltinKind), usize> =
        BTreeMap::new();

    for pu in &p_config.pp_coord_uses {
        if is_in_any_move(&pu.file, pu.offset, p_sm.entry_bounds(pu.exp_loc)) {
            continue;
        }
        let k = inclusion_index_of(&p_bases, p_sm, &pu.file, pu.exp_loc);
        let mapped_digest: Option<u64> = match edit_reps.get(&pu.file) {
            None => {
                let key = (pu.file.clone(), k, pu.offset, pu.kind);
                let cur = pp_coord_cursor.entry(key.clone()).or_insert(0);
                let d = pp_coord_idx.get(&key).and_then(|v| v.get(*cur).copied());
                *cur += 1;
                d
            }
            Some(&reps) => {
                if let Some(rep_idx) =
                    reps.iter().position(|r| r.start <= pu.offset && pu.offset < r.end)
                {
                    // Inside a non-move in-place replacement: match against P' uses inside
                    // the corresponding inserted span, if any.
                    let (is, ie) = mapped_replacement_span(reps, rep_idx);
                    pp_coord_uses
                        .iter()
                        .find(|u| {
                            u.file == pu.file
                                && u.kind == pu.kind
                                && is <= u.offset
                                && u.offset < ie
                                && inclusion_index_of(&pp_bases, fe_prime.sm, &u.file, u.exp_loc)
                                    == k
                        })
                        .map(|u| u.value_digest)
                } else {
                    let pp_off = shift_directive_start(pu.offset, reps);
                    let key = (pu.file.clone(), k, pp_off, pu.kind);
                    let cur = pp_coord_cursor.entry(key.clone()).or_insert(0);
                    let d = pp_coord_idx.get(&key).and_then(|v| v.get(*cur).copied());
                    *cur += 1;
                    d
                }
            }
        };
        let changed = mapped_digest.is_some_and(|d| d != pu.value_digest);
        if !changed {
            continue;
        }
        if pu.kind == CoordinateBuiltinKind::IncludeLevel {
            let decl = enclosing_kept_decl_in_p(
                p_ast,
                p_sm,
                &p_id_map,
                &mut kept_decl_cache,
                &pu.file,
                pu.offset,
            );
            return Err(ExactPathError::InvalidMove {
                decl,
                reason: InvalidMoveReason::BuiltinValueChanged {
                    builtin: PositionBuiltin::IncludeLevel,
                },
                detail: format!(
                    "kept __INCLUDE_LEVEL__ changed at '{}':{} (Rule C-pp)",
                    pu.display_path.display(),
                    pu.offset
                ),
            });
        }
        let decl = enclosing_kept_decl_in_p(
            p_ast,
            p_sm,
            &p_id_map,
            &mut kept_decl_cache,
            &pu.file,
            pu.offset,
        );
        let (line, col) = p_sm.presumed_line_col(pu.exp_loc).map_or((0, 0), |p| (p.line, p.col));
        let entry = kept_acc.entry(pu.file.clone()).or_insert_with(|| KeptShiftAcc {
            display_path: pu.display_path.clone(),
            ..KeptShiftAcc::default()
        });
        entry.record(decl, line, col);
    }

    // 5c. Kept Sema coordinate reads.
    let mut pp_pos_idx: BTreeMap<(FileIdentity, usize, u32, PosChannel), Vec<&PortablePosRead>> =
        BTreeMap::new();
    for r in &pp_pos_reads {
        let k = inclusion_index_of(&pp_bases, fe_prime.sm, &r.file, r.exp_loc);
        pp_pos_idx.entry((r.file.clone(), k, r.offset, r.channel)).or_default().push(r);
    }
    let mut pp_pos_cursor: BTreeMap<(FileIdentity, usize, u32, PosChannel), usize> =
        BTreeMap::new();

    for pr in &p_config.sema_pos_reads {
        if is_in_any_move(&pr.file, pr.offset, p_sm.entry_bounds(pr.exp_loc)) {
            continue;
        }
        let k = inclusion_index_of(&p_bases, p_sm, &pr.file, pr.exp_loc);
        let mapped: Option<(String, u32, u32)> = match edit_reps.get(&pr.file) {
            None => {
                let key = (pr.file.clone(), k, pr.offset, pr.channel);
                let cur = pp_pos_cursor.entry(key.clone()).or_insert(0);
                let r = pp_pos_idx
                    .get(&key)
                    .and_then(|v| v.get(*cur).copied())
                    .map(|ppr| (ppr.presumed_file.clone(), ppr.presumed_line, ppr.presumed_col));
                *cur += 1;
                r
            }
            Some(&reps) => {
                if let Some(rep_idx) =
                    reps.iter().position(|r| r.start <= pr.offset && pr.offset < r.end)
                {
                    let (is, ie) = mapped_replacement_span(reps, rep_idx);
                    pp_pos_reads
                        .iter()
                        .find(|r| {
                            r.file == pr.file
                                && r.channel == pr.channel
                                && is <= r.offset
                                && r.offset < ie
                                && inclusion_index_of(&pp_bases, fe_prime.sm, &r.file, r.exp_loc)
                                    == k
                        })
                        .map(|ppr| (ppr.presumed_file.clone(), ppr.presumed_line, ppr.presumed_col))
                } else {
                    let pp_off = shift_directive_start(pr.offset, reps);
                    let key = (pr.file.clone(), k, pp_off, pr.channel);
                    let cur = pp_pos_cursor.entry(key.clone()).or_insert(0);
                    let found =
                        pp_pos_idx.get(&key).and_then(|v| v.get(*cur).copied()).map(|ppr| {
                            (ppr.presumed_file.clone(), ppr.presumed_line, ppr.presumed_col)
                        });
                    *cur += 1;
                    found.or_else(|| {
                        let base = pp_bases.get(&pr.file).and_then(|v| v.get(k).copied())?;
                        let loc = fe_prime.sm.loc_in_range_of(base, pp_off)?;
                        let p = fe_prime.sm.builtin_presumed_line_col(loc)?;
                        Some((
                            fe_prime
                                .sm
                                .remap_macro_path(&fe_prime.sm.builtin_presumed_file_name(&p, loc)),
                            p.line,
                            p.col,
                        ))
                    })
                }
            }
        };
        let Some((pp_file, pp_line, pp_col)) = mapped else {
            continue;
        };
        let changed = match pr.channel {
            PosChannel::Line => pr.presumed_line != pp_line,
            PosChannel::Column => pr.presumed_col != pp_col,
            PosChannel::File => pr.presumed_file != pp_file,
            PosChannel::FileName => file_basename(&pr.presumed_file) != file_basename(&pp_file),
            PosChannel::SourceLoc => {
                pr.presumed_line != pp_line
                    || pr.presumed_col != pp_col
                    || pr.presumed_file != pp_file
            }
        };
        if !changed {
            continue;
        }
        let decl = enclosing_kept_decl_in_p(
            p_ast,
            p_sm,
            &p_id_map,
            &mut kept_decl_cache,
            &pr.file,
            pr.offset,
        );
        let entry = kept_acc.entry(pr.file.clone()).or_insert_with(|| KeptShiftAcc {
            display_path: pr.display_path.clone(),
            ..KeptShiftAcc::default()
        });
        entry.record(decl, pr.presumed_line, pr.presumed_col);
    }

    let notes = notes_map
        .into_iter()
        .map(|((decl, kind), count)| MovedLineFileNote { decl, kind, count })
        .collect();
    let kept_shifts = kept_acc
        .into_values()
        .map(|a| KeptLineShift {
            file: a.display_path,
            uses: a.uses,
            declarations: u32::try_from(a.decls.len()).unwrap_or(u32::MAX),
            sample_locations: a.samples,
        })
        .collect();

    Ok((notes, kept_shifts, coordinate_read_count))
}

fn record_sema_moved_diff(
    decl: DeclId,
    channel: PosChannel,
    pr: &PortablePosRead,
    pp_file: &str,
    pp_line: u32,
    pp_col: u32,
    notes_map: &mut BTreeMap<(DeclId, LineFileMacroKind), u32>,
) {
    match channel {
        PosChannel::Line => {
            if pr.presumed_line != pp_line {
                *notes_map.entry((decl, LineFileMacroKind::Line)).or_insert(0) += 1;
            }
        }
        PosChannel::Column => {
            if pr.presumed_col != pp_col {
                *notes_map.entry((decl, LineFileMacroKind::Column)).or_insert(0) += 1;
            }
        }
        PosChannel::File => {
            if pr.presumed_file != pp_file {
                *notes_map.entry((decl, LineFileMacroKind::File)).or_insert(0) += 1;
            }
        }
        PosChannel::FileName => {
            if file_basename(&pr.presumed_file) != file_basename(pp_file) {
                *notes_map.entry((decl, LineFileMacroKind::File)).or_insert(0) += 1;
            }
        }
        PosChannel::SourceLoc => {
            if pr.presumed_line != pp_line {
                *notes_map.entry((decl, LineFileMacroKind::Line)).or_insert(0) += 1;
            }
            if pr.presumed_col != pp_col {
                *notes_map.entry((decl, LineFileMacroKind::Column)).or_insert(0) += 1;
            }
            if pr.presumed_file != pp_file {
                *notes_map.entry((decl, LineFileMacroKind::File)).or_insert(0) += 1;
            }
        }
    }
}

fn compute_inserted_spans(sorted_reps: &[TextReplacement]) -> Vec<(u32, u32)> {
    let mut spans = Vec::with_capacity(sorted_reps.len());
    let mut delta: i64 = 0;
    for r in sorted_reps {
        let new_start = u32::try_from(i64::from(r.start) + delta).unwrap_or(u32::MAX);
        let ins_len = u32::try_from(r.text.len()).unwrap_or(u32::MAX);
        let new_end = new_start.saturating_add(ins_len);
        if ins_len > 0 {
            spans.push((new_start, new_end));
        }
        delta += (r.text.len() as i64) - i64::from(r.end - r.start);
    }
    spans
}

fn apply_file_edits(
    p_sm: &SourceManager,
    work_dir: &kiln_source::WorkDir,
    base_overlay: Option<&Overlay>,
    overlay: &mut Overlay,
    file_edits: &[FileEdit],
) -> Result<(Vec<ResolvedFileEdit>, BTreeMap<FileIdentity, EditedFileMeta>), ExactPathError> {
    let mut resolved_edits: Vec<ResolvedFileEdit> = Vec::with_capacity(file_edits.len());
    let mut edited_meta: BTreeMap<FileIdentity, EditedFileMeta> = BTreeMap::new();
    let mut seen_files: BTreeSet<FileIdentity> = BTreeSet::new();

    for fe in file_edits {
        let abs = work_dir
            .absolute(&fe.path)
            .map_err(|source| ExactPathError::OverlayIo { path: fe.path.clone(), source })?;
        let (_, ident) = resolve_path_identity(p_sm, work_dir, base_overlay, &abs);
        if !seen_files.insert(ident.clone()) {
            return Err(ExactPathError::DuplicateFileEdit { path: fe.path.clone() });
        }
        if let Some(base_ov) = base_overlay
            && !base_ov.is_empty()
            && let Some(p_fid) = find_loaded_in_sm(p_sm, &abs, &ident)
        {
            check_base_overlay_matches_p(p_sm, p_fid, base_ov, &abs, &fe.path)?;
        }
        let original_bytes = read_original_bytes(p_sm, overlay, &abs, &ident)
            .map_err(|source| ExactPathError::OverlayIo { path: fe.path.clone(), source })?;
        let (edited_bytes, sorted_reps) = validate_and_apply_replacements(
            &original_bytes,
            &fe.replacements,
        )
        .map_err(|e| match e {
            EditValidationError::OutOfBounds { start, end, file_len } => {
                ExactPathError::OutOfBoundsReplacement {
                    path: fe.path.clone(),
                    start,
                    end,
                    file_len,
                }
            }
            EditValidationError::Overlapping { first, second } => {
                ExactPathError::OverlappingReplacements { path: fe.path.clone(), first, second }
            }
        })?;
        let inserted_spans = compute_inserted_spans(&sorted_reps);
        let shared: Arc<[u8]> = Arc::from(edited_bytes);
        overlay
            .write(&abs, Arc::clone(&shared))
            .map_err(|source| ExactPathError::OverlayIo { path: fe.path.clone(), source })?;
        edited_meta.insert(
            ident.clone(),
            EditedFileMeta { display_path: abs, edited_bytes: shared, inserted_spans },
        );
        resolved_edits.push(ResolvedFileEdit { file: ident, replacements: sorted_reps });
    }
    Ok((resolved_edits, edited_meta))
}

fn range_covered_by_replacements(start: u32, end: u32, reps: &[TextReplacement]) -> bool {
    if start >= end {
        return false;
    }
    let mut covered = start;
    for r in reps {
        if r.end <= covered {
            continue;
        }
        if r.start > covered {
            return false;
        }
        if r.end > covered {
            covered = r.end;
            if covered >= end {
                return true;
            }
        }
    }
    covered >= end
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn validate_move_target(
    m: &MovedDecl,
    p_sm: &SourceManager,
    work_dir: &kiln_source::WorkDir,
    base_overlay: Option<&Overlay>,
    edited_meta: &BTreeMap<FileIdentity, EditedFileMeta>,
) -> Result<FileIdentity, ExactPathError> {
    let abs = work_dir
        .absolute(&m.target_file)
        .map_err(|source| ExactPathError::OverlayIo { path: m.target_file.clone(), source })?;
    let (_, target_ident) = resolve_path_identity(p_sm, work_dir, base_overlay, &abs);
    let meta = edited_meta.get(&target_ident).ok_or_else(|| ExactPathError::InvalidMove {
        decl: m.decl,
        reason: InvalidMoveReason::MalformedMove,
        detail: format!(
            "target file '{}' was not edited or does not exist in P'",
            m.target_file.display()
        ),
    })?;
    let edited = &meta.edited_bytes;
    let s = m.target_start as usize;
    let e = m.target_end as usize;
    if e > edited.len() {
        return Err(ExactPathError::InvalidMove {
            decl: m.decl,
            reason: InvalidMoveReason::MalformedMove,
            detail: format!(
                "target range [{s}, {e}) exceeds target file length ({} bytes)",
                edited.len()
            ),
        });
    }
    let in_insertion =
        meta.inserted_spans.iter().any(|&(is, ie)| is <= m.target_start && m.target_end <= ie);
    if !in_insertion {
        return Err(ExactPathError::InvalidMove {
            decl: m.decl,
            reason: InvalidMoveReason::MalformedMove,
            detail: format!(
                "target range [{s}, {e}) is not contained within any inserted replacement span in '{}'",
                m.target_file.display()
            ),
        });
    }
    let Ok(edited_str) = std::str::from_utf8(edited) else {
        return Err(ExactPathError::InvalidMove {
            decl: m.decl,
            reason: InvalidMoveReason::MalformedMove,
            detail: format!("target file '{}' is not valid UTF-8", m.target_file.display()),
        });
    };
    if !edited_str.is_char_boundary(s) || !edited_str.is_char_boundary(e) {
        return Err(ExactPathError::InvalidMove {
            decl: m.decl,
            reason: InvalidMoveReason::MalformedMove,
            detail: format!("target range [{s}, {e}) is not on UTF-8 character boundaries"),
        });
    }
    if edited[s].is_ascii_whitespace() || edited[e - 1].is_ascii_whitespace() {
        return Err(ExactPathError::InvalidMove {
            decl: m.decl,
            reason: InvalidMoveReason::MalformedMove,
            detail: format!("target range [{s}, {e}) starts or ends with whitespace"),
        });
    }
    if (s > 0 && is_ident_byte(edited[s - 1]) && is_ident_byte(edited[s]))
        || (e < edited.len() && is_ident_byte(edited[e - 1]) && is_ident_byte(edited[e]))
    {
        return Err(ExactPathError::InvalidMove {
            decl: m.decl,
            reason: InvalidMoveReason::MalformedMove,
            detail: format!("target range [{s}, {e}) splits an identifier token"),
        });
    }
    Ok(target_ident)
}

fn resolve_moves(
    p_ast: &Ast,
    p_sm: &SourceManager,
    work_dir: &kiln_source::WorkDir,
    base_overlay: Option<&Overlay>,
    resolved_edits: &[ResolvedFileEdit],
    edited_meta: &BTreeMap<FileIdentity, EditedFileMeta>,
    moves: &[MovedDecl],
) -> Result<Vec<ResolvedMove>, ExactPathError> {
    let edit_map: BTreeMap<&FileIdentity, &[TextReplacement]> =
        resolved_edits.iter().map(|e| (&e.file, e.replacements.as_slice())).collect();
    let mut resolved_moves: Vec<ResolvedMove> = Vec::with_capacity(moves.len());
    let mut seen_moved: BTreeSet<DeclId> = BTreeSet::new();
    let max_decl = p_ast.decls.len() as u32;
    for m in moves {
        if m.decl.index() == 0 || m.decl.index() > max_decl {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                reason: InvalidMoveReason::MalformedMove,
                detail: format!("declaration id out of range (1..={max_decl})"),
            });
        }
        if m.target_start >= m.target_end {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                reason: InvalidMoveReason::MalformedMove,
                detail: format!(
                    "empty or inverted target byte range [{}, {})",
                    m.target_start, m.target_end
                ),
            });
        }
        if !seen_moved.insert(m.decl) {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                reason: InvalidMoveReason::MalformedMove,
                detail: "duplicate moved declaration entry".to_owned(),
            });
        }

        // 1. Original extent in P must exist and be removed/covered by an edit.
        let orig_fr = p_ast.decl_extents.decl_file_range(m.decl, p_sm).map_err(|e| {
            ExactPathError::InvalidMove {
                decl: m.decl,
                reason: InvalidMoveReason::MalformedMove,
                detail: format!("original declaration has no contiguous source extent ({e:?})"),
            }
        })?;
        let orig_file =
            file_identity_in_sm(p_sm, orig_fr.file).ok_or_else(|| ExactPathError::InvalidMove {
                decl: m.decl,
                reason: InvalidMoveReason::MalformedMove,
                detail: "original declaration resides in a synthetic buffer".to_owned(),
            })?;
        let orig_covered = edit_map
            .get(&orig_file)
            .is_some_and(|reps| range_covered_by_replacements(orig_fr.start, orig_fr.end, reps));
        if !orig_covered {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                reason: InvalidMoveReason::MalformedMove,
                detail: format!(
                    "original extent [{}, {}) was not removed by any edit in file_edits",
                    orig_fr.start, orig_fr.end
                ),
            });
        }

        // 2. Target file & pasted range validation against edited bytes.
        let target_ident = validate_move_target(m, p_sm, work_dir, base_overlay, edited_meta)?;

        resolved_moves.push(ResolvedMove {
            decl: m.decl,
            target_file: target_ident,
            target_start: m.target_start,
            target_end: m.target_end,
        });
    }
    Ok(resolved_moves)
}

fn validate_moves_in_p_prime(
    pp_sm: &SourceManager,
    moves: &[ResolvedMove],
) -> Result<(), ExactPathError> {
    if moves.is_empty() {
        return Ok(());
    }
    let mut loaded_lens: BTreeMap<FileIdentity, usize> = BTreeMap::new();
    for fid in pp_sm.file_ids() {
        if pp_sm.is_loaded(fid)
            && let Some(ident) = file_identity_in_sm(pp_sm, fid)
        {
            loaded_lens.insert(ident, pp_sm.text(fid).len());
        }
    }
    for m in moves {
        let Some(&len) = loaded_lens.get(&m.target_file) else {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                reason: InvalidMoveReason::MalformedMove,
                detail: "target file was not loaded in P'".to_owned(),
            });
        };
        if (m.target_end as usize) > len {
            return Err(ExactPathError::InvalidMove {
                decl: m.decl,
                reason: InvalidMoveReason::MalformedMove,
                detail: format!(
                    "target range [{}, {}) exceeds loaded P' file length ({len} bytes)",
                    m.target_start, m.target_end
                ),
            });
        }
    }
    Ok(())
}

/// Extracts the main `<built-in>` buffer's predefines text and `<command line>`
/// section text, plus any separate virtual `"<command line>"` buffers, from
/// `sm`.
fn predef_and_cmdline_buffers(sm: &SourceManager) -> (Option<&str>, Option<&str>, Vec<&str>) {
    let mut main_builtin: Option<&str> = None;
    let mut extra_cmdline: Vec<&str> = Vec::new();
    for fid in sm.file_ids() {
        if !sm.is_virtual(fid) || !sm.is_loaded(fid) {
            continue;
        }
        match sm.file_name(fid) {
            "<built-in>" if main_builtin.is_none() => {
                main_builtin = Some(sm.text(fid));
            }
            "<command line>" => {
                extra_cmdline.push(sm.text(fid));
            }
            _ => {}
        }
    }
    let (predef, cmdline_section) = match main_builtin {
        Some(text) => match text.split_once("# 1 \"<command line>\" 1\n") {
            Some((pre, cmd)) => (Some(pre), Some(cmd)),
            None => (Some(text), None),
        },
        None => (None, None),
    };
    (predef, cmdline_section, extra_cmdline)
}

fn config_mismatch(detail: impl Into<String>) -> ExactPathError {
    ExactPathError::ConfigMismatch { detail: detail.into() }
}

#[allow(
    clippy::too_many_lines,
    reason = "exhaustive field-by-field configuration equivalence check"
)]
fn check_exact_path_config(
    expected: &ExactPathConfig,
    actual: &ExactPathConfig,
) -> Result<(), ExactPathError> {
    if expected.driver_mode != actual.driver_mode {
        return Err(config_mismatch(format!(
            "driver mode differs (P={:?}, P'={:?})",
            expected.driver_mode, actual.driver_mode
        )));
    }
    if expected.lang != actual.lang {
        return Err(config_mismatch(format!(
            "language standard differs (P={:?}, P'={:?})",
            expected.lang, actual.lang
        )));
    }
    if expected.target != actual.target {
        return Err(config_mismatch(format!(
            "target differs (P={:?}, P'={:?})",
            expected.target.triple, actual.target.triple
        )));
    }
    if expected.work_dir != actual.work_dir {
        return Err(config_mismatch(format!(
            "working directory differs (P='{}', P'='{}')",
            expected.work_dir.display(),
            actual.work_dir.display()
        )));
    }
    if expected.sysroot != actual.sysroot
        || expected.isysroot != actual.isysroot
        || expected.resource_dir != actual.resource_dir
        || expected.gcc_toolchain != actual.gcc_toolchain
        || expected.gcc_install_dir != actual.gcc_install_dir
        || expected.stdlib != actual.stdlib
    {
        return Err(config_mismatch(
            "sysroot, resource-dir, toolchain, or stdlib differs between P and P'",
        ));
    }
    if expected.search_identity != actual.search_identity
        || expected.embed_dirs != actual.embed_dirs
    {
        return Err(config_mismatch("resolved header/embed search list differs between P and P'"));
    }
    if expected.module_files != actual.module_files
        || expected.nameless_module_files != actual.nameless_module_files
        || expected.prebuilt_module_paths != actual.prebuilt_module_paths
        || expected.modules_cache_path != actual.modules_cache_path
        || expected.module_cache != actual.module_cache
    {
        return Err(config_mismatch(
            "module-file map or module-path configuration differs between P and P'",
        ));
    }
    for &name in CONFIG_ENV_VARS {
        if expected.env_vars.get(name) != actual.env_vars.get(name) {
            return Err(config_mismatch(format!(
                "environment variable '{name}' differs between P and P'"
            )));
        }
    }
    if expected.parse != actual.parse {
        return Err(config_mismatch("semantic parser options differ between P and P'"));
    }
    if expected.trigraphs != actual.trigraphs
        || expected.dollars != actual.dollars
        || expected.reproducible_time != actual.reproducible_time
        || expected.macro_prefix_map != actual.macro_prefix_map
        || expected.source_path_style != actual.source_path_style
        || expected.constexpr != actual.constexpr
    {
        return Err(config_mismatch(
            "preprocessor or constexpr configuration options differ between P and P'",
        ));
    }
    if expected.expanded_argv != actual.expanded_argv {
        return Err(config_mismatch("expanded command-line argv differs between P and P'"));
    }
    // Exhaustive field check: every non-drift field of ExactPathConfig is
    // compared above; D1-D6 fields (`lookup_log`, `loaded_files`,
    // `loaded_path_identities`, `consulted_resources`,
    // `consulted_path_identities`, `loaded_bmis`, `loaded_bmi_path_identities`,
    // `fixed_date_time`, `timestamp_expansions`, `observed_directives`) are
    // enforced in `check_input_drift` / D6 directive checks / clock injection.
    let ExactPathConfig {
        driver_mode: _,
        expanded_argv: _,
        work_dir: _,
        search_identity: _,
        embed_dirs: _,
        sysroot: _,
        isysroot: _,
        resource_dir: _,
        gcc_toolchain: _,
        gcc_install_dir: _,
        stdlib: _,
        module_files: _,
        nameless_module_files: _,
        prebuilt_module_paths: _,
        modules_cache_path: _,
        module_cache: _,
        env_vars: _,
        lang: _,
        target: _,
        parse: _,
        trigraphs: _,
        dollars: _,
        reproducible_time: _,
        macro_prefix_map: _,
        source_path_style: _,
        constexpr: _,
        lookup_log: _,
        loaded_files: _,
        loaded_path_identities: _,
        consulted_resources: _,
        consulted_path_identities: _,
        loaded_bmis: _,
        loaded_bmi_path_identities: _,
        fixed_date_time: _,
        timestamp_expansions: _,
        observed_directives: _,
        ambient_log: _,
        ordered_pragmas: _,
        macro_events: _,
        macro_uses: _,
        macro_use_names: _,
        counter_uses: _,
        pp_coord_uses: _,
        sema_pos_reads: _,
        answers: _,
        diag_pragma_points: _,
        p_error_count: _,
        p_error_diags: _,
    } = expected;
    Ok(())
}

fn check_base_overlay_matches_p(
    p_sm: &SourceManager,
    p_fid: FileId,
    base_overlay: &Overlay,
    abs: &Path,
    display_path: &Path,
) -> Result<(), ExactPathError> {
    let mut cache = DirCache::default();
    let base_bytes = match base_overlay.resolve(abs, &mut cache) {
        Resolved::Disk { replaced: Some(content), .. } | Resolved::Created { content, .. } => {
            content.bytes().map_err(|e| ExactPathError::OverlayIo {
                path: display_path.to_path_buf(),
                source: std::io::Error::other(e),
            })?
        }
        Resolved::Disk { redirected: Some(at), .. } => {
            let v = std::fs::read(at).map_err(|source| ExactPathError::OverlayIo {
                path: display_path.to_path_buf(),
                source,
            })?;
            Arc::from(v)
        }
        Resolved::Missing => {
            return Err(ExactPathError::InputDrift {
                path: display_path.to_path_buf(),
                detail: "base overlay removes an edited file that was loaded in P".to_owned(),
            });
        }
        _ => return Ok(()),
    };
    let matches_text = base_bytes.as_ref() == p_sm.text(p_fid).as_bytes();
    let matches_orig = p_sm.original_bytes(p_fid).as_deref() == Some(base_bytes.as_ref());
    if !matches_text && !matches_orig {
        return Err(ExactPathError::InputDrift {
            path: display_path.to_path_buf(),
            detail: "base overlay modifies edited file differently from P".to_owned(),
        });
    }
    Ok(())
}

fn check_path_identity_switches(
    old_paths: &PathIdentityMap,
    new_paths: &PathIdentityMap,
    label: &str,
) -> Result<(), ExactPathError> {
    for (path, old_ident) in old_paths {
        if let Some(new_ident) = new_paths.get(path)
            && new_ident != old_ident
        {
            return Err(ExactPathError::InputDrift {
                path: path.clone(),
                detail: format!(
                    "path resolved to a different physical FileIdentity between P and P' ({label})"
                ),
            });
        }
    }
    Ok(())
}

#[allow(
    clippy::too_many_lines,
    reason = "complete D1-D5 symmetric FileIdentity-keyed drift checks"
)]
fn check_input_drift(
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    fe_prime: &FrontEnd<'_, '_>,
    edited_meta: &BTreeMap<FileIdentity, EditedFileMeta>,
) -> Result<(), ExactPathError> {
    // D1: LookupLog(P) == LookupLog(P') as normalized sets of (key, result),
    // including misses, `#include`/`#include_next`/`#import`/`__has_include[_next]`/
    // `#embed`/`__has_embed`/absolute/module probes, search list, embed dirs,
    // and dropped directories.
    let Some(old_log) = &p_config.lookup_log else {
        return Err(ExactPathError::LookupLogDisabled);
    };
    let Some(new_log) = fe_prime.lookups else {
        return Err(ExactPathError::LookupLogDisabled);
    };
    if let Some(diff) = old_log.first_difference(new_log) {
        return Err(ExactPathError::InputDrift { path: PathBuf::from("<lookups>"), detail: diff });
    }

    // D2: Loaded source files — keyed strictly by load-time physical/overlay
    // `FileIdentity` (NEVER lexically collapsed paths), with symmetric set
    // equality, symlink-switch detection, and byte-for-byte text equality
    // (unedited == P; edited == P + edit).
    let p_id_map = build_file_id_map(p_sm);
    let mut p_fids_by_ident: BTreeMap<FileIdentity, FileId> = BTreeMap::new();
    for fid in p_sm.file_ids() {
        if p_sm.is_loaded(fid)
            && !p_sm.is_virtual(fid)
            && let Some(ident) = p_id_map.get(&fid)
        {
            p_fids_by_ident.entry(ident.clone()).or_insert(fid);
        }
    }
    let n_sm = fe_prime.sm;
    let n_id_map = build_file_id_map(n_sm);
    let mut pp_loaded: BTreeMap<FileIdentity, (PathBuf, FileId)> = BTreeMap::new();
    let mut pp_loaded_paths: PathIdentityMap = BTreeMap::new();
    for n_fid in n_sm.file_ids() {
        if !n_sm.is_loaded(n_fid) || n_sm.is_virtual(n_fid) {
            continue;
        }
        let Some(ident) = n_id_map.get(&n_fid).cloned() else {
            continue;
        };
        let display = raw_loaded_abs_path(n_sm, &fe_prime.args.work_dir, n_fid)
            .unwrap_or_else(|| PathBuf::from(n_sm.file_name(n_fid)));
        pp_loaded_paths.insert(display.clone(), ident.clone());
        pp_loaded.entry(ident).or_insert((display, n_fid));
    }

    check_path_identity_switches(&p_config.loaded_path_identities, &pp_loaded_paths, "D2")?;

    for (p_ident, (p_display, p_content)) in &p_config.loaded_files {
        let Some((_, n_fid)) = pp_loaded.get(p_ident) else {
            return Err(ExactPathError::InputDrift {
                path: p_display.clone(),
                detail: "source file loaded in P was not loaded in P' (D2)".to_owned(),
            });
        };
        let n_text = n_sm.text(*n_fid);
        if let Some(meta) = edited_meta.get(p_ident) {
            let matches_text = n_text.as_bytes() == meta.edited_bytes.as_ref();
            let matches_orig =
                n_sm.original_bytes(*n_fid).as_deref() == Some(meta.edited_bytes.as_ref());
            if !matches_text && !matches_orig {
                return Err(ExactPathError::InputDrift {
                    path: p_display.clone(),
                    detail: "edited file contents in P' differ from P + edit (D2)".to_owned(),
                });
            }
        } else {
            let n_content = Content::of(n_text.as_bytes());
            if n_content != *p_content {
                return Err(ExactPathError::InputDrift {
                    path: p_display.clone(),
                    detail: "unedited file contents changed between P and P' (D2)".to_owned(),
                });
            }
            if let Some(&p_fid) = p_fids_by_ident.get(p_ident)
                && n_text != p_sm.text(p_fid)
            {
                return Err(ExactPathError::InputDrift {
                    path: p_display.clone(),
                    detail: "unedited file contents changed between P and P' (D2)".to_owned(),
                });
            }
        }
    }
    for (pp_ident, (pp_display, _)) in &pp_loaded {
        if !p_config.loaded_files.contains_key(pp_ident) {
            return Err(ExactPathError::InputDrift {
                path: pp_display.clone(),
                detail: "source file loaded in P' was not loaded in P (D2)".to_owned(),
            });
        }
    }

    // D3: Consulted resources (`#embed`, `__has_embed`, non-entered
    // `__has_include` probes) — keyed strictly by physical/overlay
    // `FileIdentity`, with symmetric set equality, symlink-switch detection,
    // kind, and full-resource content digest.
    let (pp_consulted, pp_consulted_paths) = collect_consulted_resources(fe_prime);
    check_path_identity_switches(&p_config.consulted_path_identities, &pp_consulted_paths, "D3")?;
    for (p_ident, (p_display, p_obs)) in &p_config.consulted_resources {
        let Some((_, pp_obs)) = pp_consulted.get(p_ident) else {
            return Err(ExactPathError::InputDrift {
                path: p_display.clone(),
                detail: "consulted resource observed in P was not observed in P' (D3)".to_owned(),
            });
        };
        if let Some(meta) = edited_meta.get(p_ident) {
            let expected = Content::of(&meta.edited_bytes);
            if pp_obs.iter().any(|(_, c)| *c != Some(expected)) {
                return Err(ExactPathError::InputDrift {
                    path: p_display.clone(),
                    detail: "edited consulted resource in P' differs from P + edit (D3)".to_owned(),
                });
            }
        } else if p_obs != pp_obs {
            return Err(ExactPathError::InputDrift {
                path: p_display.clone(),
                detail: "consulted resource changed between P and P' (D3)".to_owned(),
            });
        }
    }
    for (pp_ident, (pp_display, _)) in &pp_consulted {
        if !p_config.consulted_resources.contains_key(pp_ident) {
            return Err(ExactPathError::InputDrift {
                path: pp_display.clone(),
                detail: "consulted resource observed in P' was not observed in P (D3)".to_owned(),
            });
        }
    }

    // D4: Module files (`.pcm`) — keyed strictly by physical `FileIdentity`,
    // symmetric set equality, symlink-switch detection, and load-time
    // `(size, digest)` equality.
    let (pp_bmis, pp_bmi_paths) = collect_loaded_bmis(fe_prime);
    check_path_identity_switches(&p_config.loaded_bmi_path_identities, &pp_bmi_paths, "D4")?;
    for (p_ident, (p_display, p_size, p_digest)) in &p_config.loaded_bmis {
        match pp_bmis.get(p_ident) {
            None => {
                return Err(ExactPathError::InputDrift {
                    path: p_display.clone(),
                    detail: "module file loaded in P was not loaded in P' (D4)".to_owned(),
                });
            }
            Some((_, pp_size, pp_digest)) if pp_size != p_size || pp_digest != p_digest => {
                return Err(ExactPathError::InputDrift {
                    path: p_display.clone(),
                    detail:
                        "BMI file bytes changed between P and P' (load-time digest mismatch, D4)"
                            .to_owned(),
                });
            }
            Some(_) => {}
        }
    }
    for (pp_ident, (pp_display, _, _)) in &pp_bmis {
        if !p_config.loaded_bmis.contains_key(pp_ident) {
            return Err(ExactPathError::InputDrift {
                path: pp_display.clone(),
                detail: "module file loaded in P' was not loaded in P (D4)".to_owned(),
            });
        }
    }

    // D5: Clock — keyed by `FileIdentity`; refuse if either run expanded
    // `__TIMESTAMP__` in an edited file, or if an unedited file's
    // `__TIMESTAMP__` expansion drifted.
    let pp_timestamps = collect_timestamp_expansions(fe_prime);
    for (ident, (display, _)) in p_config.timestamp_expansions.iter().chain(pp_timestamps.iter()) {
        if edited_meta.contains_key(ident) {
            return Err(ExactPathError::InputDrift {
                path: display.clone(),
                detail: "__TIMESTAMP__ was expanded in an edited file (D5)".to_owned(),
            });
        }
    }
    for (ident, (display, p_vals)) in &p_config.timestamp_expansions {
        if pp_timestamps.get(ident).map(|(_, v)| v) != Some(p_vals) {
            return Err(ExactPathError::InputDrift {
                path: display.clone(),
                detail: "__TIMESTAMP__ expansion changed between P and P' (D5)".to_owned(),
            });
        }
    }
    for (ident, (display, _)) in &pp_timestamps {
        if !p_config.timestamp_expansions.contains_key(ident) {
            return Err(ExactPathError::InputDrift {
                path: display.clone(),
                detail: "__TIMESTAMP__ expansion changed between P and P' (D5)".to_owned(),
            });
        }
    }

    Ok(())
}

fn find_loaded_in_sm(
    p_sm: &SourceManager,
    abs_path: &Path,
    ident: &FileIdentity,
) -> Option<FileId> {
    if let Some(fid) = p_sm.loaded_file(abs_path) {
        return Some(fid);
    }
    p_sm.file_ids()
        .find(|&fid| p_sm.is_loaded(fid) && file_identity_in_sm(p_sm, fid).as_ref() == Some(ident))
}

fn check_config_equivalence(
    old_ast: &Ast,
    old_sm: &SourceManager,
    p_config: &ExactPathConfig,
    fe_prime: &FrontEnd<'_, '_>,
) -> Result<(), ExactPathError> {
    let new_ast = fe_prime.ast;
    let new_sm = fe_prime.sm;

    if old_ast.lang_c != new_ast.lang_c {
        return Err(config_mismatch(format!(
            "language mode differs (P lang_c={}, P' lang_c={})",
            old_ast.lang_c, new_ast.lang_c
        )));
    }
    if old_ast.freestanding != new_ast.freestanding {
        return Err(config_mismatch(format!(
            "freestanding mode differs (P={}, P'={})",
            old_ast.freestanding, new_ast.freestanding
        )));
    }
    if old_ast.contract_semantic != new_ast.contract_semantic {
        return Err(config_mismatch(format!(
            "contract evaluation semantic differs (P={:?}, P'={:?})",
            old_ast.contract_semantic, new_ast.contract_semantic
        )));
    }
    if old_ast.types.target() != new_ast.types.target() {
        return Err(config_mismatch("target builtin type layout differs between P and P'"));
    }
    if old_ast.types.options().noexcept_in_type != new_ast.types.options().noexcept_in_type {
        return Err(config_mismatch(format!(
            "type options (noexcept_in_type) differ (P={}, P'={})",
            old_ast.types.options().noexcept_in_type,
            new_ast.types.options().noexcept_in_type
        )));
    }

    let (old_predef, old_cmd, old_extra_cmd) = predef_and_cmdline_buffers(old_sm);
    let (new_predef, new_cmd, new_extra_cmd) = predef_and_cmdline_buffers(new_sm);
    if old_predef != new_predef {
        return Err(config_mismatch("<built-in> predefines buffer differs between P and P'"));
    }
    if old_cmd != new_cmd || old_extra_cmd != new_extra_cmd {
        return Err(config_mismatch(
            "<command line> buffer (-D/-U/-include/-imacros) differs between P and P'",
        ));
    }

    let actual = ExactPathConfig::from_front_end(fe_prime);
    check_exact_path_config(p_config, &actual)
}

/// Reads the original decoded bytes of `abs_path` against which `P`'s §19
/// byte offsets were computed: first from `p_sm` (if loaded), then from
/// `base_overlay` (if replaced/created there), else from disk.
fn read_original_bytes(
    p_sm: &SourceManager,
    base_overlay: &Overlay,
    abs_path: &Path,
    ident: &FileIdentity,
) -> std::io::Result<Vec<u8>> {
    if let Some(fid) = find_loaded_in_sm(p_sm, abs_path, ident) {
        return Ok(p_sm.text(fid).as_bytes().to_vec());
    }
    if !base_overlay.is_empty() {
        let mut cache = DirCache::default();
        match base_overlay.resolve(abs_path, &mut cache) {
            Resolved::Disk { replaced: Some(content), .. } | Resolved::Created { content, .. } => {
                let bytes = content.bytes().map_err(std::io::Error::other)?;
                return Ok(bytes.to_vec());
            }
            Resolved::Disk { redirected: Some(at), .. } => return std::fs::read(at),
            Resolved::Missing => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "file removed by base overlay",
                ));
            }
            _ => {}
        }
    }
    std::fs::read(abs_path)
}

impl ExactPathConfig {
    /// Fixed `(__DATE__, __TIME__)` pair captured from `P` (D5).
    pub(crate) fn fixed_date_time(&self) -> (String, String) {
        self.fixed_date_time.clone()
    }

    /// Semantic answer log captured from `P` (`R-equal`).
    pub(crate) fn answers(&self) -> &AnswerLog {
        &self.answers
    }

    /// Error diagnostic multiset captured from `P`.
    pub(crate) fn p_error_diags(&self) -> &BTreeMap<(Option<DiagId>, String), u32> {
        &self.p_error_diags
    }

    /// Deterministic 128-bit digest of this unit's inputs and configuration,
    /// used as the unit key in [`crate::ns_rename_exact::RenameReportCache`].
    pub(crate) fn unit_digest(&self) -> u128 {
        let mut h: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
        let feed = |h: &mut u128, bytes: &[u8]| {
            for &b in bytes {
                *h ^= u128::from(b);
                *h = h.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
            }
            *h ^= 0xff;
            *h = h.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
        };
        for arg in &self.expanded_argv {
            feed(&mut h, arg.as_bytes());
        }
        feed(&mut h, self.search_identity.as_bytes());
        feed(&mut h, self.work_dir.to_string_lossy().as_bytes());
        feed(&mut h, self.fixed_date_time.0.as_bytes());
        feed(&mut h, self.fixed_date_time.1.as_bytes());
        for (ident, (path, content)) in &self.loaded_files {
            feed(&mut h, format!("{ident:?}").as_bytes());
            feed(&mut h, path.to_string_lossy().as_bytes());
            feed(&mut h, format!("{content:?}").as_bytes());
        }
        for (ident, entry) in &self.consulted_resources {
            feed(&mut h, format!("{ident:?}:{entry:?}").as_bytes());
        }
        for (ident, (path, size, hash)) in &self.loaded_bmis {
            feed(&mut h, format!("{ident:?}:{}:{size}:{hash}", path.display()).as_bytes());
        }
        h
    }
}

/// Shared D2 pre-flight check: refuses when `base_overlay` removes any file
/// that `P` loaded.
pub(crate) fn check_base_overlay_unedited(
    p_config: &ExactPathConfig,
    base_overlay: Option<&Overlay>,
) -> Result<(), ExactPathError> {
    if let Some(base_ov) = base_overlay
        && !base_ov.is_empty()
    {
        let mut cache = DirCache::default();
        for p_path in p_config.loaded_path_identities.keys() {
            if matches!(base_ov.resolve(p_path, &mut cache), Resolved::Missing) {
                return Err(ExactPathError::InputDrift {
                    path: p_path.clone(),
                    detail: "base overlay removes an unedited file that was loaded in P".to_owned(),
                });
            }
        }
    }
    Ok(())
}

/// Runs exact-path configuration equivalence and D1–D5 input-drift checks for
/// a same-stream namespace rename re-elaboration (`rename_exact`, WP-4534).
pub(crate) fn check_rename_config_and_drift(
    p_ast: &Ast,
    p_sm: &SourceManager,
    p_config: &ExactPathConfig,
    fe_prime: &FrontEnd<'_, '_>,
) -> Result<(), ExactPathError> {
    check_config_equivalence(p_ast, p_sm, p_config, fe_prime)?;
    let empty_edits = BTreeMap::new();
    check_input_drift(p_sm, p_config, fe_prime, &empty_edits)
}
