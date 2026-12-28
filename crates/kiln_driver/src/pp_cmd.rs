//! `-E` (and `-M` / `-MM`) for one input: the predefines, the header search
//! list, the preprocessor, the printer and the dependency list
//! (`spec/driver.md` "Preprocessing").

use std::cell::RefCell;
use std::io::Write;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use kiln_diag::verify::Verifier;
use kiln_diag::{Diag, DiagEngine, DiagId, DiagOptions, MemorySink};
use kiln_lex::Interner;
use kiln_lex::TokKind;
use kiln_pp::{
    ClangFeatures, DirGroup, HeaderFs, HeaderSearch, IfEval, IncludeKind, IncludeRequest,
    IncludeResolver, OverlayFs, PicModel, PpOptions, PredefConfig, Preprocessor, PrintOptions,
    RealFs, SearchDirSpec, SearchList, SearchObserver, bmi, build_predefines, print_macros,
    print_preprocessed,
};
use kiln_source::activity::{self, Phase};
use kiln_source::{FileId, Loc, Overlay, SourceManager, Span};

use crate::args::Args;
use crate::deps::{DepCallbacks, DepList, on_search_event};
use crate::gcc_selection::GccSelection;
use crate::toolchain::{LangStd, SystemIncludes, Toolchain};
use crate::{SharedWriter, make_engine, time};

/// What one input produced.
#[derive(Debug, Default)]
pub struct JobResult {
    /// The preprocessed text (or the `-M` dependency text).
    pub output: String,
    /// The dependency list, when dependencies were requested.
    pub deps: Option<Vec<String>>,
    /// `-fsyntax-only`'s list for `-MD` / `-MMD`, complete once the
    /// preprocessor reached the end of the input (the driver writes it).
    pub dep_list: Option<SharedDeps>,
    /// Errors reported.
    pub errors: u32,
}

/// The dependency list a preprocessor's callbacks fill (`-M`, `-MD`).
pub(crate) type SharedDeps = Rc<RefCell<DepList>>;

/// What source-based coverage (WP-1003) records from the preprocessor:
/// the groups skipped by conditional directives, and the macro
/// invocations written in files (with whether the macro is
/// function-like).
#[derive(Debug, Default)]
pub(crate) struct PpSkips {
    pub skipped: Vec<Span>,
    pub expanded: Vec<(Span, bool)>,
}

/// The shared [`PpSkips`] of a preprocessor's callbacks.
pub(crate) type SharedSkips = Rc<RefCell<PpSkips>>;

/// What [`Job::build_preprocessor`] needs besides the job.
#[derive(Debug)]
pub(crate) struct PpInputs {
    /// Where to record skipped groups, when coverage mapping wants them.
    pub skipped: Option<SharedSkips>,
    /// The header search list.
    pub list: SearchList,
    /// The main input.
    pub main: MainInput,
    /// The predefines buffer (`<built-in>`).
    pub predefines: String,
    /// The digest of the data file it was made from
    /// ([`Job::predefines_and_data`]).
    pub predefines_data: String,
}

/// The record of skipped groups and file-written macro invocations
/// (an observer next to the dependency callbacks, if any).
struct SkipCallbacks {
    skipped: SharedSkips,
}

impl kiln_pp::PpCallbacks for SkipCallbacks {
    fn source_range_skipped(&mut self, range: Span) {
        self.skipped.borrow_mut().skipped.push(range);
    }

    fn macro_expands(&mut self, name: &kiln_lex::Token, def: &kiln_pp::MacroDef, range: Span) {
        if range.lo.is_file() && name.span.lo.is_file() {
            self.skipped.borrow_mut().expanded.push((range, def.is_function_like()));
        }
    }
}

/// The main input of a job: a source, or a module file whose unit is
/// rebuilt from its capsule (spec/modules.md §11.6).
#[derive(Debug)]
pub(crate) enum MainInput {
    /// A source file (or standard input).
    File(FileId),
    /// A module file's bytes.
    Capsule(Vec<u8>),
}

impl MainInput {
    /// The source file, for a source input.
    pub fn file(&self) -> Option<FileId> {
        match self {
            MainInput::File(f) => Some(*f),
            MainInput::Capsule(_) => None,
        }
    }
}

/// Builds the realized [`SearchList`] for `args` and `tc` (shared by
/// [`Job::search_list_in`] and [`crate::search_list`], WP-4220).
pub(crate) fn build_search_list(
    args: &Args,
    tc: &Toolchain,
    cplusplus: bool,
    overlay: Option<&Arc<Overlay>>,
) -> SearchList {
    let header_sysroot = args.isysroot.as_deref().or(args.sysroot.as_deref()).unwrap_or("");
    let specs = Job::search_specs(args, tc, header_sysroot, cplusplus);
    let wd = args.work_dir.clone();
    match overlay {
        Some(o) => SearchList::build(&specs, cplusplus, &mut OverlayFs::new(wd, Arc::clone(o))),
        None => SearchList::build(&specs, cplusplus, &mut RealFs::in_dir(wd)),
    }
}

/// One input to preprocess.
#[derive(Debug)]
pub struct Job<'j> {
    /// The command line.
    pub args: &'j Args,
    /// The toolchain.
    pub toolchain: &'j Toolchain,
    /// The standard.
    pub std: LangStd,
    /// The input path (`-` for standard input).
    pub path: &'j str,
    /// Standard input's text, for `-`.
    pub stdin_text: Option<String>,
    /// Diagnostic options.
    pub diag_opts: &'j DiagOptions,
    /// Standard error.
    pub stderr: SharedWriter,
    /// The input is assembler-with-cpp (`.S`, WP-1331): the preprocessor
    /// runs in its mode ([`PpOptions::asm`]) and `__ASSEMBLER__` is
    /// defined.
    pub asm: bool,
}

