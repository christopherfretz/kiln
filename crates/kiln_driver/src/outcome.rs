//! The outcome of a front-end run (spec/driver.md "Outcome entry"): the
//! digests of `kiln_sema::outcome` with what the command line, the target
//! and the end of the run add to them.

use std::fmt::{Debug, Write as _};

use kiln_abi::Target;
use kiln_abi::odr::fnv1a_128;
use kiln_codegen::{CodegenOptions, CoverageOptions};
use kiln_oven::Budget;
use kiln_parse::{ConstexprLimits, ParseOptions};

pub use kiln_sema::outcome::{
    Comparison, Components, Digest, EditSide, EntityInfo, NoRowStream, NodeInfo, NodeKind,
    OutcomeBytesError, OutcomeMap, Place, Row, RowKind, RowPair, RowState, RowStream, RowVerdict,
    SCHEME, StreamDifference, StreamNode, Uncovered, UnitOutcome, UnitVerdict, UnknownReason,
    compare, first_difference,
};
use kiln_sema::outcome::{OutcomeConfig, unit_outcome as walk};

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
/// (`FrontEndOptions::default()` is enough). A unit with an error, one that
/// was cut short, one in C, one that imports a module and a map into or out
/// of `std` give an outcome without rows whose
/// [`UnitOutcome::unknown`] is the reason.
#[must_use]
pub fn unit_outcome(fe: &FrontEnd<'_, '_>, map: OutcomeMap<'_>) -> UnitOutcome {
    let config = config(fe);
    if let Some(reason) = unknown(fe) {
        // The tree of such a unit is not walked.
        return UnitOutcome {
            scheme: SCHEME,
            config,
            unknown: Some(reason),
            unit: RowState::Unknown(reason),
            rows: std::collections::BTreeMap::new(),
            unkeyed: Vec::new(),
            entities: std::collections::BTreeMap::new(),
        };
    }
    let mut out = walk(fe.ast, fe.sm, &walker_config(fe), map);
    // What the walker's holds is in this one.
    out.config = config;
    if let RowState::Digest(items) = &mut out.unit {
        items.core = fnv1a_128(&format!("{:032x}{}", items.core, ordered_pragmas(fe)));
    }
    out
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
    kiln_sema::outcome::row_stream(fe.ast, fe.sm, map, key)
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

const fn walker_config(fe: &FrontEnd<'_, '_>) -> OutcomeConfig {
    OutcomeConfig {
        literal_table: fe.args.builtin_literals,
        // Of the whole unit: the entry refuses a precompiled header.
        ordered_pragmas: fe.parse_options.decl_extents,
    }
}

/// The pragmas whose place among the declarations matters, in order. The
/// front end records them with declaration extents on and not otherwise.
/// What they did to the tree is in the walker's part of the unit's digest
/// in both cases, and one that did nothing to it makes that part unknown
/// when it is not here.
fn ordered_pragmas(fe: &FrontEnd<'_, '_>) -> String {
    let mut s = String::new();
    for kiln_sema::OrderedPragmaEvent { loc: _, kind, targets } in fe.ordered_pragmas {
        // The location is a position, not a fact of the unit.
        let _ = write!(s, "{}{targets:?}", kind.as_str());
    }
    s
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
fn config(fe: &FrontEnd<'_, '_>) -> u128 {
    let mut s = Settings::default();
    s.add("build", &crate::version::build_id());
    let OutcomeConfig { literal_table, ordered_pragmas } = walker_config(fe);
    s.add("ordered pragmas recorded", &ordered_pragmas);
    s.add("literal table", &literal_table);
    command_line(&mut s, fe.args);
    // What the settings above become with the toolchain and the machine.
    language(&mut s, fe.lang);
    target(&mut s, fe.target);
    parse(&mut s, fe.parse_options);
    evaluator(&mut s, &fe.args.constexpr.limits());
    let tc = crate::quiet_toolchain_of(fe.args);
    let feats = crate::features::resolve(fe.args, &tc.target).0;
    // The input's name reaches only fields that are not read.
    let options = crate::codegen_cmd::unit_codegen_options(fe.args, fe.lang, &tc, &feats, "-");
    code_generation(&mut s, &options);
    fnv1a_128(&s.0)
}

/// Every option of the command line. The passes, their flags and the
/// command lines of the LLVM tools are made from [`Args`] and the toolchain
/// alone, so an option that is read here cannot reach them unnoticed. The
/// structure is taken apart field by field: a new option does not compile
/// until it is read or is on the list below of what is not.
fn command_line(s: &mut Settings, args: &Args) {
    let Args {
        mode,
        host_call_test_handler,
        host_calls_visible,
        permissive,
        range_for_ext_temps,
        contract_semantic,
        contract_checks,
        outline_expansions,
        std,
        ansi,
        macro_prefix_map,
        new_bound_check,
        rtti_local_marker,
        check_new,
        elide_constructors,
        llvm_dir,
        stdlib,
        experimental_library,
        target,
        predef,
        trigraphs,
        dollars,
        reproducible_time,
        source_path_style,
        reflection_mangling,
        backend,
        hod,
        constexpr,
        codegen,
        fp,
        sanitize,
        coverage,
        link,
        asm,
        opt_flag,
        disable_llvm_passes,
        sanitize_merge_written,
        outline_atomics,
        march,
        mcpu,
        fixed_x18,
        general_regs_only,
        sve_vector_bits,
        target_features,
        x86_feature_flags,
        omit_frame_pointer,
        omit_leaf_frame_pointer,
        strict_aliasing,
        lax_vector_conversions,
        auto_var_init,
        auto_var_init_max_size,
        visibility,
        visibility_ms_compat,
        invalid_visibility,
        visibility_inlines_hidden,
        semantic_interposition,
        direct_access_external_data,
        no_builtin_names,
        // The words as given: every option in them is in a field of its own.
        argv: _,
        argv0: _,
        launcher: _,
        program: _,
        gcc_ignored_options: _,
        gcc_ignored_words: _,
        clang_install_dir_option: _,
        clang_no_canonical_prefixes: _,
        clang_driver_mode_option: _,
        clang_config: _,
        probe: _,
        version: _,
        help: _,
        verbose: _,
        print_resource_dir: _,
        print_commands: _,
        // Input files, and what the preprocessor makes of them: the text that
        // comes of it is in the rows.
        inputs: _,
        macros: _,
        dirs: _,
        frameworks: _,
        embed_dirs: _,
        includes: _,
        imacros: _,
        iprefix: _,
        prefixed_dirs: _,
        nostdinc: _,
        nostdincxx: _,
        nostdlibinc: _,
        nobuiltininc: _,
        sysroot: _,
        isysroot: _,
        resource_dir: _,
        gcc_toolchain: _,
        gcc_install_dir: _,
        pch: _,
        module_files: _,
        nameless_module_files: _,
        prebuilt_module_paths: _,
        module_header: _,
        header_unit_main: _,
        // The output, its kind and its name, and dependency files.
        output: _,
        action: _,
        compile: _,
        phase_args: _,
        precompile: _,
        print: _,
        deps: _,
        module_output: _,
        modules_cache_path: _,
        module_cache: _,
        modules_prune_interval: _,
        modules_prune_after: _,
        scan_deps: _,
        bmi_kind: _,
        bmi_image: _,
        bmi_image_census: _,
        bmi_image_census_all: _,
        // The state of the process. What is read from the environment is
        // below, resolved.
        command_directory: _,
        working_directory: _,
        work_dir: _,
        env: _,
        input_files: _,
        no_side_outputs: _,
        // Diagnostics and reports.
        errors: _,
        diag_args: _,
        quiet_unused_arguments: _,
        no_unused: _,
        verify: _,
        time_trace: _,
        memory_report: _,
        no_crash_diagnostics: _,
        crash_diagnostics_dir: _,
        crash_for_testing: _,
        cfg_stats: _,
        cfg_max_elems: _,
        // Limits whose excess is an error.
        templ: _,
        // Tables kept beside the tree, and dumps.
        dump_ast: _,
        dump_ast_filter: _,
        dump_record_layouts: _,
        dump_vtable_layouts: _,
        dump_cfg: _,
        dump_used_but_undefined: _,
        dump_written_refs: _,
        dump_written_ref_census: _,
        dump_selection_coverage: _,
        dump_written_ref_spellings: _,
        dump_key_entities: _,
        dump_deduction_inputs: _,
        written_refs: _,
        written_ref_keys: _,
        written_ref_marks: _,
        discard_check: _,
        static_init_facts: _,
        clause_extents: _,
        fn_names: _,
        dump_fn_names: _,
        odr_uses: _,
        drain_inst_chains: _,
        dump_odr_uses: _,
        odr_uses_off: _,
        dump_decl_extents: _,
        dump_expr_extents: _,
        dump_stmt_extents: _,
        dump_friend_forms: _,
        dump_friend_bindings: _,
        pp_record: _,
        pp_record_scope: _,
        pp_record_resolve_skipped: _,
        dump_pp_record: _,
        dump_pp_record_source_order: _,
        dump_pp_record_fates: _,
        pp_shadow_volatile: _,
        pp_shadow_havoc: _,
        pp_shadow_params: _,
        no_ns_layout: _,
        // Read by themselves in `walker_config`.
        builtin_literals: _,
        decl_extents: _,
        // Debug information, which an outcome says nothing about.
        debug: _,
        // Checks of kiln itself.
        omit_completion_places: _,
        verify_subst_failed: _,
    } = args;
    read!(s: mode, host_call_test_handler, host_calls_visible, permissive, range_for_ext_temps);
    read!(s: contract_semantic, contract_checks, outline_expansions, std, ansi);
    read!(s: macro_prefix_map, new_bound_check, rtti_local_marker, check_new);
    read!(s: elide_constructors, llvm_dir, stdlib, experimental_library, target, trigraphs);
    read!(s: dollars, reproducible_time, source_path_style, reflection_mangling, backend, hod);
    read!(s: codegen, fp, coverage, link, asm, opt_flag, disable_llvm_passes);
    read!(s: sanitize_merge_written, outline_atomics, march, mcpu, fixed_x18, general_regs_only);
    read!(s: sve_vector_bits, target_features, x86_feature_flags, omit_frame_pointer);
    read!(s: omit_leaf_frame_pointer, strict_aliasing, lax_vector_conversions, auto_var_init);
    read!(s: auto_var_init_max_size, visibility, visibility_ms_compat, invalid_visibility);
    read!(s: visibility_inlines_hidden, semantic_interposition, direct_access_external_data);
    read!(s: no_builtin_names);
    let PredefArgs {
        opt,
        ofast,
        exceptions,
        rtti,
        char8_t,
        char_signed,
        pic,
        freestanding,
        no_builtin,
        pthread,
        threadsafe_statics,
        sized_deallocation,
        aligned_allocation,
        new_alignment,
        short_enums,
        coro_aligned_allocation,
        no_inline,
        gnu89_inline,
        reflection,
        contracts,
        contracts_flag,
        clang_compat,
        // Which programs are accepted.
        access_control: _,
        // Where `clang_compat` comes from.
        clang_compat_source: _,
    } = predef;
    read!(s: opt, ofast, exceptions, rtti, char8_t, char_signed, pic, freestanding, no_builtin);
    read!(s: pthread, threadsafe_statics, sized_deallocation, aligned_allocation);
    read!(s: new_alignment, short_enums, coro_aligned_allocation, no_inline, gnu89_inline);
    read!(s: reflection, contracts, contracts_flag, clang_compat);
    let ConstexprOpts {
        steps,
        depth,
        memory,
        // Reports.
        backtrace_limit: _,
        report: _,
        stats: _,
        profile: _,
        profile_limit: _,
        split: _,
    } = constexpr;
    read!(s: steps, depth, memory);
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
        // Debug information and link-time metadata, which an outcome says
        // nothing about.
        debug: _,
        mason_meta: _,
        // Checks of kiln itself.
        check_start_order: _,
        verify_odr_uses: _,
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
