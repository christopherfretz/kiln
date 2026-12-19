//! `-fsyntax-only [-fdump-ast[=opts]] [-fdump-ast-filter=s]
//! [-fdump-record-layouts[-complete]] [-fdump-vtable-layouts]` for one
//! input: the preprocessor exactly as `-E` builds it
//! ([`Job::build_preprocessor`]), the parser and Sema on its token stream, then the optional record-layout, vtable and
//! AST dumps (`spec/driver.md` "Syntax checking", `spec/ast-dump.md`,
//! `spec/abi.md` §8).

use std::cell::RefCell;
use std::io::Write as _;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use kiln_ast::dump::{DumpOptions, Filter, dump};
use kiln_diag::verify::{FileLookup, Verifier, VerifyOptions};
use kiln_diag::{Diag, DiagEngine, DiagId, DiagOptions, MemorySink};
use kiln_lex::Interner;
use kiln_parse::{ParseOptions, parse_preprocessed_with_state};
use kiln_sema::target::Target;
use kiln_source::{FileId, Loc, SourceManager, Span};

use crate::front_end::Hooks;
use crate::pp_cmd::{Job, JobResult, PpInputs};
use crate::{SharedWriter, make_engine};

/// One input to parse: the same inputs as a preprocessing [`Job`].
#[derive(Debug)]
pub struct SyntaxJob<'j>(pub Job<'j>);

/// The dump options of `-fdump-ast=<opts>` (`ids`, `locs`, `canonical`,
/// `implicit`, `all-files`), or the unknown option.
pub fn dump_options<'a>(
    opts: &str,
    filter: Option<String>,
    sm: &'a SourceManager,
    main: Option<FileId>,
) -> Result<DumpOptions<'a>, String> {
    let mut d = DumpOptions {
        filter: filter.map(|name| Filter { name: Some(name), kind: None }),
        sources: Some(sm),
        main_file: main,
        ..DumpOptions::default()
    };
    for o in opts.split(',').filter(|o| !o.is_empty()) {
        match o {
            "ids" => d.ids = true,
            "locs" => d.locs = true,
            "canonical" => d.canonical_types = true,
            "implicit" => d.implicit = true,
            "all-files" => d.all_files = true,
            _ => return Err(o.to_owned()),
        }
    }
    Ok(d)
}