impl Job<'_> {
    /// The full search list specification: the user's directories, then the
    /// toolchain's.
    pub fn search_specs(
        args: &Args,
        tc: &Toolchain,
        header_sysroot: &str,
        cplusplus: bool,
    ) -> Vec<SearchDirSpec> {
        let user = |(g, d): &(DirGroup, String)| {
            // `-I=dir` is relative to the sysroot (clang `AddPath` with
            // `IsSysrootSpecified`).
            let path = match d.strip_prefix('=') {
                Some(rest) if !header_sysroot.is_empty() => format!("{header_sysroot}{rest}"),
                _ => d.clone(),
            };
            SearchDirSpec::new(path, *g)
        };
        // Within a group the order is clang's `cc1` order: every `-I`,
        // then the `-iwithprefix[before]` directories (never relative to
        // the sysroot), then every `-idirafter`; the groups themselves are
        // ordered by `SearchList::build`.
        let after = |(g, _): &&(DirGroup, String)| *g == DirGroup::After;
        let mut specs: Vec<SearchDirSpec> =
            args.dirs.iter().filter(|d| !after(d)).map(user).collect();
        specs.extend(args.prefixed_dirs.iter().map(|(g, d)| SearchDirSpec::new(d.clone(), *g)));
        specs.extend(args.dirs.iter().filter(after).map(user));
        let sys = SystemIncludes {
            nostdinc: args.nostdinc,
            nostdincxx: args.nostdincxx,
            nostdlibinc: args.nostdlibinc,
            nobuiltininc: args.nobuiltininc,
            stdlib: args.stdlib.unwrap_or_default(),
            clang_major: args.predef.clang_compat.major(),
        };
        specs.extend(tc.system_include_specs(&sys, cplusplus));
        // `-cxx-isystem` only applies to C++.
        if !cplusplus {
            specs.retain(|s| s.group != DirGroup::CxxSystem);
        }
        specs
    }

    /// The predefines buffer (`<built-in>`) of this job; `None` after
    /// reporting an error.
    pub(crate) fn predefines(&self, engine: &DiagEngine<'_>) -> Option<String> {
        self.predefines_and_data(engine).map(|(text, _)| text)
    }

    /// [`Self::predefines`] and the digest of the data file they were made
    /// from (`resource/predefines/<triple>.<std>.txt`), as read here: a
    /// module file records it (`bmi::FINGERPRINT_PREDEFINES`), because the
    /// resource directory can be another one at every run.
    fn predefines_and_data(&self, engine: &DiagEngine<'_>) -> Option<(String, String)> {
        let path = self.toolchain.predefines_path(&self.std);
        let base = match std::fs::read_to_string(&path) {
            Ok(b) => b,
            Err(e) => {
                Diag::new(DiagId::drv_cannot_read_predefines, Span::INVALID)
                    .arg(path.display())
                    .arg(e)
                    .emit(engine);
                return None;
            }
        };
        let p = &self.args.predef;
        let cplusplus = self.std.cplusplus;
        let mut cfg = PredefConfig::new(cplusplus);
        cfg.gnu = self.std.gnu;
        cfg.stdc_version = self.std.stdc_version();
        cfg.aarch64 = self.toolchain.target.is_aarch64();
        if cfg.aarch64 {
            // Errors were reported by the driver's own `resolve` pass.
            let f = crate::features::resolve(self.args, &self.toolchain.target).0;
            cfg.arm = kiln_pp::ArmTarget {
                arch: f.arch,
                features: f.enabled(),
                sve_vector_bits: f.sve_vector_bits,
                branch_protection: (self.args.codegen.branch_protection(true))
                    .unwrap_or_default()
                    .macros()
                    .into_iter()
                    .map(|(n, v)| (n.to_owned(), v))
                    .collect(),
            };
        } else {
            // WP-630 / WP-1000: the `-march=<cpu>` and feature-flag macros.
            let f = crate::features::resolve(self.args, &self.toolchain.target).0;
            let v22 = self.args.predef.clang_compat == kiln_pp::ClangCompat::Clang22;
            cfg.x86_macros = crate::features::x86_macros(&f, v22);
        }
        // Errors were reported by the driver's own `resolve` pass.
        cfg.sanitize_macros = self
            .args
            .sanitize(!cfg.aarch64, self.toolchain.target.triple)
            .0
            .macros(p.clang_compat.major() >= 22);
        cfg.opt = p.opt;
        cfg.no_inline = p.no_inline;
        cfg.gnu89_inline = p.gnu89_inline;
        cfg.implicit_includes.clone_from(&self.args.includes);
        cfg.implicit_macro_includes.clone_from(&self.args.imacros);
        cfg.exceptions = p.exceptions.unwrap_or(cplusplus);
        cfg.rtti = p.rtti.unwrap_or(cplusplus);
        cfg.char8_t = p.char8_t;
        cfg.char_signed = p.char_signed;
        cfg.pic = p.pic.unwrap_or(PicModel::Pie(2));
        let fp = self.args.fp_model();
        cfg.fast_math = fp.fast_math;
        cfg.finite_math = fp.opts.nnan && fp.opts.ninf;
        cfg.no_math_errno = !fp.opts.math_errno;
        cfg.unsafe_math = fp.unsafe_math;
        cfg.freestanding = p.freestanding.unwrap_or(false);
        cfg.pthread = p.pthread;
        cfg.threadsafe_statics = p.threadsafe_statics.unwrap_or(true);
        cfg.sized_deallocation = p.sized_deallocation_for(&self.std);
        cfg.aligned_allocation = p.aligned_allocation;
        cfg.new_alignment = p.new_alignment;
        cfg.kiln_version = crate::version::triple();
        cfg.version_macro = Some(format!("kiln {}", crate::version::VERSION));
        cfg.clang_compat = p.clang_compat;
        cfg.reflection = p.reflection_for(&self.std);
        cfg.contracts = Some(p.contracts_for(&self.std));
        cfg.range_for_ext_temps = self.args.range_for_ext_temps;
        cfg.std_float_aliases =
            self.args.stdlib.unwrap_or_default() != crate::toolchain::StdLib::LibCxx;
        let mut text = build_predefines(&base, &cfg, &self.args.macros);
        if self.asm {
            // clang `InitializePredefinedMacros`: `__ASSEMBLER__` under
            // `AsmPreprocessor`. The `<command line>` part (the `-D`s)
            // follows a line marker; the macro goes before it.
            let at = text.find("# 1 \"<command line>\"").unwrap_or(text.len());
            text.insert_str(at, "#define __ASSEMBLER__ 1\n");
        }
        let mut data = crate::module_cache::Fnv128::new();
        data.write(base.as_bytes());
        Some((text, data.hex()))
    }

    fn pp_options(&self, predefines: String) -> PpOptions {
        let a = self.args;
        let mut o = PpOptions::new(self.std.lex);
        o.c = self.std.c;
        o.gnu = self.std.gnu;
        o.trigraphs = a.trigraphs.unwrap_or(
            !(self.std.gnu || self.std.cplusplus && self.std.lex >= kiln_lex::Std::Cxx17),
        );
        // clang `LangOptions::setLangDefaults`: no `$` in identifiers in
        // assembler-with-cpp, where it marks immediates.
        o.dollar_in_identifiers = a.dollars.unwrap_or(!self.asm);
        o.asm = self.asm;
        o.digraphs = self.std.digraphs();
        o.keep_comments = a.print.comments || a.print.macro_comments;
        o.keep_macro_comments = a.print.macro_comments;
        o.reflection = a.predef.reflection_for(&self.std);
        o.char8 = a.predef.char8_t;
        o.clang19_escapes = a.predef.clang_compat == kiln_pp::ClangCompat::Clang19;
        o.main_is_header = a.pch.header_main || a.header_unit_main.is_some();
        o.meta_hint = self.meta_hint();
        o.pch_replay_end_offsets =
            kiln_pp::pch_replay_end_offsets(&predefines, &a.pch.replay_prefix_boundaries);
        o.predefines = predefines;
        o.pp_record = a.pp_record || a.dump_pp_record;
        o.pp_record_scope = a.pp_record_scope;
        o.pp_record_resolve_skipped = a.pp_record_resolve_skipped;
        o.builtin_literals = a.builtin_literals;
        o.shadow = a.pp_shadow();
        if let Some(epoch) = time::reproducible_epoch(a.reproducible_time, &a.env) {
            let (date, t, stamp) = time::spellings(epoch);
            o.reproducible_time = Some((date, t));
            o.timestamp = Some(stamp);
        }
        // `__TIMESTAMP__`'s zone, as the C library's `localtime` (WP-2331).
        o.tz = a.env.var("TZ");
        o
    }

    /// [`Self::pp_options`] for a preprocessor that runs sema (`staged`,
    /// see [`Self::build_preprocessor`]) or that writes `-E` text.
    pub(crate) fn pp_options_for(&self, predefines: String, staged: bool) -> PpOptions {
        let mut o = self.pp_options(predefines);
        o.parser_pragmas = staged;
        o.preprocessed_output = !staged;
        o
    }

    /// The `#if` evaluator of this job: the target's encodings, with
    /// `-f[no-]signed-char`.
    pub(crate) fn if_evaluator(&self) -> IfEval {
        let ifeval = IfEval::for_triple(self.toolchain.target.triple);
        match self.args.predef.char_signed {
            Some(signed) => {
                let mut params = ifeval.params();
                params.char_signed = signed;
                IfEval::new(params)
            }
            None => ifeval,
        }
    }

    /// The note after a missing `#include <meta>` (WP-1210): only at
    /// C++26 with the standard library directories searched, and not when
    /// the selected GCC is already 16 or later.
    fn meta_hint(&self) -> Option<kiln_pp::MetaHint> {
        let a = self.args;
        if !(self.std.cplusplus && self.std.lex >= kiln_lex::Std::Cxx26)
            || a.nostdinc
            || a.nostdincxx
            || a.nostdlibinc
        {
            return None;
        }
        let lib = if a.stdlib.unwrap_or_default() == crate::toolchain::StdLib::LibCxx {
            kiln_pp::MetaHintLib::LibCxx
        } else {
            match &self.toolchain.gcc {
                Some(g) if crate::toolchain::gcc_major(&g.version) >= 16 => return None,
                Some(g) => {
                    kiln_pp::MetaHintLib::Gcc { dir: g.path.clone(), version: g.version.clone() }
                }
                None => kiln_pp::MetaHintLib::NoGcc,
            }
        };
        let env = a.env.clone();
        let probe = kiln_pp::MetaProbe(Arc::new(move || crate::toolchain::gcc16_on_path_in(&env)));
        Some(kiln_pp::MetaHint { lib, probe })
    }

    fn load_main(&self, sm: &SourceManager, engine: &DiagEngine<'_>) -> Option<MainInput> {
        if self.stdin_text.is_none() {
            // A module file, by its magic (or a `.pcm` that is not one).
            let path = Path::new(self.path);
            let pcm = path.extension().is_some_and(|e| e == "pcm");
            let disk = self.args.fs_path(self.path);
            match bmi::sniff(&disk) {
                bmi::Sniffed::Kiln => match std::fs::read(&disk) {
                    Ok(b) => return Some(MainInput::Capsule(b)),
                    Err(e) => {
                        Diag::new(DiagId::drv_cannot_read_input, Span::INVALID)
                            .arg(self.path)
                            .arg(e.to_string())
                            .emit(engine);
                        return None;
                    }
                },
                bmi::Sniffed::Clang => {
                    Diag::new(DiagId::pp_module_file_clang, Span::INVALID)
                        .arg(self.path)
                        .emit(engine);
                    return None;
                }
                bmi::Sniffed::Source if pcm => {
                    Diag::new(DiagId::pp_not_module_file, Span::INVALID)
                        .arg(self.path)
                        .emit(engine);
                    return None;
                }
                _ => {}
            }
        }
        if let Some(angled) = match self.args.header_unit_main {
            Some(crate::args::HeaderUnitLookup::User) => Some(false),
            Some(crate::args::HeaderUnitLookup::System) => Some(true),
            _ => None,
        } && self.stdin_text.is_none()
        {
            return self.find_module_header(sm, engine, angled).map(MainInput::File);
        }
        let r = match &self.stdin_text {
            Some(t) => sm.add_virtual("<stdin>", t.clone()).map_err(|e| e.to_string()),
            None => sm.load_file(Path::new(self.path)).map_err(|e| e.to_string()),
        };
        match r {
            Ok(f) => Some(MainInput::File(f)),
            Err(e) => {
                Diag::new(DiagId::drv_cannot_read_input, Span::INVALID)
                    .arg(self.path)
                    .arg(e)
                    .emit(engine);
                None
            }
        }
    }

    /// `-fmodule-header=user|system` (spec/modules.md §11.6): the header
    /// named by the input, looked up as `#include "..."` (from the working
    /// directory) or `#include <...>` would find it.
    fn find_module_header(
        &self,
        sm: &SourceManager,
        engine: &DiagEngine<'_>,
        angled: bool,
    ) -> Option<FileId> {
        let list = self.search_list_in(sm.overlay());
        let found = resolve_module_header(self.args, list, sm, self.path, angled);
        if found.is_none() {
            Diag::new(DiagId::drv_module_header_not_found, Span::INVALID)
                .arg(self.path)
                .emit(engine);
        }
        found.map(|r| r.file)
    }

    /// Runs the job. Diagnostics (and the `N errors generated.` summary)
    /// go to standard error.
    pub fn run(self) -> JobResult {
        let sm = SourceManager::new();
        let interner = Interner::new();
        let mut diag_opts = self.diag_opts.clone();
        diag_opts.pending.clear();
        if self.args.deps.only.is_some() {
            // `-M` / `-MM` imply `-w`.
            diag_opts.ignore_warnings = true;
        }
        // `-verify` (spec/driver.md "-verify", WP-1745): the
        // preprocessor's diagnostics are checked against the comments it
        // lexes, as clang's `-E -verify`.
        let sink = MemorySink::new();
        let engine = if self.args.verify.is_some() {
            DiagEngine::new(&sm, &diag_opts, sink.clone())
        } else {
            make_engine(&sm, &diag_opts, self.stderr.clone(), None)
        };
        // An `-include-pch` that cannot be read is this job's error; the
        // job goes on without it (clang `AddImplicitIncludePCH`, WP-1153).
        crate::pch::emit(&self.args.pch.unread, &engine);
        let mut result = JobResult::default();
        let mut verifier = None;
        crate::crash::catching(self.path, self.stdin_text.as_deref(), &sm, || {
            if let Some(inputs) = self.pp_inputs(&sm, &engine) {
                let _phase = activity::enter(Phase::Preprocess, Loc::INVALID);
                let v = self
                    .args
                    .verify
                    .clone()
                    .map(|o| crate::syntax_cmd::new_verifier(&sm, o, &inputs));
                self.preprocess(&sm, &engine, &interner, inputs, v.as_ref(), &mut result);
                verifier = v;
            }
        });
        if let Some(opts) = self.args.verify.clone() {
            result.errors = crate::syntax_cmd::verify_report(
                &sm,
                &engine,
                &sink,
                verifier,
                opts,
                &diag_opts,
                &self.stderr,
            );
            return result;
        }
        engine.flush();
        if let Some(s) = engine.summary()
            && diag_opts.format == kiln_diag::Format::Text
        {
            let mut err = self.stderr.clone();
            let _ = writeln!(err, "{s}");
        }
        result.errors = engine.error_count();
        result
    }

    /// The header search list of this job (`-I` and the other
    /// command-line directories, the sysroot, the GCC installation, the
    /// standard library and the resource directory, resolved). No
    /// environment variable adds to it: kiln reads none of `CPATH`,
    /// `C_INCLUDE_PATH`, `CPLUS_INCLUDE_PATH`, `OBJC_INCLUDE_PATH` and
    /// `SDKROOT` (spec/driver.md "Toolchain").
    pub(crate) fn search_list(&self) -> SearchList {
        self.search_list_in(None)
    }

    /// [`search_list`](Self::search_list) built over the tree `overlay`
    /// describes, if any: a directory only the overlay makes exist is
    /// kept, as in a copy of the tree with the edit applied (spec/source.md
    /// "Overlay").
    pub(crate) fn search_list_in(&self, overlay: Option<&Arc<Overlay>>) -> SearchList {
        build_search_list(self.args, self.toolchain, self.std.cplusplus, overlay)
    }

    /// The search list (printed for `-v`), the main file and the
    /// predefines of this input; `None` after reporting an error.
    pub(crate) fn pp_inputs(
        &self,
        sm: &SourceManager,
        engine: &DiagEngine<'_>,
    ) -> Option<PpInputs> {
        // The ICE breadcrumb (spec/driver.md "Internal compiler errors").
        let _phase = activity::enter(Phase::Preprocess, Loc::INVALID);
        let list = self.search_list_in(sm.overlay());
        if self.args.verbose {
            let mut err = self.stderr.clone();
            let _ = write!(
                err,
                "kiln -cc1 version {} default target {}\n{}",
                crate::version::VERSION,
                self.toolchain.target.triple,
                list.verbose_text()
            );
        }
        sm.set_macro_prefix_map(&self.args.macro_prefix_map);
        sm.set_source_path_style(self.args.source_path_style);
        sm.set_work_dir(self.args.work_dir.clone());
        let main = self.load_main(sm, engine);
        let predefines = self.predefines_and_data(engine);
        let (main, (predefines, predefines_data)) = (main?, predefines?);
        Some(PpInputs { skipped: None, list, main, predefines, predefines_data })
    }

    /// The module options of a compile that imports (spec/modules.md §2,
    /// §11.6): the module files named on the command line, the prebuilt
    /// paths, libc++'s module directory and the `std` module cache
    /// (§11.12; `cache_key` is the predefines and the search list).
    /// `predefines_data` is [`PpInputs::predefines_data`]. `None` after
    /// reporting an error.
    fn module_options(
        &self,
        engine: &DiagEngine<'_>,
        predefines_data: String,
        cache_key: Option<&(String, String)>,
    ) -> Option<kiln_pp::ModuleOptions> {
        let a = self.args;
        let mut module_files: Vec<(String, std::path::PathBuf)> =
            a.module_files.iter().map(|(n, p)| (n.clone(), std::path::PathBuf::from(p))).collect();
        // A scan reads no module file (they may not exist yet).
        for path in a.nameless_module_files.iter().filter(|_| !a.scan_deps) {
            module_files.push((nameless_module_name(path, &a.fs_path(path), engine)?, path.into()));
        }
        let header_unit = a.header_unit_main.is_some();
        let mut fingerprint = self.fingerprint();
        fingerprint.push((bmi::FINGERPRINT_PREDEFINES.to_owned(), predefines_data));
        let std_cache = cache_key.and_then(|(predefines, search)| {
            crate::module_cache::for_job(self, predefines, search, &fingerprint)
        });
        Some(kiln_pp::ModuleOptions {
            module_files,
            // For embedders only (spec/modules.md §2 item 0).
            module_buffers: Vec::new(),
            prebuilt_paths: a.prebuilt_module_paths.iter().map(Into::into).collect(),
            std_dir: Some(self.toolchain.libcxx_module_dir()),
            std_cache,
            fingerprint,
            // `-fmodule-header` precompiles a module unit at
            // `-fclang-compat=19` without `--precompile` (WP-1801).
            record: !a.scan_deps
                && (a.precompile
                    || a.action == crate::args::Action::Precompile
                    || header_unit
                    || a.module_output.is_some()),
            scan: a.scan_deps,
            text: false,
            header_unit: None,
            image: a.bmi_image,
            build: crate::version::build_field().to_owned(),
            image_version: Some(kiln_sema::MODULE_IMAGE_VERSION),
            no_unit_record: false,
        })
    }

    /// The preprocessor of this input, exactly as `-E` configures it
    /// (header search, `#if` evaluation, `__has_feature` and friends,
    /// dependency collection), with the main file entered. Shared by
    /// `-E`, `-M` and `-fsyntax-only` (spec/driver.md). `None` after
    /// reporting an error. `staged` applies kiln's builtin staging to
    /// `__has_builtin` (spec/sema-templates.md §9, Q10): on for the
    /// modes that run sema, off for `-E`/`-M`, whose output stays
    /// token-identical to clang's.
    pub(crate) fn build_preprocessor<'a, 'd>(
        &self,
        sm: &'a SourceManager,
        engine: &'d DiagEngine<'a>,
        interner: &'a Interner,
        inputs: PpInputs,
        staged: bool,
    ) -> Option<(Preprocessor<'a, 'd>, Option<SharedDeps>)> {
        self.build_preprocessor_with(sm, engine, interner, inputs, staged, None)
    }

    /// [`Self::build_preprocessor`] with the library entry's `hooks`
    /// ([`crate::front_end`]): the lookup log recorded when it asks, and
    /// the header search's events kept.
    pub(crate) fn build_preprocessor_with<'a, 'd>(
        &self,
        sm: &'a SourceManager,
        engine: &'d DiagEngine<'a>,
        interner: &'a Interner,
        inputs: PpInputs,
        staged: bool,
        hooks: Option<&crate::front_end::PpHooks>,
    ) -> Option<(Preprocessor<'a, 'd>, Option<SharedDeps>)> {
        let (mut pp, deps, main) =
            self.configure_preprocessor_with(sm, engine, interner, inputs, staged, hooks)?;
        match main {
            MainInput::File(f) => pp.enter_main_file(f),
            MainInput::Capsule(bytes) => {
                if !pp.enter_main_capsule(self.path, &bytes) {
                    return None;
                }
            }
        }
        Some((pp, deps))
    }

    /// The `__has_feature`-style answers of this job (`None`: a target
    /// the tables do not cover).
    pub(crate) fn clang_features(&self) -> Option<ClangFeatures> {
        let a = self.args;
        let triple = self.toolchain.target.triple;
        // `from_args` sees the GNU dialect only through `-std=`; the
        // effective dialect (clang's default is GNU) goes last so it wins.
        // WP-675: `__has_feature(address_sanitizer)` and friends answer
        // from the resolved `-fsanitize=` set, not the raw arguments.
        let mut fargs: Vec<String> = a
            .argv
            .iter()
            .filter(|s| {
                ![
                    "-fsanitize=",
                    "-fno-sanitize=",
                    "-fsanitize-coverage=",
                    "-fno-sanitize-coverage=",
                ]
                .iter()
                .any(|p| s.starts_with(p))
            })
            .cloned()
            .collect();
        fargs.extend(a.sanitize(!self.toolchain.target.is_aarch64(), triple).0.feature_args());
        fargs.push(if self.std.gnu { "-std=gnu++" } else { "-std=c++" }.to_owned());
        let mut features = ClangFeatures::from_args(triple, self.std.lex, &fargs)
            .map(|f| f.with_compat(a.predef.clang_compat));
        if let Some(c) = self.std.c {
            features = features.map(|f| f.with_c(c, self.std.gnu));
        }
        if a.host_call_test_handler || a.host_calls_visible {
            // WP-1990: the test handler makes the host-call builtin
            // visible, as does an evaluation session (WP-1995).
            features = features.map(|f| f.with_kiln_host_calls(true));
        }
        let fp = a.fp_model();
        if fp.eval_on_command_line {
            // WP-1798: clang's `-ffp-eval-method=` value.
            let v = match fp.opts.eval {
                kiln_ast::fp::FpEval::Source => 0,
                kiln_ast::fp::FpEval::Double => 1,
                kiln_ast::fp::FpEval::Extended => 2,
            };
            features = features.map(|f| f.with_flt_eval_method(v));
        }
        if self.toolchain.target.is_aarch64() {
            // WP-558: the NEON builtins answer from the enabled features.
            let enabled = crate::features::resolve(a, &self.toolchain.target).0.enabled();
            features = features.map(|f| {
                f.with_keyed_target_builtins(
                    kiln_pp::TargetBuiltins {
                        prefix: kiln_ast::decl::builtin::neon::PREFIX,
                        required: kiln_ast::decl::builtin::neon::required_features,
                        enabled,
                    },
                    "kiln-neon",
                )
            });
        } else {
            // WP-630: and the x86 ones.
            let enabled = crate::features::resolve(a, &self.toolchain.target).0.x86_enabled();
            features = features.map(|f| {
                f.with_keyed_target_builtins(
                    kiln_pp::TargetBuiltins {
                        prefix: kiln_ast::decl::builtin::x86::PREFIX,
                        required: kiln_ast::decl::builtin::x86::required_features,
                        enabled,
                    },
                    "kiln-x86",
                )
            });
        }
        features
    }

    /// [`Self::build_preprocessor`] without entering the main input: the
    /// preprocessor a
    /// restored PCH snapshot is applied to (`crate::pch_snapshot`).
    pub(crate) fn configure_preprocessor<'a, 'd>(
        &self,
        sm: &'a SourceManager,
        engine: &'d DiagEngine<'a>,
        interner: &'a Interner,
        inputs: PpInputs,
        staged: bool,
    ) -> Option<(Preprocessor<'a, 'd>, Option<SharedDeps>, MainInput)> {
        self.configure_preprocessor_with(sm, engine, interner, inputs, staged, None)
    }

    /// [`Self::configure_preprocessor`] with the library entry's `hooks`
    /// ([`Self::build_preprocessor_with`]).
    pub(crate) fn configure_preprocessor_with<'a, 'd>(
        &self,
        sm: &'a SourceManager,
        engine: &'d DiagEngine<'a>,
        interner: &'a Interner,
        inputs: PpInputs,
        staged: bool,
        hooks: Option<&crate::front_end::PpHooks>,
    ) -> Option<(Preprocessor<'a, 'd>, Option<SharedDeps>, MainInput)> {
        let a = self.args;
        let PpInputs { skipped, list, main, predefines, predefines_data } = inputs;
        // The module cache's key takes the predefines and the search list
        // (spec/modules.md §11.12); `-E`/`-M` import nothing.
        let cache_key = staged.then(|| (predefines.clone(), list.verbose_text()));
        sm.set_work_dir(a.work_dir.clone());
        let deps = DepList::for_args(a).map(|l| Rc::new(RefCell::new(l)));
        let events = hooks.map(|h| (Rc::clone(&h.events), h.consulted_bytes));
        let observer: Option<SearchObserver> = match (&deps, events) {
            (Some(d), None) => {
                let d2 = Rc::clone(d);
                Some(Box::new(move |_, e| on_search_event(&d2, e)))
            }
            (d, Some((events, keep_bytes))) => {
                let d2 = d.as_ref().map(Rc::clone);
                Some(Box::new(move |_, e| {
                    if let Some(d2) = &d2 {
                        on_search_event(d2, e);
                    }
                    crate::front_end::on_search_event(&events, keep_bytes, e);
                }))
            }
            (None, None) => None,
        };
        let record = a.pch.record_lookups || hooks.is_some_and(|h| h.record_lookups);
        let resolver = include_resolver(a, sm, list, record, observer);
        let mut opts = self.pp_options_for(predefines, staged);
        // Gate directive recording strictly on front-end hook recording (NOT PCH
        // producer `a.pch.record_lookups`, whose snapshot discards them).
        opts.record_directives = hooks.is_some_and(|h| h.record_lookups);
        if let Some(h) = hooks {
            if h.pp_record {
                if !opts.pp_record {
                    opts.pp_record = true;
                    opts.pp_record_scope = h.pp_record_scope;
                } else if h.pp_record_scope.is_full() {
                    opts.pp_record_scope = kiln_pp::PpRecordScope::Full;
                }
            }
            if h.pp_record_resolve_skipped {
                opts.pp_record = true;
                opts.pp_record_resolve_skipped = true;
            }
            if opts.reproducible_time.is_none()
                && let Some(dt) = &h.fixed_date_time
            {
                opts.reproducible_time = Some(dt.clone());
            }
        }
        if let Some(sh) = hooks.and_then(|h| h.pp_shadow.clone()) {
            opts.shadow = Some(sh);
        }
        if !staged {
            // `-E -dD`/`-dI` print the directives in place (`-dM` and
            // `-M` print no text); `-M -MG` lists a missing header
            // instead of reporting it.
            let printing = a.deps.only.is_none() && !a.print.macros_only;
            opts.dump_defines = printing && a.print.defines_too;
            opts.dump_includes = printing && a.print.includes_too;
            opts.suppress_include_not_found = a.deps.missing_generated && a.deps.only.is_some();
        }
        // Modules for the modes that run sema, from C++20 (spec/modules.md
        // §2); `-E`/`-M` keep the directives as text. A module file given
        // as the input is read under any `-std=`: its fingerprint check
        // reports a language mode other than the one it was built with
        // (§11.4, §11.6). The driver never preprocesses one (`-E` and
        // `-M` skip it with clang's "previously preprocessed input").
        let capsule = matches!(main, MainInput::Capsule(_));
        let cxx20 = self.std.cplusplus && self.std.lex >= kiln_lex::Std::Cxx20;
        if staged && (capsule || cxx20) {
            let mut mo = self.module_options(engine, predefines_data, cache_key.as_ref())?;
            // A header-unit build's key (spec/modules.md §11.6).
            if a.header_unit_main.is_some()
                && let Some(f) = main.file()
            {
                mo.header_unit = Some(kiln_pp::header_unit_key_in(sm.file_name(f), &a.work_dir));
            }
            opts.modules = Some(mo);
        } else if cxx20 && !capsule {
            // `-E`/`-M`: a header unit is imported for its macros, built
            // from its source; nothing else is (spec/modules.md §2).
            opts.modules = Some(kiln_pp::ModuleOptions {
                fingerprint: self.fingerprint(),
                text: true,
                ..kiln_pp::ModuleOptions::default()
            });
        } else if capsule {
            Diag::new(DiagId::drv_preprocessed_input_unused, Span::INVALID)
                .arg(self.path)
                .emit(engine);
            return None;
        }
        let mut pp = Preprocessor::new(sm, engine, interner, opts);
        pp.set_include_resolver(resolver);
        let triple = self.toolchain.target.triple;
        pp.set_if_evaluator(Box::new(self.if_evaluator()));
        let features = self.clang_features();
        let Some(features) = features else {
            // No silent fallback to `NoFeatures` (unreachable today:
            // `Target` only has triples the tables cover).
            Diag::new(DiagId::drv_unsupported_target, Span::INVALID).arg(triple).emit(engine);
            return None;
        };
        if staged {
            pp.set_feature_queries(Box::new(StagedFeatures::new(features)));
        } else {
            pp.set_feature_queries(Box::new(features));
        }
        if let Some(d) = &deps {
            pp.add_callbacks(Box::new(DepCallbacks::new(Rc::clone(d), sm)));
        }
        if let Some(skipped) = skipped {
            pp.add_callbacks(Box::new(SkipCallbacks { skipped }));
        }
        Some((pp, deps, main))
    }

    /// The options a module file records and checks (spec/modules.md
    /// §11.4), as (key, effective flag spelling).
    pub(crate) fn fingerprint(&self) -> Vec<(String, String)> {
        let a = self.args;
        let p = &a.predef;
        let on = |b: bool, yes: &str, no: &str| if b { yes.to_owned() } else { no.to_owned() };
        let std = match self.std.base.strip_prefix("c++") {
            Some(v) if self.std.gnu => format!("-std=gnu++{v}"),
            _ => format!("-std={}", self.std.base),
        };
        let char_signed = p.char_signed.unwrap_or_else(|| {
            kiln_sema::target::Target::from_triple(self.toolchain.target.triple)
                .map_or(true, |t| t.types.char_signed)
        });
        let mangling = match a.reflection_mangling {
            kiln_abi::ReflectionMangling::Kiln => "kiln",
            kiln_abi::ReflectionMangling::Gcc => "gcc",
            kiln_abi::ReflectionMangling::KilnHashed => "kiln-hashed",
        };
        let fields = [
            ("std", std),
            ("target", format!("--target={}", self.toolchain.target.triple)),
            ("exceptions", on(p.exceptions.unwrap_or(true), "-fexceptions", "-fno-exceptions")),
            ("rtti", on(p.rtti.unwrap_or(true), "-frtti", "-fno-rtti")),
            (
                "access-control",
                on(p.access_control.unwrap_or(true), "-faccess-control", "-fno-access-control"),
            ),
            ("char", on(char_signed, "-fsigned-char", "-funsigned-char")),
            (
                "char8_t",
                on(
                    p.char8_t.unwrap_or(self.std.lex >= kiln_lex::Std::Cxx20),
                    "-fchar8_t",
                    "-fno-char8_t",
                ),
            ),
            (
                "sized-deallocation",
                on(
                    p.sized_deallocation_for(&self.std),
                    "-fsized-deallocation",
                    "-fno-sized-deallocation",
                ),
            ),
            (
                "aligned-allocation",
                on(
                    p.aligned_allocation_for(&self.std),
                    "-faligned-allocation",
                    "-fno-aligned-allocation",
                ),
            ),
            ("new-alignment", format!("-fnew-alignment={}", p.new_alignment.unwrap_or(0))),
            ("freestanding", on(p.freestanding.unwrap_or(false), "-ffreestanding", "-fhosted")),
            ("short-enums", on(p.short_enums, "-fshort-enums", "-fno-short-enums")),
            ("reflection", on(p.reflection_for(&self.std), "-freflection", "-fno-reflection")),
            ("contracts", on(p.contracts_for(&self.std), "-fcontracts", "-fno-contracts")),
            ("reflection-mangling", format!("-fkiln-reflection-mangling={mangling}")),
            ("clang-compat", format!("-fclang-compat={}", p.clang_compat.major())),
        ];
        // Only a module file built with this testing option has the field.
        let omitted = a
            .omit_completion_places
            .then(|| ("completion-places", "-fkiln-omit-completion-places-for-testing".to_owned()));
        fields.into_iter().chain(omitted).map(|(k, v)| (k.to_owned(), v)).collect()
    }

    /// Where this job's module file goes (spec/modules.md §11.6):
    /// `--precompile`'s `-o` or `<stem>.pcm`; `-fmodule-output=<path>`;
    /// for `-fmodule-output`, the `-c` object's path with `.pcm`, else
    /// `<stem>.pcm`. `None` when no module file is requested.
    pub(crate) fn module_output_path(&self) -> Option<String> {
        let a = self.args;
        let stem = || module_file_stem(self.path);
        if a.action == crate::args::Action::Precompile {
            return Some(precompile_output(a, self.path));
        }
        if !matches!(a.action, crate::args::Action::Compile | crate::args::Action::Link) {
            return None;
        }
        match &a.module_output {
            None => None,
            Some((_, Some(p))) => Some(p.clone()),
            Some((_, None)) => Some(match (&a.output, a.action) {
                (Some(o), crate::args::Action::Compile) => {
                    Path::new(o).with_extension("pcm").display().to_string()
                }
                _ => stem(),
            }),
        }
    }

    /// With `-v`, one note per imported module file that holds a
    /// declaration image: built from it, or replayed and why
    /// (spec/modules.md §11.11 "Part 2a", "ODR merging").
    pub(crate) fn note_image_imports(&self, pp: &Preprocessor<'_, '_>) {
        if !self.args.verbose {
            return;
        }
        let mut err = self.stderr.clone();
        for i in pp.image_imports() {
            let _ = match &i.replayed {
                None => writeln!(err, "note: imported '{}' from its declaration image", i.key),
                Some(why) => writeln!(err, "note: replayed '{}': {why}", i.key),
            };
        }
    }

    /// With `-v`, one note per header of an imported declaration image
    /// that a diagnostic needed and that changed on disk since the module
    /// file was built: its recorded text was shown instead, or none was
    /// left to show (spec/modules.md §11.11 "File table").
    pub(crate) fn note_lazy_buffers(&self, sm: &SourceManager, engine: &DiagEngine<'_>) {
        if !self.args.verbose {
            return;
        }
        engine.flush();
        let mut err = self.stderr.clone();
        for (f, how) in sm.lazy_fallbacks() {
            let name = sm.file_name(f);
            let _ = match how {
                kiln_source::LazyOutcome::Copy => writeln!(
                    err,
                    "note: '{name}' changed since its module file was built; its recorded text is shown"
                ),
                _ => writeln!(
                    err,
                    "note: '{name}' changed since its module file was built; its text is not available"
                ),
            };
        }
    }

    /// After a compile: the `-v` notes on lazy buffers, then the census.
    pub(crate) fn write_image_reports(
        &self,
        sm: &SourceManager,
        census: Option<&kiln_sema::ImageCensus>,
        engine: &DiagEngine<'_>,
    ) {
        self.note_lazy_buffers(sm, engine);
        self.write_image_census(census, engine);
    }

    /// `-fkiln-bmi-image-census`: the census table on stderr
    /// (spec/modules.md §11.11 "Fallback census").
    pub(crate) fn write_image_census(
        &self,
        census: Option<&kiln_sema::ImageCensus>,
        engine: &DiagEngine<'_>,
    ) {
        if !self.args.bmi_image_census {
            return;
        }
        engine.flush();
        let mut err = self.stderr.clone();
        let Some(c) = census else {
            let _ = writeln!(err, "image census: not a module unit");
            return;
        };
        if let Some(why) = c.unit {
            let _ = writeln!(err, "image census for '{}': no image: {why}", c.module);
            return;
        }
        let refused: usize = c.rows.iter().map(|r| r.count).sum();
        let _ = writeln!(
            err,
            "image census for '{}': {} top-level declarations, {} carried, {refused} not",
            c.module,
            c.top_level,
            c.top_level - refused.min(c.top_level),
        );
        for r in &c.rows {
            let _ = writeln!(err, "{:>7}  {}  (first: {})", r.count, r.reason, r.example);
        }
        if !c.attrs.is_empty() {
            let _ = writeln!(err, "attributes of the attributed declarations:");
            for (a, n) in &c.attrs {
                let _ = writeln!(err, "{n:>7}  {a}");
            }
        }
        if self.args.bmi_image_census_all {
            for (reason, at) in &c.all {
                let _ = writeln!(err, "refused: {at}: {reason}");
            }
        }
    }

    /// Writes the main unit's module file once `pp` has read it to its
    /// end without errors (spec/modules.md §11.2, §11.6). A unit that is
    /// not importable is `--precompile`'s error, or `-fmodule-output`'s
    /// unused-argument warning. False after an error.
    pub(crate) fn write_module_file(
        &self,
        pp: &mut Preprocessor<'_, '_>,
        engine: &DiagEngine<'_>,
        carried: Option<&kiln_sema::CarriedConstants>,
        image: Option<&kiln_sema::ModuleImage>,
    ) -> bool {
        let a = self.args;
        let Some(out) = self.module_output_path() else { return true };
        let Some(mut capsule) = pp.take_capsule() else {
            if a.action == crate::args::Action::Precompile {
                Diag::new(DiagId::drv_precompile_not_module, Span::INVALID).emit(engine);
                return false;
            }
            if let Some((flag, _)) = &a.module_output
                && !a.quiet_unused_arguments
            {
                let sm = SourceManager::new();
                let drv = make_engine(
                    &sm,
                    &crate::codegen_cmd::driver_diag_options(self.diag_opts),
                    self.stderr.clone(),
                    Some(&a.program),
                );
                Diag::new(DiagId::drv_argument_unused, Span::INVALID).arg(flag).emit(&drv);
                drv.flush();
                return drv.error_count() == 0;
            }
            return true;
        };
        let consts = carried.filter(|c| !c.bytes.is_empty());
        let decl_image = image.filter(|i| i.fallback.is_none() && !i.bytes.is_empty());
        if let Some(c) = consts {
            capsule
                .sections
                .push(bmi::Section { tag: bmi::SECTION_CONSTS, bytes: c.bytes.clone() });
        }
        if let Some(i) = decl_image {
            capsule.sections.push(bmi::Section { tag: bmi::SECTION_IMAGE, bytes: i.bytes.clone() });
        }
        let skip = |c: &kiln_sema::CarriedConstants| {
            c.first_skip.map(|w| format!(" (first not carried: {w})")).unwrap_or_default()
        };
        let mut kind = match carried {
            None => "kind 1, as -fkiln-bmi-kind=1 requests".to_owned(),
            Some(c) if consts.is_some() => {
                let inst = if c.inst_carried > 0 {
                    format!(", {} inside template instantiations", c.inst_carried)
                } else {
                    String::new()
                };
                format!("kind 2, carrying {} constant results{inst}{}", c.carried, skip(c))
            }
            Some(c) if decl_image.is_some() => {
                format!("kind 2, carrying no constant result{}", skip(c))
            }
            Some(c) => format!("kind 1: no constant result to carry{}", skip(c)),
        };
        // spec/modules.md §11.11 "Part 2a": the image, or why there is none.
        match image {
            Some(i) if i.fallback.is_none() => {
                let _ = std::fmt::Write::write_fmt(
                    &mut kind,
                    format_args!(", with a declaration image of {} declarations", i.decls),
                );
            }
            Some(i) => {
                let _ = std::fmt::Write::write_fmt(
                    &mut kind,
                    format_args!(" (no declaration image: {})", i.fallback.unwrap_or("empty")),
                );
            }
            None => {}
        }
        if a.verbose {
            // A `-v` line, never a warning (spec/modules.md §11.11
            // "Fallback").
            let mut err = self.stderr.clone();
            let _ = writeln!(err, "note: wrote module file '{out}' as {kind}");
        }
        // spec/driver.md "Time trace": clang's `WriteAST`, the module
        // file's serialization and write.
        let _write_ast = kiln_source::trace::Scope::with_detail("WriteAST", || out.clone());
        let bytes = bmi::write(&capsule);
        drop(capsule);
        if let Err(why) = write_file(a, &out, &bytes) {
            Diag::new(DiagId::drv_cannot_open_output, Span::INVALID)
                .arg(&out)
                .arg(why)
                .emit(engine);
            return false;
        }
        true
    }

    /// The target of this job with the driver's adjustments
    /// (`-f[no-]signed-char`, `-fnew-alignment=`, 128-bit atomics).
    pub(crate) fn sema_target(&self, engine: &DiagEngine<'_>) -> Option<kiln_sema::target::Target> {
        let a = self.args;
        let Ok(mut target) = kiln_sema::target::Target::from_triple(self.toolchain.target.triple)
        else {
            Diag::new(DiagId::drv_unsupported_target, Span::INVALID)
                .arg(self.toolchain.target.triple)
                .emit(engine);
            return None;
        };
        target.types.char_signed = a.predef.char_signed.unwrap_or(target.types.char_signed);
        // WP-1487: `-fnew-alignment=N` / `-faligned-new=N`.
        target.default_new_align = a.predef.new_alignment.unwrap_or(target.default_new_align);
        // WP-630: `cx16` makes 128-bit atomics lock-free (clang
        // `X86TargetInfo::setMaxAtomicWidth`).
        let feats = crate::features::resolve(a, &self.toolchain.target).0;
        if feats.x86_cx16() {
            target.types.max_atomic_inline_bytes = 16;
        }
        Some(target)
    }

    /// The preprocessing library entry's job ([`crate::front_end::run_preprocess`]):
    /// shares [`Self::pp_inputs`], [`Self::build_preprocessor_with`] (with
    /// `staged = false`, matching `-E`) and [`drain_to_eof`] with
    /// [`Self::preprocess`], writes no file and prints no `-E` text, and calls
    /// `hooks` once the preprocessor reaches end of file.
    pub(crate) fn run_preprocess_hooked(
        &self,
        engines: &dyn crate::Engines,
        hooks: &mut crate::front_end::PreprocessHooks<'_>,
    ) {
        let sm = SourceManager::new();
        if let Some(o) = &hooks.pp.overlay {
            sm.set_overlay(Arc::clone(o));
        }
        let interner = Arc::new(Interner::new());
        let mut diag_opts = self.diag_opts.clone();
        diag_opts.pending.clear();
        let engine = engines.make(&sm, &diag_opts, None);
        if let Some(inputs) = self.pp_inputs(&sm, &engine)
            && let Some(target) = self.sema_target(&engine)
            && let Some((mut pp, _deps)) = self.build_preprocessor_with(
                &sm,
                &engine,
                &interner,
                inputs,
                false,
                Some(&hooks.pp),
            )
        {
            let main = pp.main_file();
            let collect_toks = pp.record().is_some_and(|r| r.scope().is_full());
            let (tokens, macro_tokens, _) = drain_to_eof(&sm, &mut pp, collect_toks, false);
            let done = crate::front_end::PreprocessedUnit {
                sm: &sm,
                interner: &interner,
                engine: &engine,
                target: &target,
                gcc: GccSelection::of(self.args, self.toolchain),
                lang: &self.std,
                asm: self.asm,
                main,
                tokens,
                macro_tokens: &macro_tokens,
            };
            hooks.see(&done, &mut pp);
            drop(pp);
        }
        engine.flush();
        if let Some(s) = engine.summary()
            && diag_opts.format == kiln_diag::Format::Text
        {
            let mut err = self.stderr.clone();
            let _ = writeln!(err, "{s}");
        }
        engines.done(&engine);
        hooks.pp.overlay_failures = sm.overlay_failures().list();
    }

    fn preprocess<'a>(
        &self,
        sm: &'a SourceManager,
        engine: &DiagEngine<'a>,
        interner: &'a Interner,
        inputs: PpInputs,
        verify: Option<&Rc<RefCell<Verifier<'a>>>>,
        result: &mut JobResult,
    ) {
        let a = self.args;
        let Some((mut pp, deps)) = self.build_preprocessor(sm, engine, interner, inputs, false)
        else {
            return;
        };
        if let Some(v) = verify {
            let v = Rc::clone(v);
            pp.set_comment_handler(Box::new(move |c| v.borrow_mut().handle_comment(c, engine)));
        }
        if a.deps.only.is_some() {
            while pp.next().kind != TokKind::Eof {}
        } else if a.print.macros_only {
            print_macros(&mut pp, &mut result.output);
        } else if a.dump_pp_record {
            // The origins of the output's macro-expanded tokens (full scope
            // only), then the record (spec/pp.md "Preprocessing record").
            let collect_toks = a.pp_record_scope.is_full();
            let (_, toks, received) =
                drain_to_eof(sm, &mut pp, collect_toks, a.dump_pp_record_fates);
            if let Some(r) = pp.record() {
                result.output.push_str(&r.dump_with(
                    sm,
                    interner,
                    &toks,
                    a.pp_record_dump_options(),
                ));
                if a.dump_pp_record_fates {
                    result.output.push_str(&r.dump_fates(sm, interner, &received));
                }
            }
        } else {
            let opts = PrintOptions {
                line_markers: !a.print.no_line_markers,
                line_directives: false,
                ucn_as_utf8: a.predef.clang_compat.major() >= 22,
            };
            print_preprocessed(&mut pp, opts, &mut result.output);
        }
        drop(pp);
        result.deps = deps.map(|d| d.borrow().files().to_vec());
    }
}

