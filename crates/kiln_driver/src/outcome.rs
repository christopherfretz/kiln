//! The outcome of a front-end run (spec/driver.md "Outcome entry"): the
//! digests of `kiln_sema::outcome` with what the command line, the target
//! and the end of the run add to them.

use std::collections::BTreeMap;
use std::fmt::{Debug, Write as _};

use kiln_abi::Target;
use kiln_abi::odr::fnv1a_128;
use kiln_ast::dump::AstNames;
use kiln_ast::sanitize::SanitizerSet;
use kiln_codegen::{
    CodegenError, CodegenOptions, CoverageOptions, Emitted, SanitizeOptions, Touched,
};
use kiln_oven::Budget;
use kiln_parse::{ConstexprLimits, ParseOptions, ParsedTu};
use kiln_source::{FileId, SourceManager};

pub use kiln_sema::outcome::{
    Comparison, Components, Digest, EditSide, EntityInfo, Exempt, Fault, Gap, NoRowStream,
    NodeInfo, NodeKind, Order, OrderDifference, OrderEvent, OrderEventKind, OrderPosition,
    OrderSequence, OrderStep, OutcomeBytesError, OutcomeMap, Place, Row, RowKind, RowPair,
    RowState, RowStream, RowVerdict, SCHEME, StreamDifference, StreamNode, Touch, TouchedReport,
    Uncovered, UnitOutcome, UnitVerdict, UnknownReason, Use, compare, first_difference,
    first_order_difference,
};
use kiln_sema::outcome::{OutcomeConfig, check_touched, unit_outcome as walk};

use crate::args::{Args, PredefArgs};
use crate::constexpr_opts::ConstexprOpts;
use crate::front_end::{FrontEnd, UnitEnd};
use crate::toolchain::LangStd;

/// The digests of the unit `fe` under the name map `map`: the unit before
/// an edit takes the edit's map, the unit after it
/// [`OutcomeMap::Identity`]. [`compare`] reads two of them, neither parse
/// alive.
///
/// No option has to be set for the run
/// (`FrontEndOptions::default()` is enough). With `-fkiln-builtin-literals`
/// on the command line `__LINE__` and the like are told from `#` and `##`.
/// A unit with an error, one that was cut short, one in C, one that imports
/// a module, one whose command line asks for checks that report, for a
/// coverage mapping or for link-time metadata, and a map into or out of
/// `std` give an outcome without rows whose
/// [`UnitOutcome::unknown`] is the reason.
#[must_use]
pub fn unit_outcome(fe: &FrontEnd<'_, '_>, map: OutcomeMap<'_>) -> UnitOutcome {
    let options = codegen_options(fe);
    let config = config(fe, &options);
    if let Some(reason) = unknown(fe) {
        // The tree of such a unit is not walked.
        return UnitOutcome {
            scheme: SCHEME,
            config,
            unknown: Some(reason),
            unit: RowState::Unknown(reason),
            rows: BTreeMap::new(),
            unkeyed: Vec::new(),
            entities: BTreeMap::new(),
            init_order: RowState::Unknown(reason),
            order: Order {
                sequence: RowState::Unknown(reason),
                effects: RowState::Unknown(reason),
            },
        };
    }
    let mut out = walk(fe.ast, fe.sm, &walker_config(fe, &options), map);
    // What the walker's holds is in this one.
    out.config = config;
    if let RowState::Digest(items) = &mut out.unit {
        match ordered_pragmas(fe, map) {
            Ok(text) => items.core = fnv1a_128(&format!("{:032x}{text}", items.core)),
            Err(reason) => out.unit = RowState::Unknown(reason),
        }
    }
    out
}

/// Lists the events for [`first_order_difference`] under the same map as
/// [`unit_outcome`]. The result can outlive the front-end run.
///
/// # Errors
///
/// The reason the unit or its sequence is unknown.
pub fn order_sequence(
    fe: &FrontEnd<'_, '_>,
    map: OutcomeMap<'_>,
) -> Result<OrderSequence, UnknownReason> {
    if let Some(r) = unknown(fe) {
        return Err(r);
    }
    let cfg = walker_config(fe, &codegen_options(fe));
    kiln_sema::outcome::order_sequence(fe.ast, fe.sm, &cfg, map)
}