impl SyntaxJob<'_> {
    /// Runs the job: diagnostics (and the `N errors generated.` summary)
    /// to standard error, the AST dump (if asked for) as the output.
    pub fn run(self) -> JobResult {
        use std::io::Write as _;
        let job = &self.0;
        if let Some(v) = &job.args.verify {
            if let Some(s) = &job.args.pch.snapshot_use {
                // spec/pch.md "Consumer": a `-verify` consumer
                // restores when the header reported nothing.
                match self.run_verify_inner(v.clone(), Some(s)) {
                    Ok(r) => return r,
                    Err(why) => {
                        let why = format!("not used ({why}); the header is replayed");
                        crate::pch_snapshot::note(job.args, &job.stderr, &s.pch, &why);
                    }
                }
            }
            return self.run_verify_inner(v.clone(), None).unwrap_or_default();
        }
        if let Some(s) = &job.args.pch.snapshot_use {
            match self.run_restored(s) {
                Ok(r) => {
                    crate::pch_snapshot::phase("teardown of the roots");
                    return r;
                }
                Err(why) => {
                    let why = format!("not used ({why}); the header is replayed");
                    crate::pch_snapshot::note(job.args, &job.stderr, &s.pch, &why);
                }
            }
        }
        let sm = SourceManager::new();
        // The preprocessor and the AST share the interner; it outlives
        // the engine.
        let interner = Arc::new(Interner::new());
        let engine = make_engine(&sm, job.diag_opts, job.stderr.clone(), None);
        let mut result = JobResult::default();
        // WP-813: a `-cc1` command line clang rejects runs no job.
        let x86 = !job.toolchain.target.is_aarch64();
        let invocation = job.args.codegen.invocation_errors(x86, job.toolchain.target.triple);
        if !invocation.is_empty() {
            for e in &invocation {
                e.emit(&engine);
            }
            engine.flush();
            result.errors = engine.error_count();
            return result;
        }
        crate::crash::catching(job.path, job.stdin_text.as_deref(), &sm, || {
            if let Some(inputs) = job.pp_inputs(&sm, &engine) {
                self.parse(&sm, &engine, &interner, inputs, None, &mut result, None, None);
            }
        });
        engine.flush();
        if let Some(s) = engine.summary()
            && job.diag_opts.format == kiln_diag::Format::Text
        {
            let mut err = job.stderr.clone();
            let _ = writeln!(err, "{s}");
        }
        result.errors += engine.error_count();
        result
    }

    /// WP-1383: the job with the `-include-pch` file's
    /// snapshot restored in place of a replay of its header
    /// (`crate::pch_snapshot`); `Err` (nothing reported) when it cannot
    /// be restored, and the caller replays.
    pub(crate) fn run_restored(
        &self,
        snap: &crate::args::PchSnapshotUse,
    ) -> Result<JobResult, String> {
        use std::io::Write as _;
        let job = &self.0;
        crate::pch_snapshot::phase("job setup");
        let (sm, interner, mut restore) = crate::pch_snapshot::open(snap)?;
        let restored = sm.file_count();
        let mut engine = make_engine(&sm, job.diag_opts, job.stderr.clone(), None);
        engine.snap_restore(&mut restore.reader).map_err(|e| e.to_string())?;
        restore.timer.mark("DiagEngine");
        let mut result = JobResult::default();
        let x86 = !job.toolchain.target.is_aarch64();
        let invocation = job.args.codegen.invocation_errors(x86, job.toolchain.target.triple);
        if !invocation.is_empty() {
            return Err("a -cc1 invocation error".to_owned());
        }
        let mut failed = None;
        crate::crash::catching(job.path, job.stdin_text.as_deref(), &sm, || {
            if let Some(inputs) = job.pp_inputs(&sm, &engine) {
                let mut restore = Some(restore);
                self.parse(
                    &sm,
                    &engine,
                    &interner,
                    inputs,
                    None,
                    &mut result,
                    restore.as_mut(),
                    None,
                );
                crate::pch_snapshot::phase("reports and teardown of the AST");
                failed = restore.and_then(|r| r.failed);
            }
        });
        if let Some(why) = failed {
            return Err(why);
        }
        crate::pch_snapshot::prefix_reported(job.args, &job.stderr, &snap.pch, &engine);
        crate::pch_snapshot::changed_files(&sm, restored, &snap.pch, &engine);
        engine.flush();
        if let Some(s) = engine.summary()
            && job.diag_opts.format == kiln_diag::Format::Text
        {
            let mut err = job.stderr.clone();
            let _ = writeln!(err, "{s}");
        }
        result.errors += engine.error_count();
        Ok(result)
    }

    /// WP-1383: the producer's snapshot pass. The job's
    /// input is an empty main file whose `-include`s are the producer's
    /// and the header; it is parsed to its end without the
    /// end-of-translation-unit work, closed, and every root written, in
    /// restore order. `Err`: why there is no snapshot.
    ///
    /// With `single` (WP-1393, `crate::pch_snapshot::produce`), the pass
    /// then goes on as a consumer with an empty main file would: the main
    /// file entered again and the end-of-translation-unit work done. The
    /// second result is then the header pass's own result, when this pass
    /// shows that the header pass would add nothing to it
    /// ([`crate::pch_snapshot::stands_in`]).
    pub(crate) fn snapshot(
        self,
        single: Option<&crate::pch_snapshot::Single<'_>>,
    ) -> (Result<crate::pch_snapshot::Roots, String>, crate::pch_snapshot::StandIn) {
        let job = &self.0;
        let sm = SourceManager::new();
        let interner = Arc::new(Interner::new());
        let engine = make_engine(&sm, job.diag_opts, job.stderr.clone(), None);
        let none = "the preprocessor could not be built";
        let mut out: (Result<crate::pch_snapshot::Roots, String>, crate::pch_snapshot::StandIn) =
            (Err(none.to_owned()), Err(none.to_owned()));
        crate::crash::catching(job.path, job.stdin_text.as_deref(), &sm, || {
            if let Some(inputs) = job.pp_inputs(&sm, &engine) {
                out = self.snapshot_parse(&sm, &engine, &interner, inputs, single);
            }
        });
        engine.flush();
        if out.1.is_ok()
            && let Some(single) = single
            && !single.quiet()
        {
            out.1 = Err(format!("the pass wrote {} byte(s) of diagnostics", single.written()));
        }
        out
    }

    fn snapshot_parse<'sm>(
        &self,
        sm: &'sm SourceManager,
        engine: &DiagEngine<'sm>,
        interner: &'sm Arc<Interner>,
        inputs: PpInputs,
        single: Option<&crate::pch_snapshot::Single<'_>>,
    ) -> (Result<crate::pch_snapshot::Roots, String>, crate::pch_snapshot::StandIn) {
        let (bytes, (p, deps, target, popts)) =
            match self.snapshot_encode(sm, engine, interner, inputs) {
                Ok(x) => x,
                Err(why) => {
                    let stand = Err(format!("no snapshot: {why}"));
                    return (Err(why), stand);
                }
            };
        let Some(single) = single else { return (Ok(bytes), Err("two passes".to_owned())) };
        engine.flush();
        if !single.quiet() {
            let why = format!("the prefix wrote {} byte(s) of diagnostics", single.written());
            return (Ok(bytes), Err(why));
        }
        let kiln_parse::ParsedPrefix { sema, mut pp, .. } = p;
        let Some(main) = pp.main_file() else {
            return (Ok(bytes), Err("the prefix has no main file".to_owned()));
        };
        if let Err(e) = pp.enter_next_main_file(main) {
            return (Ok(bytes), Err(format!("the main file cannot be entered again: {e}")));
        }
        let (tu, mut pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
        // As `after_parse` with a dependency list: the preprocessor lexes
        // on to the end after a fatal error.
        while !pp.next().is_eof() {}
        drop(pp);
        engine.flush();
        let after = [
            (engine.error_count() > 0, "errors"),
            (!tu.inst_report.is_empty(), "an instantiation report"),
            (!tu.cfg_dump.is_empty(), "a CFG dump"),
        ];
        if let Some((_, what)) = after.iter().find(|a| a.0) {
            return (Ok(bytes), Err(format!("the end of the translation unit gave {what}")));
        }
        let r = crate::pch_snapshot::stands_in(single, sm, engine, deps);
        (Ok(bytes), r)
    }

    /// The snapshot pass's prefix and its encoding, with the parts a
    /// single pass goes on with.
    #[allow(clippy::type_complexity)]
    fn snapshot_encode<'sm, 'd>(
        &self,
        sm: &'sm SourceManager,
        engine: &'d DiagEngine<'sm>,
        interner: &'sm Arc<Interner>,
        inputs: PpInputs,
    ) -> Result<
        (
            crate::pch_snapshot::Roots,
            (
                kiln_parse::ParsedPrefix<'d, 'sm>,
                Option<crate::pp_cmd::SharedDeps>,
                Target,
                ParseOptions,
            ),
        ),
        String,
    > {
        let job = &self.0;
        let a = job.args;
        let Some(target) = self.target(engine) else {
            return Err("the target is not supported".to_owned());
        };
        let Some((pp, deps)) = job.build_preprocessor(sm, engine, interner, inputs, true) else {
            return Err("the preprocessor could not be built".to_owned());
        };
        let popts = self.parse_options();
        let limits = a.constexpr.limits();
        let started = std::time::Instant::now();
        let mut p = kiln_parse::parse_prefix(
            pp,
            Arc::clone(interner),
            engine,
            target.clone(),
            &popts,
            limits,
        );
        let parsed = started.elapsed();
        std::mem::replace(&mut p.ready, Ok(()))?;
        if engine.error_count() > 0 {
            return Err(format!("the prefix has {} error(s)", engine.error_count()));
        }
        p.pp.end_main_file()?;
        // The prefix's header lookups (WP-1403): a consumer with another
        // search list repeats them. A pass that did not record them gets
        // no snapshot.
        let Some(lookups) = p.pp.take_lookup_log() else {
            return Err("the prefix's header lookups were not recorded".to_owned());
        };
        let started = std::time::Instant::now();
        let mut w = kiln_snap::Writer::new();
        w.put(sm);
        w.put(interner);
        engine.snap_put(&mut w)?;
        p.pp.snap_put(&mut w)?;
        p.sema.snap_put(&mut w)?;
        // Last, and only when the prefix was recorded (spec/pp.md
        // "Preprocessing record", stage 4): with recording off the
        // snapshot has no byte of it.
        p.pp.snap_put_record(&mut w);
        let bytes = w.into_bytes();
        if crate::pch_snapshot::timing() {
            eprintln!(
                "snapshot-timing: producer prefix parse {:.2} ms, encode {:.2} ms, {} bytes",
                parsed.as_secs_f64() * 1000.0,
                started.elapsed().as_secs_f64() * 1000.0,
                bytes.len()
            );
        }
        Ok((crate::pch_snapshot::Roots { bytes, lookups }, (p, deps, target, popts)))
    }

    /// The target of the job's triple, or `None` once the error is
    /// reported.
    pub(crate) fn target(&self, engine: &DiagEngine<'_>) -> Option<Target> {
        let job = &self.0;
        let a = job.args;
        let Ok(mut target) = Target::from_triple(job.toolchain.target.triple) else {
            Diag::new(DiagId::drv_unsupported_target, Span::INVALID)
                .arg(job.toolchain.target.triple)
                .emit(engine);
            return None;
        };
        target.types.char_signed = a.predef.char_signed.unwrap_or(target.types.char_signed);
        // WP-1487: `-fnew-alignment=N` / `-faligned-new=N`.
        target.default_new_align = a.predef.new_alignment.unwrap_or(target.default_new_align);
        // WP-630: `cx16` makes 128-bit atomics lock-free (clang
        // `X86TargetInfo::setMaxAtomicWidth`).
        let feats = crate::features::resolve(a, &job.toolchain.target).0;
        if feats.x86_cx16() {
            target.types.max_atomic_inline_bytes = 16;
        }
        Some(target)
    }

    /// The parser's options of the job.
    pub(crate) fn parse_options(&self) -> ParseOptions {
        let job = &self.0;
        let a = job.args;
        let x86 = !job.toolchain.target.is_aarch64();
        let feats = crate::features::resolve(a, &job.toolchain.target).0;
        let writes_kind2 = a.bmi_kind != Some(1) && job.module_output_path().is_some();
        ParseOptions {
            exceptions: a.predef.exceptions.unwrap_or(job.std.cplusplus),
            rtti: a.predef.rtti.unwrap_or(job.std.cplusplus),
            access_control: a.predef.access_control.unwrap_or(true),
            inst_limits: a.templ.limits(),
            inst_report: a.templ.report,
            reflection: a.predef.reflection_for(&job.std),
            contracts: Some(a.predef.contracts_for(&job.std)),
            coro_aligned_allocation: a.predef.coro_aligned_allocation,
            lax_vector_conversions: a.lax_vector_conversions,
            clang_compat: a.predef.clang_compat.major(),
            gnu_lib_builtins: a.stdlib.unwrap_or_default() == crate::toolchain::StdLib::LibStdCxx,
            no_builtin: a.no_builtin(),
            no_builtin_fns: a.no_builtin_fns(),
            freestanding: a.predef.freestanding.unwrap_or(false),
            sized_deallocation: a.predef.sized_deallocation_for(&job.std),
            aligned_allocation: a.predef.aligned_allocation_for(&job.std),
            short_enums: a.predef.short_enums,
            char8: a.predef.char8_t,
            fp: a.fp_model().opts,
            fp_eval_on_command_line: a.fp_model().eval_on_command_line,
            complex_promoted: a.complex_promoted(),
            sve: feats.sve,
            sve_vector_bits: feats.sve_vector_bits,
            availability_target: crate::toolchain::availability_target(a.target.as_deref()),
            aarch64_cpu_valid: crate::features::aarch64_attr_cpu_valid,
            target_features: if x86 { Vec::new() } else { feats.extra.clone() },
            x86_features: if x86 { feats.extra.clone() } else { Vec::new() },
            target_attr_features: crate::features::target_attr_feature_list,
            cfg_dump: a.dump_cfg,
            written_refs: a.written_refs || crate::env::verify_written_refs(&a.env),
            written_ref_keys: a.written_ref_keys,
            written_ref_marks: a.written_ref_marks,
            discard_check: a.discard_check.clone(),
            static_init_facts: a.static_init_facts,
            fn_names: a.fn_names,
            odr_uses: a.records_odr_uses(),
            fn_names_verify: crate::env::fn_names_verify(&a.env),
            decl_order_verify: crate::env::decl_order_verify(&a.env),
            decl_extents: a.decl_extents,
            clause_extents: a.clause_extents,
            cfg_stats: a.cfg_stats,
            cfg_max_elems: a.cfg_max_elems.unwrap_or(kiln_sema::cfg::DEFAULT_MAX_ELEMS),
            permissive: a.permissive,
            range_for_ext_temps: a.range_for_ext_temps,
            contract_semantic: a.contract_semantic.unwrap_or_default(),
            contract_checks: a.contract_checks,
            cf_protection_branch: a.codegen.cf_protection_branch(x86),
            record_carried: writes_kind2,
            record_image: a.bmi_image && writes_kind2,
            image_census: a.bmi_image_census,
            verify_subst_failed: a.verify_subst_failed || crate::args::verify_subst_failed_env(),
            verify_written_refs: a.dump_written_refs || crate::env::verify_written_refs(&a.env),
            verify_odr_uses: a.verify_odr_uses(),
            gnu89_inline: a.predef.gnu89_inline_for(&job.std),
            prefix: a.pch.producing || a.pch.record_lookups,
            // [module.import]/6 applies to a header unit's build only, as
            // in clang: `-fsyntax-only` checks a header-unit input as a
            // header (WP-1800).
            header_unit: a.header_unit_main.is_some()
                && a.action == crate::args::Action::Precompile,
            ..job.std.parse_options()
        }
    }

    /// `-verify` (spec/driver.md "-verify", spec/diag.md §11): the
    /// diagnostics are buffered, the comments scanned as the
    /// preprocessor lexes them, and only the verifier's report printed.
    ///
    /// With `snap` (WP-1394) the `-include-pch` file's
    /// snapshot is restored instead of a replay of its header; `Err`
    /// (nothing reported) when it cannot be, or when the header reported
    /// diagnostics when it was built: those are not shown again, so a
    /// directive expecting one could not be satisfied, and the caller
    /// replays (spec/pch.md "Consumer"). Without `snap` it is
    /// always `Ok`.
    fn run_verify_inner(
        &self,
        opts: VerifyOptions,
        snap: Option<&crate::args::PchSnapshotUse>,
    ) -> Result<JobResult, String> {
        let job = &self.0;
        let sink = MemorySink::new();
        let (sm, interner, mut restore) = match snap {
            Some(s) => {
                let (sm, interner, restore) = crate::pch_snapshot::open(s)?;
                (sm, interner, Some(restore))
            }
            None => (SourceManager::new(), Arc::new(Interner::new()), None),
        };
        let mut engine = DiagEngine::new(&sm, job.diag_opts, sink.clone());
        if let Some(restore) = &mut restore {
            engine.snap_restore(&mut restore.reader).map_err(|e| e.to_string())?;
            restore.timer.mark("DiagEngine");
            let n = engine.prefix_reported();
            if n != 0 {
                return Err(format!(
                    "-verify: the header reported {n} diagnostic(s), which a restore does not show"
                ));
            }
        }
        let mut result = JobResult::default();
        let mut verifier = None;
        let mut failed = None;
        crate::crash::catching(job.path, job.stdin_text.as_deref(), &sm, || {
            if let Some(inputs) = job.pp_inputs(&sm, &engine) {
                let v = new_verifier(&sm, opts.clone(), &inputs);
                self.parse(
                    &sm,
                    &engine,
                    &interner,
                    inputs,
                    Some(&v),
                    &mut result,
                    restore.as_mut(),
                    None,
                );
                failed = restore.take().and_then(|r| r.failed);
                verifier = Some(v);
            }
        });
        if let Some(why) = failed {
            return Err(why);
        }
        result.errors =
            verify_report(&sm, &engine, &sink, verifier, opts, job.diag_opts, &job.stderr);
        Ok(result)
    }

    /// `-fdump-ast`'s options, or `Err` once the reason is diagnosed.
    fn dump_options<'sm>(
        &self,
        sm: &'sm SourceManager,
        engine: &DiagEngine<'sm>,
        main: Option<FileId>,
    ) -> Result<Option<DumpOptions<'sm>>, ()> {
        let a = self.0.args;
        // A module file's main file is known once its unit is entered
        // (`after_parse` fills it in, spec/modules.md §11.6).
        Ok(match &a.dump_ast {
            Some(o) => match dump_options(o, a.dump_ast_filter.clone(), sm, main) {
                Ok(d) => {
                    Some(DumpOptions { written_tags: a.predef.clang_compat.major() >= 22, ..d })
                }
                Err(bad) => {
                    Diag::new(DiagId::drv_invalid_value, Span::INVALID)
                        .arg(format!("-fdump-ast={o}"))
                        .arg(bad)
                        .emit(engine);
                    return Err(());
                }
            },
            None => None,
        })
    }

    #[allow(clippy::too_many_lines, reason = "the job's phases, in order")]
    #[allow(clippy::too_many_arguments)]
    fn parse<'sm>(
        &self,
        sm: &'sm SourceManager,
        engine: &DiagEngine<'sm>,
        interner: &'sm Arc<Interner>,
        inputs: PpInputs,
        verify: Option<&Rc<RefCell<Verifier<'sm>>>>,
        result: &mut JobResult,
        restore: Option<&mut crate::pch_snapshot::Restore<'_>>,
        hooks: Option<&mut Hooks<'_>>,
    ) {
        let job = &self.0;
        let a = job.args;
        let Ok(dump_opts) = self.dump_options(sm, engine, inputs.main.file()) else {
            return;
        };
        let Some(target) = self.target(engine) else { return };
        let search_identity = hooks.is_some().then(|| inputs.list.identity_text());
        let search_identity = search_identity.as_deref().unwrap_or("");
        if let Some(restore) = restore {
            // WP-1383: the prefix's state restored.
            let Some(parts) =
                job.restore_front(sm, engine, interner, inputs, restore, &target, || {
                    self.parse_options()
                })
            else {
                return;
            };
            let (sema, mut pp, deps, mut popts) = parts;
            // The library entry's token table (spec/parse.md §2.6): the
            // main file's tokens, after the prefix.
            popts.token_table = hooks.as_ref().is_some_and(|h| h.token_table);
            // The library entry cuts the tables at a fatal error
            // (spec/parse.md §2.9).
            popts.cut_at_fatal = hooks.is_some();
            if let Some(v) = verify {
                // Nothing is lexed yet: the main file's comments (and the
                // `-include`s' after the PCH) reach the verifier.
                let v = Rc::clone(v);
                pp.set_comment_handler(Box::new(move |c| v.borrow_mut().handle_comment(c, engine)));
            }
            let main_id = pp.main_file();
            let mut sema = sema;
            if let Some(h) = crate::host_test::handler(a) {
                let _ = sema.set_host_calls(Some(h));
            }
            let (tu, pp) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
            restore.timer.mark("continue");
            restore.timer.report();
            crate::pch_snapshot::phase("restore and main file with end of unit");
            let fin = Finish {
                interner,
                popts: &popts,
                verify,
                dump_opts,
                hooks,
                search_identity,
                sema: None,
            };
            self.after_parse(sm, engine, tu, pp, deps, main_id, &target, result, fin);
            return;
        }
        let pp_hooks = hooks.as_ref().map(|h| &h.pp);
        let Some((mut pp, deps)) =
            job.build_preprocessor_with(sm, engine, interner, inputs, true, pp_hooks)
        else {
            return;
        };
        if let Some(v) = verify {
            let v = Rc::clone(v);
            pp.set_comment_handler(Box::new(move |c| v.borrow_mut().handle_comment(c, engine)));
        }
        let popts = ParseOptions {
            // The library entry's token table (spec/parse.md §2.6).
            token_table: hooks.as_ref().is_some_and(|h| h.token_table),
            // The library entry cuts the tables at a fatal error
            // (spec/parse.md §2.9).
            cut_at_fatal: hooks.is_some(),
            ..self.parse_options()
        };
        let limits = a.constexpr.limits();
        let main_id = pp.main_file();
        let (tu, pp, sema) = parse_preprocessed_with_state(
            pp,
            Arc::clone(interner),
            engine,
            target.clone(),
            &popts,
            limits,
            crate::host_test::handler(a),
            hooks.is_some(),
        );
        let fin = Finish {
            interner,
            popts: &popts,
            verify,
            dump_opts,
            hooks,
            search_identity,
            sema: sema.as_ref(),
        };
        self.after_parse(sm, engine, tu, pp, deps, main_id, &target, result, fin);
    }

    /// The parse of [`Self::parse`] for an evaluation session
    /// (spec/eval-session.md §2): the finished `Sema`, with `host` the
    /// translation unit's handler, and the main file; nothing written
    /// (no module, PCH or carried-constant recording). `None` when the
    /// input could not be read or the target is unsupported (reported).
    pub(crate) fn parse_retained<'a, 'sm>(
        &self,
        sm: &'sm SourceManager,
        engine: &'a DiagEngine<'sm>,
        interner: &'sm Arc<Interner>,
        host: Box<dyn kiln_parse::HostCalls + Send>,
    ) -> Option<(kiln_sema::Sema<'a, 'sm>, Option<FileId>, Vec<crate::front_end::Consulted>)> {
        let job = &self.0;
        let inputs = job.pp_inputs(sm, engine)?;
        let target = self.target(engine)?;
        // Header search's events, for the consulted resources (WP-2412).
        let hooks = crate::front_end::PpHooks {
            record_lookups: false,
            pp_record: false,
            pp_record_scope: kiln_pp::PpRecordScope::Full,
            pp_shadow: None,
            pp_record_resolve_skipped: false,
            consulted_bytes: false,
            events: crate::front_end::SearchEvents::default(),
            overlay: None,
            overlay_failures: Vec::new(),
            fixed_date_time: None,
        };
        let (pp, _) =
            job.build_preprocessor_with(sm, engine, interner, inputs, true, Some(&hooks))?;
        let popts = ParseOptions {
            record_carried: false,
            record_image: false,
            image_census: false,
            prefix: false,
            ..self.parse_options()
        };
        let main = pp.main_file();
        let limits = job.args.constexpr.limits();
        let (sema, pp) = kiln_parse::parse_preprocessed_retained(
            pp,
            Arc::clone(interner),
            engine,
            target,
            &popts,
            limits,
            Some(host),
        );
        let consulted = crate::front_end::consulted(sm, &pp, &hooks.events.borrow(), false);
        Some((sema, main, consulted))
    }

    /// The end of [`Self::parse`]: module and PCH output, reports and
    /// dumps of the parsed unit `tu`. With the library entry's hooks
    /// ([`crate::front_end`]), its closure is called once the AST is final
    /// and before the preprocessor is dropped, and nothing is written but
    /// diagnostics and the reports that go to standard error: no module
    /// file, no `-fconstexpr-report=` or `-fconstexpr-profile` /
    /// `-fconstexpr-stats`, no dumps.
    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_lines, reason = "keep parse finalization in output order")]
    fn after_parse<'sm>(
        &self,
        sm: &'sm SourceManager,
        engine: &DiagEngine<'sm>,
        mut tu: kiln_parse::ParsedTu,
        mut pp: kiln_pp::Preprocessor<'sm, '_>,
        deps: Option<crate::pp_cmd::SharedDeps>,
        main_id: Option<FileId>,
        target: &Target,
        result: &mut JobResult,
        fin: Finish<'_, '_, 'sm>,
    ) {
        let job = &self.0;
        let a = job.args;
        // From the run's environment, not the process's (spec/driver.md
        // "Front-end library entry").
        tu.ast.written_refs.set_raw_dump(crate::env::wref_raw(&a.env));
        let Finish { interner, popts, verify, dump_opts, hooks, search_identity, sema } = fin;
        let entry = hooks.is_some() || a.no_side_outputs;
        job.note_image_imports(&pp);
        if engine.error_count() == 0 && !entry {
            job.write_module_file(&mut pp, engine, tu.carried.as_ref(), tu.image.as_ref());
        }
        if verify.is_some() || deps.is_some() {
            // The parser stops at a fatal error; clang's preprocessor lexes
            // on to the end (its diagnostics suppressed), so every comment
            // still reaches the verifier (spec/driver.md "-verify") and
            // every header the `-MD` list (spec/driver.md "Dependency
            // output").
            while !pp.next().is_eof() {}
        }
        if let Some(h) = hooks {
            let unit = crate::front_end::Unit {
                sm,
                interner,
                engine,
                tu: &tu,
                sema,
                target,
                lang: &job.std,
                popts,
                main: main_id,
                args: job.args,
                search_identity,
            };
            h.see(&unit, &mut pp);
        }
        let pp_record = if a.dump_pp_record {
            pp.record().map(|r| r.dump_with(sm, pp.interner(), &[], a.pp_record_dump_options()))
        } else {
            None
        };
        let pp_record_row = crate::pp_record_row(&pp);
        let lex_options = *pp.lex_options();
        #[cfg(test)]
        crate::snap_tests::observe_pp(&tu.ast, sm, pp.record());
        drop(pp);
        result.dep_list = deps;
        job.write_image_reports(sm, tu.image_census.as_ref(), engine);
        if !entry {
            a.constexpr.write_report(&tu.oven, sm, engine);
            let mut err = job.stderr.clone();
            a.constexpr.write_profile(&tu.oven, &tu.ast, sm, main_id, engine, &mut err);
        }
        if !tu.inst_report.is_empty() {
            engine.flush();
            let mut err = job.stderr.clone();
            let _ = err.write_all(tu.inst_report.as_bytes());
        }
        if a.memory_report {
            engine.flush();
            let mut m = tu.memory();
            m.rows.extend(pp_record_row);
            crate::write_memory_report(&m, &mut job.stderr.clone());
        }
        if entry {
            // The output (dumps, the CFG dump) goes to `-o` or standard
            // output, which the entry does not write.
            return;
        }
        result.output.push_str(&tu.cfg_dump);
        if a.dump_used_but_undefined {
            crate::used_undefined::dump(&tu.ast, sm, &mut result.output);
        }
        if a.dump_odr_uses {
            result.output.push_str(&kiln_ast::odr_uses::dump(&tu.ast, sm, main_id));
        }
        if a.dump_written_refs {
            tu.ast.written_refs.set_spelling_dump(a.dump_written_ref_spellings);
            result.output.push_str(&tu.ast.written_refs.dump(&tu.ast, sm, main_id));
        }
        if a.dump_selection_coverage {
            result
                .output
                .push_str(&tu.ast.written_refs.dump_selection_coverage(&tu.ast, sm, main_id));
        }
        if a.dump_written_ref_census {
            result.output.push_str(&tu.ast.written_refs.dump_census(&tu.ast));
            if !tu.shadow_failed_repeat_mismatches.is_empty() {
                use std::fmt::Write as _;
                let _ = writeln!(
                    result.output,
                    "census-shadow-repeat-mismatches {}",
                    tu.shadow_failed_repeat_mismatches.len()
                );
            }
        }
        if a.dump_deduction_inputs {
            result
                .output
                .push_str(&tu.ast.written_refs.dump_deduction_inputs(&tu.ast, sm, main_id));
        }
        if a.decl_extents {
            self.verify_decl_extents(&tu.ast, result);
        }
        if a.dump_decl_extents {
            result.output.push_str(&tu.ast.decl_extents.dump(&tu.ast, sm, main_id));
        }
        if a.dump_fn_names {
            result.output.push_str(&tu.ast.fn_names.dump(&tu.ast, sm, main_id));
        }
        if a.dump_expr_extents {
            let x = kiln_parse::ExprExtents::new(&tu.ast, sm, interner, lex_options);
            result.output.push_str(&x.dump());
        }
        if a.dump_stmt_extents {
            let x = kiln_parse::StmtExtents::new(&tu.ast, sm, interner, lex_options);
            result.output.push_str(&x.dump());
        }
        if a.dump_friend_forms {
            result.output.push_str(&tu.ast.dump_friend_forms(sm, main_id));
        }
        if a.dump_friend_bindings {
            result.output.push_str(&tu.ast.dump_friend_bindings(sm, main_id));
        }
        if let Some(d) = pp_record {
            result.output.push_str(&d);
        }
        let ast = tu.ast;
        #[cfg(test)]
        let ast = crate::snap_tests::observe(ast, sm, main_id);
        if a.dump_record_layouts {
            // clang prints each class as Sema completes it, before any
            // AST dump at the end of the translation unit.
            let layouts = kiln_abi::dump_all_record_layouts(&ast, target, Some(sm));
            result.output.push_str(&layouts);
        }
        if a.dump_vtable_layouts {
            result.output.push_str(&kiln_abi::vtable::dump_all_vtable_layouts(&ast, target));
        }
        if let Some(mut d) = dump_opts {
            d.main_file = d.main_file.or(main_id);
            let mut out: Vec<u8> = Vec::new();
            if dump(&ast, &d, &mut out).is_ok() {
                result.output.push_str(&String::from_utf8_lossy(&out));
            }
        }
    }

    fn verify_decl_extents(&self, ast: &kiln_ast::Ast, result: &mut JobResult) {
        if let Err(why) = ast.decl_extents.verify_namespace_defs(ast) {
            let mut err = self.0.stderr.clone();
            let _ =
                writeln!(err, "error: internal decl_extents namespace-def invariant failed: {why}");
            result.errors += 1;
        }
    }
}