/// Drains `pp` to end of file, counting delivered tokens and collecting
/// macro-expanded token spellings (`collect_macro_tokens`) and/or all
/// delivered token locations (`collect_received`). Shared by
/// [`Job::preprocess`] (`-E -fkiln-dump-pp-record`) and
/// [`Job::run_preprocess_hooked`].
fn drain_to_eof(
    sm: &SourceManager,
    pp: &mut Preprocessor<'_, '_>,
    collect_macro_tokens: bool,
    collect_received: bool,
) -> (u64, Vec<(Loc, String)>, Vec<Loc>) {
    let mut tokens = 0u64;
    let mut toks = Vec::new();
    let mut received = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        tokens += 1;
        if collect_received {
            received.push(t.span.lo);
        }
        if collect_macro_tokens && sm.is_macro_loc(t.span.lo) {
            let sp = kiln_lex::spelling(sm, &t, pp.lex_options()).into_owned();
            toks.push((t.span.lo, sp));
        }
    }
    (tokens, toks, received)
}

/// `<stem of path>.pcm`, the module file named after its source.
fn module_file_stem(path: &str) -> String {
    let s = Path::new(path)
        .file_stem()
        .map_or_else(|| path.to_owned(), |s| s.to_string_lossy().into_owned());
    format!("{s}.pcm")
}

