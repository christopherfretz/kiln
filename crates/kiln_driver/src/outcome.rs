//! The outcome of a front-end run (spec/driver.md "Outcome entry"): the
//! digests of `kiln_sema::outcome` with what the command line, the target
//! and the end of the run add to them.

use std::fmt::{Debug, Write as _};

use kiln_abi::Target;
use kiln_abi::odr::fnv1a_128;
use kiln_ast::sanitize::SanitizerSet;
use kiln_codegen::{CodegenOptions, CoverageOptions, SanitizeOptions};
use kiln_oven::Budget;
use kiln_parse::{ConstexprLimits, ParseOptions};

pub use kiln_sema::outcome::{
    Comparison, Components, Digest, EditSide, EntityInfo, NoRowStream, NodeInfo, NodeKind,
    OutcomeBytesError, OutcomeMap, Place, Row, RowKind, RowPair, RowState, RowStream, RowVerdict,
    SCHEME, StreamDifference, StreamNode, Uncovered, UnitOutcome, UnitVerdict, UnknownReason,
    compare, first_difference,
};
use kiln_sema::outcome::{OutcomeConfig, unit_outcome as walk};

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
            rows: std::collections::BTreeMap::new(),
            unkeyed: Vec::new(),
            entities: std::collections::BTreeMap::new(),
            init_order: RowState::Unknown(reason),
        };
    }
    let mut out = walk(fe.ast, fe.sm, &walker_config(fe, &options), map);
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
    let cfg = walker_config(fe, &codegen_options(fe));
    kiln_sema::outcome::row_stream(fe.ast, fe.sm, &cfg, map, key)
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

fn walker_config(fe: &FrontEnd<'_, '_>, options: &CodegenOptions) -> OutcomeConfig {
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
        // The metadata's options are not in `options`: code generation gets
        // them from the end of the parse.
        node_places: !reports.is_empty()
            || options.coverage.mapping
            || fe.args.codegen.mason_meta.is_some(),
        // Of the whole unit: the entry refuses a precompiled header.
        ordered_pragmas: fe.parse_options.decl_extents,
    }
}

/// The options that the compiler driver gives code generation for the
/// command line of `fe`.
fn codegen_options(fe: &FrontEnd<'_, '_>) -> CodegenOptions {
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

/// One digest of the command line and the target as far as code generation
/// or the constant evaluator reads them, and of the kiln build. The
/// structures below are taken apart field by field: a new option does not
/// compile until it is classed. An option that only changes which
/// declarations or trees sema builds is not read: the rows hold those.
fn config(fe: &FrontEnd<'_, '_>, options: &CodegenOptions) -> u128 {
    let mut s = Settings::default();
    s.add("build", &crate::version::build_id());
    // With `node_places` the unit has no rows.
    let OutcomeConfig { literal_table, node_places: _, ordered_pragmas } =
        walker_config(fe, options);
    s.add("ordered pragmas recorded", &ordered_pragmas);
    s.add("literal table", &literal_table);
    language(&mut s, fe.lang);
    target(&mut s, fe.target);
    parse(&mut s, fe.parse_options);
    evaluator(&mut s, &fe.args.constexpr.limits());
    code_generation(&mut s, options);
    fnv1a_128(&s.0)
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