/// What [`SyntaxJob::after_parse`] needs besides the parsed unit: the
/// interner and parser options of the parse, the `-verify` verifier and
/// the dump options, and the library entry's hooks.
struct Finish<'f, 'h, 'sm> {
    interner: &'sm Arc<Interner>,
    popts: &'f ParseOptions,
    verify: Option<&'f Rc<RefCell<Verifier<'sm>>>>,
    dump_opts: Option<DumpOptions<'sm>>,
    hooks: Option<&'f mut Hooks<'h>>,
    search_identity: &'f str,
    sema: Option<&'f kiln_sema::FinishedSema<'f, 'sm>>,
}

impl SyntaxJob<'_> {
    /// The library entry's job ([`crate::front_end`]): [`Self::run`]
    /// without its `-verify` and PCH snapshot branches (the entry refuses
    /// both) and without `crash::catching`, its engine made by `engines`
    /// (and reported to it when done), `hooks` called at the end of the
    /// parse. Whatever [`Self::run`] would put in the job's output is
    /// dropped.
    pub(crate) fn run_hooked(&self, engines: &dyn crate::Engines, hooks: &mut Hooks<'_>) {
        let job = &self.0;
        let sm = SourceManager::new();
        // `FrontEndOptions::overlay`, before any load (spec/source.md
        // "Overlay").
        if let Some(o) = &hooks.pp.overlay {
            sm.set_overlay(Arc::clone(o));
        }
        let interner = Arc::new(Interner::new());
        let engine = engines.make(&sm, job.diag_opts, None);
        let mut result = JobResult::default();
        let x86 = !job.toolchain.target.is_aarch64();
        let invocation = job.args.codegen.invocation_errors(x86, job.toolchain.target.triple);
        if invocation.is_empty()
            && let Some(inputs) = job.pp_inputs(&sm, &engine)
        {
            self.parse(&sm, &engine, &interner, inputs, None, &mut result, None, Some(hooks));
        }
        for e in &invocation {
            e.emit(&engine);
        }
        engine.flush();
        if invocation.is_empty()
            && let Some(s) = engine.summary()
            && job.diag_opts.format == kiln_diag::Format::Text
        {
            let mut err = job.stderr.clone();
            let _ = writeln!(err, "{s}");
        }
        engines.done(&engine);
        hooks.pp.overlay_failures = sm.overlay_failures().list();
    }
}