/// The header `name` of a `-fmodule-header=user|system` input, through
/// the overlay of `sm`, if any (spec/source.md "Overlay").
fn resolve_module_header(
    args: &Args,
    list: SearchList,
    sm: &SourceManager,
    name: &str,
    angled: bool,
) -> Option<kiln_pp::ResolvedInclude> {
    let req = IncludeRequest {
        kind: IncludeKind::Include,
        name: name.to_owned(),
        angled,
        includer: None,
        lookup_from: None,
        name_span: Span::INVALID,
        directive_span: Span::INVALID,
    };
    let wd = args.work_dir.clone();
    match sm.overlay() {
        Some(o) => {
            let fs = OverlayFs::new(wd, Arc::clone(o)).noting(sm.overlay_failures().clone());
            HeaderSearch::new(fs, list).resolve(sm, &req)
        }
        None => HeaderSearch::new(RealFs::in_dir(wd), list).resolve(sm, &req),
    }
}

/// The path of the header `name` that a `-fmodule-header=user|system`
/// input finds on disk, as the job will.
pub(crate) fn module_header_path(
    args: &Args,
    tc: &Toolchain,
    name: &str,
    angled: bool,
) -> Option<String> {
    let sm = SourceManager::new();
    sm.set_work_dir(args.work_dir.clone());
    let list = build_search_list(args, tc, true, None);
    resolve_module_header(args, list, &sm, name, angled)?.path
}