/// The stream of one row of `fe` under `map`, by its key
/// ([`RowPair::key`]), written again with the node that wrote each part:
/// one side of a [`first_difference`].
///
/// It is owned data and leaves the run. What it says of a node is its kind,
/// its place and its id; the id ([`StreamNode`]) can be followed only while
/// the parse is alive. A caller that wants to look at the nodes of both
/// sides makes the second front-end run inside the closure of the first,
/// and takes the first side's stream before it starts the second run.
///
/// # Errors
///
/// [`NoRowStream`] when the unit or the row is unknown, or there is no
/// such row.
pub fn row_stream(
    fe: &FrontEnd<'_, '_>,
    map: OutcomeMap<'_>,
    key: u128,
) -> Result<RowStream, NoRowStream> {
    if let Some(reason) = unknown(fe) {
        return Err(NoRowStream::Unknown(reason));
    }
    let cfg = walker_config(fe, &codegen_options(fe));
    kiln_sema::outcome::row_stream(fe.ast, fe.sm, &cfg, map, key)
}

/// What code generation touched in a unit, held against the live rows of
/// the unit's outcome ([`ParsedUnit::touched_set`]).
///
/// [`ParsedUnit::touched_set`]: crate::front_end::ParsedUnit::touched_set
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TouchedSet {
    /// Why the outcome has no rows, if it has none. Nothing is then held
    /// against it.
    pub unknown: Option<UnknownReason>,
    /// How many entities of each kind of use were touched.
    pub touched: BTreeMap<Use, usize>,
    /// How each is accounted for.
    pub report: TouchedReport,
    /// How many symbols of the module are no entity's, by kind.
    pub own: BTreeMap<String, usize>,
    /// Symbols of the module whose creation was not recorded.
    pub unaccounted: Vec<String>,
    /// The functions whose exception specification code generation read
    /// while it was deferred.
    pub deferred_specs: Vec<String>,
    /// Members that assigned first-use numbers without a numbering step.
    pub unplaced_numbers: Vec<kiln_ast::DeclId>,
    /// Early reservations that assigned at least one new number.
    pub numbered_early: usize,
}

/// The touched set of `tu`, which has no error and is complete.
pub(crate) fn touched_set(
    fe: &FrontEndSettings<'_>,
    ParsedTu { ast, oven, .. }: &mut ParsedTu,
    out: &UnitOutcome,
) -> Result<TouchedSet, CodegenError> {
    let mut options = fe.options.clone();
    options.record_touched = true;
    options.debug.main_id = fe.main;
    oven.set_clang_compat(options.clang_compat);
    let Emitted { module, touched, .. } =
        kiln_codegen::emit_recording(ast, oven, fe.target, &options, Some(fe.sm));
    module?;
    let Touched {
        functions,
        variables,
        vtables,
        layouts,
        own,
        unaccounted,
        deferred_specs,
        unplaced_numbers,
        numbered_early,
    } = touched.unwrap_or_default();
    let mut all: Vec<Touch> = Vec::new();
    let vtables = vtables.into_iter().map(|d| (d, None)).collect();
    for (what, set) in [
        (Use::Function, functions),
        (Use::Variable, variables),
        (Use::Vtable, vtables),
        (Use::Layout, layouts),
    ] {
        all.extend(set.into_iter().map(|(decl, reader)| Touch { what, decl, reader }));
    }
    let mut touched = BTreeMap::new();
    for t in &all {
        *touched.entry(t.what).or_default() += 1;
    }
    let names = AstNames::for_keys(ast, fe.sm);
    Ok(TouchedSet {
        unplaced_numbers,
        numbered_early,
        unknown: out.unknown,
        touched,
        report: check_touched(ast, fe.sm, &fe.config, out, &all),
        own: own.into_iter().map(|(k, n)| (format!("{k:?}"), n)).collect(),
        unaccounted,
        deferred_specs: deferred_specs.into_iter().map(|d| names.decl_key(d)).collect(),
    })
}

/// What [`touched_set`] needs of a [`FrontEnd`], which borrows the tree.
pub(crate) struct FrontEndSettings<'a> {
    pub(crate) sm: &'a SourceManager,
    pub(crate) target: &'a Target,
    pub(crate) main: Option<FileId>,
    pub(crate) options: CodegenOptions,
    pub(crate) config: OutcomeConfig,
}

/// Why no row of the run can be trusted.
fn unknown(fe: &FrontEnd<'_, '_>) -> Option<UnknownReason> {
    if !fe.error_diags.is_empty() {
        return Some(UnknownReason::UnitHasErrors);
    }
    match fe.unit_end {
        UnitEnd::Complete => None,
        UnitEnd::CutShort(_) | UnitEnd::NotParsed => Some(UnknownReason::UnitCutShort),
    }
}