/// `-verify`'s verifier for a job on `inputs` (spec/driver.md
/// "-verify"): its `@<file>:<line>` names are looked up as
/// [`quoted_lookup`] does. The job hands it the comments its
/// preprocessor lexes (`set_comment_handler`).
pub(crate) fn new_verifier<'sm>(
    sm: &'sm SourceManager,
    opts: VerifyOptions,
    inputs: &PpInputs,
) -> Rc<RefCell<Verifier<'sm>>> {
    let dirs: Vec<String> = inputs.list.dirs().iter().map(|d| d.path.clone()).collect();
    Rc::new(RefCell::new(Verifier::new(sm, opts, inputs.main.file(), quoted_lookup(dirs))))
}

/// The end of a `-verify` job whose diagnostics went to `sink`: the
/// verifier's report (and its summary) on standard error in place of
/// the diagnostics; returns the number of problems, the job's error
/// count. `verifier` is `None` when the job stopped before its inputs
/// were read.
pub(crate) fn verify_report<'sm>(
    sm: &'sm SourceManager,
    engine: &DiagEngine<'sm>,
    sink: &MemorySink,
    verifier: Option<Rc<RefCell<Verifier<'sm>>>>,
    opts: VerifyOptions,
    diag_opts: &DiagOptions,
    stderr: &SharedWriter,
) -> u32 {
    let verifier = verifier.unwrap_or_else(|| {
        Rc::new(RefCell::new(Verifier::new(sm, opts, None, Box::new(|_, _, _| None))))
    });
    verifier.borrow_mut().finish(engine);
    engine.flush();
    let report = verifier.borrow().check(&sink.take());
    let out = make_engine(sm, diag_opts, stderr.clone(), None);
    report.emit(&out);
    out.flush();
    if let Some(s) = report.summary()
        && diag_opts.format == kiln_diag::Format::Text
    {
        let mut err = stderr.clone();
        let _ = writeln!(err, "{s}");
    }
    report.problems
}

/// clang `Preprocessor::LookupFile` for a quoted name, as `-verify`'s
/// `@<file>:<line>` uses it: the directory of the file holding the
/// directive, then the search list; an absolute name as is.
fn quoted_lookup<'a>(dirs: Vec<String>) -> FileLookup<'a> {
    Box::new(move |sm: &SourceManager, at: Loc, name: &str| {
        let path = Path::new(name);
        if path.is_absolute() {
            return sm.load_file(path).ok();
        }
        let here = sm
            .offset_of(at)
            .map(|(f, _)| Path::new(sm.file_name(f)).parent().unwrap_or(Path::new("")).to_owned());
        here.into_iter()
            .chain(dirs.iter().map(|d| Path::new(d).to_owned()))
            .map(|d| d.join(path))
            .find(|p| sm.work_dir().join(p).is_file())
            .and_then(|p| sm.load_file(&p).ok())
    })
}