/// Writes a module file or precompiled header to `out`
/// ([`bmi::write_file`]); an error if that is an input.
pub(crate) fn write_file(args: &Args, out: &str, bytes: &[u8]) -> Result<(), String> {
    args.check_output(out)?;
    bmi::write_file(&args.fs_path(out), bytes).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "No such file or directory".to_owned()
        } else {
            e.to_string()
        }
    })
}

/// The module file `--precompile` writes for `path`: `-o`, else
/// `<stem>.pcm`.
pub(crate) fn precompile_output(args: &Args, path: &str) -> String {
    args.output.clone().unwrap_or_else(|| module_file_stem(path))
}

/// The module a nameless `-fmodule-file=<path>` holds, read from its
/// header, with clang's deprecation warning (spec/modules.md §11.6);
/// `None` after diagnosing a file that is not a kiln module file.
fn nameless_module_name(path: &str, disk: &Path, engine: &DiagEngine<'_>) -> Option<String> {
    let Ok(bytes) = std::fs::read(disk) else {
        Diag::new(DiagId::pp_module_file_not_found, Span::INVALID).arg(path).emit(engine);
        return None;
    };
    match bmi::peek(&bytes) {
        Ok(h) => {
            // clang's warning is for named modules; a header unit's
            // module file is always given by its path.
            if h.kind != bmi::UnitKind::HeaderUnit {
                Diag::new(DiagId::drv_module_file_nameless, Span::INVALID).emit(engine);
            }
            Some(h.module)
        }
        Err(e) => {
            let d = match e {
                bmi::BmiError::NotKiln { clang: true } => {
                    Diag::new(DiagId::pp_module_file_clang, Span::INVALID).arg(path)
                }
                bmi::BmiError::NotKiln { clang: false } => {
                    Diag::new(DiagId::pp_not_module_file, Span::INVALID).arg(path)
                }
                bmi::BmiError::Format(v) => Diag::new(DiagId::pp_module_file_format, Span::INVALID)
                    .arg(path)
                    .arg(v.to_string())
                    .arg(bmi::FORMAT_VERSION.to_string()),
                bmi::BmiError::Corrupt(why) => {
                    Diag::new(DiagId::pp_module_file_corrupt, Span::INVALID).arg(path).arg(why)
                }
            };
            d.emit(engine);
            None
        }
    }
}