pub(crate) fn walker_config(fe: &FrontEnd<'_, '_>, options: &CodegenOptions) -> OutcomeConfig {
    // A check that traps has no data. The other sanitizers write no place.
    let SanitizeOptions {
        kinds,
        trap,
        recover: _,
        merge: _,
        use_after_scope: _,
        cplusplus: _,
        cxx20: _,
        coverage: _,
    } = options.sanitize;
    let reports = kinds.intersect(SanitizerSet::TRAPPING_SUPPORTED).without(trap);
    OutcomeConfig {
        literal_table: fe.args.builtin_literals,
        reflection_mangling: options.reflection_mangling,
        // The metadata's options are not in `options`: code generation gets
        // them from the end of the parse.
        node_places: !reports.is_empty()
            || options.coverage.mapping
            || fe.args.codegen.mason_meta.is_some(),
        // Of the whole unit: the entry refuses a precompiled header.
        ordered_pragmas: fe.parse_options.decl_extents,
        visibility: kiln_codegen::visibility_options(options),
        emission: kiln_codegen::emission_opts(options),
        static_destructors: options.static_destructors,
    }
}

/// What [`unit_outcome`] gives the walker for `fe`, for a test that calls
/// the walker itself.
#[doc(hidden)]
#[must_use]
pub fn walker_config_of(fe: &FrontEnd<'_, '_>) -> OutcomeConfig {
    walker_config(fe, &codegen_options(fe))
}

/// The options that the compiler driver gives code generation for the
/// command line of `fe`.
pub(crate) fn codegen_options(fe: &FrontEnd<'_, '_>) -> CodegenOptions {
    let tc = crate::quiet_toolchain_of(fe.args);
    let feats = crate::features::resolve(fe.args, &tc.target).0;
    // The input's name reaches only fields that are not read.
    crate::codegen_cmd::unit_codegen_options(fe.args, fe.lang, &tc, &feats, "-")
}

/// The pragmas whose place among the declarations matters, in order. The
/// front end records them with declaration extents on and not otherwise.
/// What they did to the tree is in the walker's part of the unit's digest
/// in both cases, and one that did nothing to it makes that part unknown
/// when it is not here.
fn ordered_pragmas(fe: &FrontEnd<'_, '_>, map: OutcomeMap<'_>) -> Result<String, UnknownReason> {
    let mut s = String::new();
    for kiln_sema::OrderedPragmaEvent { loc: _, kind, targets } in fe.ordered_pragmas {
        // Even a pragma that attached no attribute contributes these names.
        if *kind == kiln_sema::OrderedPragmaKind::Weak {
            for name in targets {
                map.check_symbol_text(name.as_bytes())?;
            }
        }
        // The location is a position, not a fact of the unit.
        let _ = write!(s, "{}{targets:?}", kind.as_str());
    }
    Ok(s)
}

/// The settings that reach code generation or the constant evaluator, as
/// `name=value` text.
#[derive(Debug, Default)]
struct Settings(String);

impl Settings {
    fn add(&mut self, name: &str, value: &dyn Debug) {
        let _ = writeln!(self.0, "{name}={value:?}");
    }
}

/// Adds the listed variables to a [`Settings`] by their names.
macro_rules! read {
    ($to:ident: $($field:ident),+ $(,)?) => {
        $($to.add(stringify!($field), $field);)+
    };
}

/// One digest of the command line, the target and the kiln build. All of the
/// command line is in it but the options that [`command_line`] names as not
/// read.
fn config(fe: &FrontEnd<'_, '_>, options: &CodegenOptions) -> u128 {
    let mut s = Settings::default();
    s.add("build", &crate::version::build_id());
    let OutcomeConfig {
        literal_table,
        // With it the unit has no rows.
        node_places: _,
        ordered_pragmas,
        // From `options`, which `code_generation` reads.
        visibility: _,
        reflection_mangling: _,
        emission: _,
        static_destructors: _,
    } = walker_config(fe, options);
    s.add("ordered pragmas recorded", &ordered_pragmas);
    s.add("literal table", &literal_table);
    command_line(&mut s, fe.args);
    // What the settings above become with the toolchain and the machine.
    language(&mut s, fe.lang);
    target(&mut s, fe.target);
    parse(&mut s, fe.parse_options);
    evaluator(&mut s, &fe.args.constexpr.limits());
    code_generation(&mut s, options);
    fnv1a_128(&s.0)
}