/// The `-MD` / `-MMD` list of a mode that runs the parser, once `pp` is
/// done: the parser stops at a fatal error, so the preprocessor lexes on
/// to the end (the engine drops its diagnostics) and the list has every
/// header (spec/driver.md "Dependency output").
pub(crate) fn finish_deps(
    mut pp: Preprocessor<'_, '_>,
    deps: Option<SharedDeps>,
) -> Option<SharedDeps> {
    if deps.is_some() {
        while pp.next().kind != TokKind::Eof {}
    }
    deps
}

/// WP-805: the library builtins in the reserved `__` namespace that clang
/// answers `__has_builtin` for but declares only through a header (glibc's
/// `__sigsetjmp`, `__finite`, `__exp10`, Apple libm's `__sinpi` family,
/// `std::__addressof`, `<ia32intrin.h>`'s `__rdtsc`). Kiln calls the
/// declared function, so they keep clang's answer. Sorted.
pub const RESERVED_LIBRARY_BUILTINS: &[&str] = &[
    "__addressof",
    "__cospi",
    "__cospif",
    "__exp10",
    "__exp10f",
    "__finite",
    "__finitef",
    "__finitel",
    "__rdtsc",
    "__sigsetjmp",
    "__sinpi",
    "__sinpif",
    "__tanpi",
    "__tanpif",
];

/// WP-1057: the `__builtin_` keywords of clang's `__has_builtin` table
/// kiln's parser does not implement, so a use is a "use of undeclared
/// identifier": `__has_builtin` answers 0 for them. Sorted.
pub const UNPARSED_KEYWORD_BUILTINS: &[&str] = &[
    "__builtin_available",
    "__builtin_omp_required_simd_align",
    "__builtin_ptrauth_type_discriminator",
    "__builtin_vectorelements",
];

/// clang 19's feature answers with kiln's builtin staging applied
/// (spec/sema-templates.md §13.3): `__has_builtin` and
/// `__has_constexpr_builtin` answer 0 for a trait, transform, builtin
/// template or `__builtin_*` function kiln does not implement yet, so
/// libc++ takes its library fallback instead of reaching
/// `sema_unimplemented_template_feature`. A `__builtin_*` name only
/// clang 22 has (the second field, the clang 19 answers, says 0) that kiln
/// neither declares nor stages answers 0 too, so a guarded use such as
/// `#if __has_builtin(__builtin_infer_alloc_token)` is skipped rather
/// than reaching "use of undeclared identifier".
///
/// WP-805 (spec/sema.md §4.5): the answers are truthful. `__has_builtin`
/// answers 0 for a builtin function kiln does not declare (every builtin
/// kiln declares lowers or folds, WP-1739).
/// `__has_attribute`, `__has_cpp_attribute` and
/// `__has_declspec_attribute` give clang's answers: every attribute clang
/// accepts is implemented or safely ignored, and the class-A rows of
/// [`kiln_sema::attr_triage`] are ones clang rejects too, with the same
/// error. `-E` keeps clang's raw answers.
///
/// Public for library clients that configure a preprocessor of their own
/// as the driver does ([`crate::front_end::JobConfig`]).
#[derive(Clone, Debug)]
pub struct StagedFeatures(ClangFeatures, ClangFeatures);