/// Takes a structure of options apart and adds those after `read` to a
/// [`Settings`]. The pattern has every field: a new one does not compile
/// until it is in a list. Those after `apart` are bound for the caller.
macro_rules! options {
    ($to:ident, $of:ident: $ty:ident;
     read $($read:ident)+;
     $(apart $($apart:ident)+;)?
     $(not read $($not:ident)+;)+) => {
        let $ty { $($read,)+ $($($apart,)+)? $($($not: _,)+)+ } = $of;
        $($to.add(stringify!($read), $read);)+
    };
}

/// Every option of the command line. The passes, their flags and the
/// command lines of the LLVM tools are made from [`Args`] and the toolchain
/// alone, so an option that is read here cannot reach them unnoticed.
fn command_line(s: &mut Settings, args: &Args) {
    options! {
        s, args: Args;
        read mode host_call_test_handler host_calls_visible permissive range_for_ext_temps
            contract_semantic contract_checks outline_expansions std ansi macro_prefix_map
            new_bound_check rtti_local_marker check_new elide_constructors llvm_dir stdlib
            experimental_library target trigraphs dollars reproducible_time source_path_style
            reflection_mangling backend hod codegen fp coverage link asm opt_flag
            disable_llvm_passes sanitize_merge_written outline_atomics march mcpu fixed_x18
            general_regs_only sve_vector_bits target_features x86_feature_flags
            omit_frame_pointer omit_leaf_frame_pointer strict_aliasing lax_vector_conversions
            auto_var_init auto_var_init_max_size visibility visibility_ms_compat
            invalid_visibility visibility_inlines_hidden semantic_interposition
            direct_access_external_data no_builtin_names;
        apart predef constexpr sanitize;
        // The words as given: every option in them is in a field of its own.
        not read argv argv0 launcher program gcc_ignored_options gcc_ignored_words
            clang_install_dir_option clang_no_canonical_prefixes clang_driver_mode_option
            clang_config probe version help verbose print_resource_dir print_commands;
        // Input files, and what the preprocessor makes of them: the text that
        // comes of it is in the rows.
        not read inputs macros dirs frameworks embed_dirs includes imacros iprefix prefixed_dirs
            nostdinc nostdincxx nostdlibinc nobuiltininc sysroot isysroot resource_dir
            gcc_toolchain gcc_install_dir pch module_files nameless_module_files
            prebuilt_module_paths module_header header_unit_main;
        // The output, its kind and its name, and dependency files.
        not read output action compile phase_args precompile print deps module_output
            modules_cache_path module_cache modules_prune_interval modules_prune_after scan_deps
            bmi_kind bmi_image bmi_image_census bmi_image_census_all;
        // The state of the process. What is read from the environment is
        // below, resolved.
        not read command_directory working_directory work_dir env input_files no_side_outputs;
        // Diagnostics and reports.
        not read errors diag_args quiet_unused_arguments no_unused verify time_trace
            memory_report no_crash_diagnostics crash_diagnostics_dir crash_for_testing cfg_stats
            cfg_max_elems;
        // Limits whose excess is an error.
        not read templ;
        // Tables kept beside the tree, and dumps.
        not read dump_ast dump_ast_filter dump_record_layouts dump_vtable_layouts dump_cfg
            dump_used_but_undefined dump_written_refs dump_written_ref_census
            dump_selection_coverage dump_written_ref_spellings dump_key_entities
            dump_deduction_inputs written_refs written_ref_keys written_ref_marks discard_check
            static_init_facts clause_extents fn_names dump_fn_names odr_uses drain_inst_chains
            dump_odr_uses odr_uses_off dump_decl_extents dump_expr_extents dump_stmt_extents
            dump_friend_forms dump_friend_bindings pp_record pp_record_scope
            pp_record_resolve_skipped dump_pp_record dump_pp_record_source_order
            dump_pp_record_fates pp_shadow_volatile pp_shadow_havoc pp_shadow_params
            no_ns_layout;
        // Read by themselves in `walker_config`.
        not read builtin_literals decl_extents;
        // Debug information, which an outcome says nothing about.
        not read debug;
        // Checks of kiln itself.
        not read omit_completion_places verify_subst_failed;
    }
    options! {
        s, predef: PredefArgs;
        read opt ofast exceptions rtti char8_t char_signed pic freestanding no_builtin pthread
            threadsafe_statics sized_deallocation aligned_allocation new_alignment short_enums
            coro_aligned_allocation no_inline gnu89_inline reflection contracts contracts_flag
            clang_compat;
        // Which programs are accepted.
        not read access_control;
        // Where `clang_compat` comes from.
        not read clang_compat_source;
    }
    options! {
        s, constexpr: ConstexprOpts;
        read steps depth memory;
        // Reports.
        not read backtrace_limit report stats profile profile_limit split;
    }
    s.add("sanitizers", &sanitize.settings());
    // `-fkiln-backend=` or the environment's.
    s.add("selected backend", &crate::hod::selected(args));
}