impl StagedFeatures {
    /// The staged answers over `features` (a job's clang answers).
    pub fn new(features: ClangFeatures) -> StagedFeatures {
        let clang19 = features.clone().with_compat(kiln_pp::ClangCompat::Clang19);
        StagedFeatures(features, clang19)
    }

    /// Whether `name` is a `__builtin_*` function clang 19 lacks that kiln
    /// neither declares nor lists in its staging table.
    fn undeclared_clang22(&self, name: &str) -> bool {
        name.starts_with("__builtin_")
            && kiln_pp::FeatureQueries::has_builtin(&self.1, name) == 0
            && kiln_ast::decl::builtin::by_name(name).is_none()
            && kiln_sema::templ::builtins::table::lookup(name).is_none()
    }

    /// Whether `name`, which clang answers `__has_builtin` for, is a
    /// builtin kiln neither handles (a keyword other than
    /// [`UNPARSED_KEYWORD_BUILTINS`], a preprocessor builtin, a staged
    /// sema builtin, a declared function) nor lowers. A library
    /// builtin outside the reserved `__` namespace (`malloc`,
    /// `std::move`, `_Exit`) is a call to the function its header
    /// declares, so it keeps clang's answer.
    fn unavailable_builtin(&self, name: &str) -> bool {
        if UNPARSED_KEYWORD_BUILTINS.binary_search(&name).is_ok() {
            return true;
        }
        let compat = self.0.compat().major();
        let declared = kiln_ast::decl::builtin::by_name_at(name, compat).is_some()
            || kiln_ast::decl::builtin::lib_by_name(name).is_some();
        if declared {
            return false;
        }
        name.starts_with("__")
            && RESERVED_LIBRARY_BUILTINS.binary_search(&name).is_err()
            && !kiln_pp::FeatureQueries::is_keyword(&self.0, name)
            && !kiln_pp::Builtin::ALL.iter().any(|&(n, _)| n == name)
            && kiln_sema::templ::builtins::table::lookup(name).is_none()
    }
}

impl kiln_pp::FeatureQueries for StagedFeatures {
    fn header_input_digest(&self) -> Option<u64> {
        Some(kiln_source::hash::fnv1a64_extend(self.0.header_input_digest()?, b"StagedFeatures"))
    }

    fn has_feature(&self, name: &str) -> bool {
        self.0.has_feature(name)
    }

    fn has_extension(&self, name: &str) -> bool {
        self.0.has_extension(name)
    }

    fn has_builtin(&self, name: &str) -> u32 {
        let v = self.0.has_builtin(name);
        match kiln_sema::templ::builtins::table::has_builtin_staged(name) {
            Some(false) => 0,
            // A GCC builtin clang lacks (WP-484: `__builtin_is_string_literal`).
            Some(true) if v == 0 && kiln_sema::templ::builtins::table::gcc_only(name) => 1,
            None if v != 0 && self.undeclared_clang22(name) => 0,
            None if v != 0 && self.unavailable_builtin(name) => 0,
            _ => v,
        }
    }

    fn has_constexpr_builtin(&self, name: &str) -> bool {
        self.0.has_constexpr_builtin(name)
            && kiln_sema::templ::builtins::table::has_constexpr_builtin_staged(name) != Some(false)
            && !self.undeclared_clang22(name)
    }

    fn has_attribute(&self, name: &str) -> u32 {
        self.0.has_attribute(name)
    }

    fn has_cpp_attribute(&self, scope: Option<&str>, name: &str) -> u32 {
        self.0.has_cpp_attribute(scope, name)
    }

    fn has_c_attribute(&self, scope: Option<&str>, name: &str) -> u32 {
        self.0.has_c_attribute(scope, name)
    }

    fn has_declspec_attribute(&self, name: &str) -> bool {
        self.0.has_declspec_attribute(name)
    }

    fn is_keyword(&self, name: &str) -> bool {
        self.0.is_keyword(name)
    }

    fn is_target(&self, query: kiln_pp::TargetQuery, name: &str) -> bool {
        self.0.is_target(query, name)
    }

    fn flt_eval_method(&self) -> i32 {
        self.0.flt_eval_method()
    }
}

/// The job's header search over `list`, recording lookups if `record`,
/// reporting to `observer`. A run with an overlay searches the tree it
/// describes; one without searches the disk with no overlay code at all
/// (spec/source.md "Overlay").
fn include_resolver(
    a: &Args,
    sm: &SourceManager,
    list: SearchList,
    record: bool,
    observer: Option<SearchObserver>,
) -> Box<dyn IncludeResolver> {
    /// Header search over `fs` with the job's settings.
    fn search<F: HeaderFs>(
        fs: F,
        list: SearchList,
        embed_dirs: Vec<String>,
        record: bool,
        observer: Option<SearchObserver>,
    ) -> HeaderSearch<F> {
        let mut search = HeaderSearch::new(fs, list).with_embed_dirs(embed_dirs);
        if record {
            search.record_lookups();
        }
        if let Some(o) = observer {
            search.set_observer(o);
        }
        search
    }
    let embed_dirs = a.embed_dirs.clone();
    if let Some(o) = sm.overlay() {
        let fs =
            OverlayFs::new(a.work_dir.clone(), Arc::clone(o)).noting(sm.overlay_failures().clone());
        Box::new(search(fs, list, embed_dirs, record, observer))
    } else {
        let fs = RealFs::in_dir(a.work_dir.clone());
        Box::new(search(fs, list, embed_dirs, record, observer))
    }
}