/// What [`config`] reads of `args` alone.
#[cfg(test)]
pub(crate) fn command_line_text(args: &Args) -> String {
    let mut s = Settings::default();
    command_line(&mut s, args);
    s.0
}

fn language(s: &mut Settings, l: &LangStd) {
    let LangStd { base, cplusplus, gnu, lex, c } = l;
    read!(s: base, cplusplus, gnu, lex, c);
}

fn target(s: &mut Settings, t: &Target) {
    // All of it: layouts, calling conventions and mangling depend on it.
    let Target {
        triple,
        types,
        pointer_size,
        data_member_pointer_size,
        function_member_pointer_size,
        max_align_t_size,
        max_align_t_align,
        default_new_align,
        biggest_align,
        big_endian,
        unnamed_bitfield_affects_align,
        bit_int_max_align_bits,
        bit_int_max_width,
        max_atomic_promote_bits,
        max_vector_align_bits,
        has_float128,
        has_fp16,
    } = t;
    read!(s: triple, types, pointer_size, data_member_pointer_size);
    read!(s: function_member_pointer_size, max_align_t_size, max_align_t_align);
    read!(s: default_new_align, biggest_align, big_endian, unnamed_bitfield_affects_align);
    read!(s: bit_int_max_align_bits, bit_int_max_width, max_atomic_promote_bits);
    read!(s: max_vector_align_bits, has_float128, has_fp16);
}

fn evaluator(s: &mut Settings, l: &ConstexprLimits) {
    // Not read: how much of a failure's backtrace is shown, and what is
    // measured.
    let ConstexprLimits { budget, backtrace_limit: _, profile: _, split: _ } = l;
    // Not read: the size of a cache.
    let Budget { steps, depth, bytes, memo_entries: _ } = budget;
    read!(s: steps, depth, bytes);
}

fn parse(s: &mut Settings, o: &ParseOptions) {
    let ParseOptions {
        std,
        c,
        exceptions,
        rtti,
        gnu,
        gnu89_inline,
        reflection,
        coro_aligned_allocation,
        clang_compat,
        cf_protection_branch,
        gnu_lib_builtins,
        no_builtin,
        no_builtin_fns,
        freestanding,
        sized_deallocation,
        aligned_allocation,
        short_enums,
        char8,
        fp,
        fp_eval_on_command_line,
        complex_promoted,
        sve,
        sve_vector_bits,
        availability_target,
        target_features,
        x86_features,
        contract_semantic,
        contract_checks,
        contracts,
        // Which programs are accepted, and what sema makes of them.
        access_control: _,
        lax_vector_conversions: _,
        permissive: _,
        range_for_ext_temps: _,
        ns_token_rewrites: _,
        prefix: _,
        header_unit: _,
        // Limits whose excess is an error, and reports.
        inst_limits: _,
        inst_report: _,
        cfg_dump: _,
        cfg_stats: _,
        cfg_max_elems: _,
        // Functions of the target, which is read whole.
        aarch64_cpu_valid: _,
        target_attr_features: _,
        // Tables kept beside the tree.
        keep_tokens: _,
        written_refs: _,
        written_ref_keys: _,
        written_ref_marks: _,
        omit_completion_places: _,
        discard_check: _,
        static_init_facts: _,
        fn_names: _,
        odr_uses: _,
        drain_inst_chains: _,
        // Read by itself: `ordered pragmas recorded`.
        decl_extents: _,
        ns_layout: _,
        clause_extents: _,
        token_table: _,
        record_carried: _,
        record_image: _,
        image_census: _,
        // Checks of kiln itself.
        fn_names_verify: _,
        decl_order_verify: _,
        verify_lexical_lists: _,
        fault_lexical_lists: _,
        verify_held_vars: _,
        full_deduction: _,
        full_redecl_scan: _,
        fault_no_boundary: _,
        fault_skip_nns_probe: _,
        verify_subst_failed: _,
        verify_written_refs: _,
        verify_odr_uses: _,
    } = o;
    read!(s: std, c, exceptions, rtti, gnu, gnu89_inline, reflection, coro_aligned_allocation);
    read!(s: clang_compat, cf_protection_branch, gnu_lib_builtins, no_builtin, no_builtin_fns);
    read!(s: freestanding, sized_deallocation, aligned_allocation, short_enums, char8, fp);
    read!(s: fp_eval_on_command_line, complex_promoted, sve, sve_vector_bits);
    read!(s: availability_target, target_features, x86_features, contract_semantic);
    read!(s: contract_checks, contracts);
}

fn code_generation(s: &mut Settings, o: &CodegenOptions) {
    let CodegenOptions {
        c,
        exceptions,
        bad_array_new_length,
        rtti_local_name_marker,
        check_new,
        contract_checks,
        elide_constructors,
        dynamic_exception_specs,
        rtti,
        outline_atomics,
        tls_model,
        target_features,
        target_cpu_features,
        target_features_written,
        sve,
        sve_vector_bits,
        complex_range,
        fp,
        fp_denormal,
        opt_level,
        opt_size,
        strict_aliasing,
        clang_compat,
        llvm_major,
        omit_frame_pointer,
        omit_leaf_frame_pointer,
        auto_var_init,
        auto_var_init_max_size,
        auto_var_init_implicit,
        visibility,
        type_visibility,
        inlines_hidden,
        reloc,
        semantic_interposition,
        direct_access_external_data,
        stack_protector,
        unwind_tables,
        static_destructors,
        no_plt,
        common,
        gnu89_inline,
        wrapv,
        wrapv_pointer,
        trapv,
        trapv_handler,
        null_pointer_is_valid,
        finite_loops,
        stack_reuse,
        lifetime_dse,
        disable_tail_calls,
        function_align,
        no_builtin,
        no_builtin_fns,
        target_cpu,
        tune_cpu,
        no_inline,
        code_model,
        large_data_threshold,
        reflection_mangling,
        outline_expansions,
        contract_default_handler,
        cxx_modules,
        coverage,
        hardening,
        sanitize,
        ignorelist,
        coverage_lists,
        lto,
        lto_module_flags,
        // The input's name and the compiler's.
        source_filename: _,
        ident: _,
        // A function of the target, which is read whole.
        target_attr: _,
        // Debug information, which an outcome says nothing about.
        debug: _,
        // A unit with link-time metadata has no rows (`walker_config`).
        mason_meta: _,
        // Checks of kiln itself.
        check_start_order: _,
        verify_odr_uses: _,
        verify_use_marks: _,
        record_touched: _,
    } = o;
    read!(s: c, exceptions, bad_array_new_length, rtti_local_name_marker, check_new);
    read!(s: contract_checks, elide_constructors, dynamic_exception_specs, rtti);
    read!(s: outline_atomics, tls_model, target_features, target_cpu_features);
    read!(s: target_features_written, sve, sve_vector_bits, complex_range, fp, fp_denormal);
    read!(s: opt_level, opt_size, strict_aliasing, clang_compat, llvm_major);
    read!(s: omit_frame_pointer, omit_leaf_frame_pointer, auto_var_init);
    read!(s: auto_var_init_max_size, auto_var_init_implicit, visibility, type_visibility);
    read!(s: inlines_hidden, reloc, semantic_interposition, direct_access_external_data);
    read!(s: stack_protector, unwind_tables, static_destructors, no_plt, common, gnu89_inline);
    read!(s: wrapv, wrapv_pointer, trapv, trapv_handler, null_pointer_is_valid, finite_loops);
    read!(s: stack_reuse, lifetime_dse, disable_tail_calls, function_align, no_builtin);
    read!(s: no_builtin_fns, target_cpu, tune_cpu, no_inline, code_model);
    read!(s: large_data_threshold, reflection_mangling, outline_expansions);
    read!(s: contract_default_handler, cxx_modules, hardening, sanitize, ignorelist);
    read!(s: coverage_lists, lto, lto_module_flags);
    coverage_instrumentation(s, coverage);
}

fn coverage_instrumentation(s: &mut Settings, o: &CoverageOptions) {
    let CoverageOptions {
        gcov,
        instr,
        instr_path,
        mapping,
        // Paths and source ranges, which only the coverage map holds.
        skipped: _,
        expanded: _,
        comp_dir: _,
        prefix_map: _,
    } = o;
    // Not the files gcov names: they follow the input's name.
    s.add("gcov", &gcov.is_some());
    read!(s: instr, instr_path, mapping);
}
