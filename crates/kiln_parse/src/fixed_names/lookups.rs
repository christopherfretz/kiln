//! Fixed lookups and declaration-name tests. Keep sites relative to
//! crates/ so callers can audit a row without a particular source checkout.

use super::{Lookup, NameClass};
use kiln_ast::class::CmpCategory;

/// One reason a declaration spelling matters. Several sites can use the
/// same spelling, even with different lookup rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedLookup {
    /// Unqualified spelling, or the prefix when [`Self::is_prefix`] is true.
    pub spelling: &'static str,
    /// A lookup scope or `SpecialDeclaration` for recognition by name.
    pub class: NameClass,
    /// Source file under `crates/`.
    pub site: &'static str,
}

pub(super) const UBSAN_PREFIX: &str = "__ubsan_handle_";

impl FixedLookup {
    /// Whether this row stands for names starting with the given spelling.
    pub fn is_prefix(self) -> bool {
        self.spelling == UBSAN_PREFIX
    }
}

use Lookup::{Global, Member, Namespace, Std, StdMeta, StdRanges, Unqualified};
use NameClass::{LookedUp, SpecialDeclaration as Special};

// Group by source and operation. Splitting these static groups needs
// neither a translation unit nor a symbol interner.
const GROUPS: &[(NameClass, &str, &str)] = &[
    (LookedUp(Global), "kiln_sema/src/builtins.rs", "std FILE"),
    (LookedUp(Std), "kiln_sema/src/builtins.rs", "source_location"),
    (
        LookedUp(Member),
        "kiln_sema/src/builtins.rs",
        "__impl _M_file_name _M_function_name _M_line _M_column",
    ),
    (LookedUp(Global), "kiln_sema/src/rtti.rs", "std"),
    (LookedUp(Std), "kiln_sema/src/rtti.rs", "type_info"),
    (LookedUp(Global), "kiln_sema/src/templ/auto.rs", "std"),
    (LookedUp(Std), "kiln_sema/src/templ/auto.rs", "initializer_list"),
    (LookedUp(Global), "kiln_sema/src/coroutine.rs", "std"),
    (LookedUp(Std), "kiln_sema/src/coroutine.rs", "coroutine_traits coroutine_handle nothrow"),
    (LookedUp(Member), "kiln_sema/src/coroutine.rs", "promise_type from_address address"),
    (
        LookedUp(Unqualified),
        "kiln_sema/src/coroutine.rs",
        "__builtin_coro_frame __builtin_coro_size __builtin_coro_align __builtin_coro_free",
    ),
    (LookedUp(Global), "kiln_sema/src/class/compare/mod.rs", "std"),
    (LookedUp(Global), "kiln_sema/src/class/special/define.rs", "__builtin_memcpy"),
    (LookedUp(Global), "kiln_sema/src/struct_bind.rs", "std"),
    (LookedUp(Member), "kiln_sema/src/struct_bind.rs", "type value"),
    (LookedUp(Member), "kiln_sema/src/decl.rs", "size data"),
    (LookedUp(Global), "kiln_sema/src/alloc_decl.rs", "std"),
    (LookedUp(Std), "kiln_sema/src/alloc_decl.rs", "align_val_t"),
    (LookedUp(Global), "kiln_sema/src/new_delete.rs", "std"),
    (LookedUp(Std), "kiln_sema/src/new_delete.rs", "align_val_t"),
    (LookedUp(Global), "kiln_sema/src/overload/alloc.rs", "std"),
    (LookedUp(Std), "kiln_sema/src/overload/alloc.rs", "type_identity"),
    (LookedUp(Global), "kiln_sema/src/overload/adl.rs", "std"),
    (LookedUp(Std), "kiln_sema/src/overload/adl.rs", "meta"),
    (LookedUp(StdMeta), "kiln_sema/src/overload/adl.rs", "operators"),
    (LookedUp(Member), "kiln_sema/src/templ/builtins/traits/invocable.rs", "get"),
    (LookedUp(Member), "kiln_sema/src/templ/builtins/traits/library.rs", "type value"),
    (LookedUp(Global), "kiln_sema/src/meta/define.rs", "std"),
    (LookedUp(Std), "kiln_sema/src/meta/define.rs", "meta"),
    (LookedUp(StdMeta), "kiln_sema/src/meta/define.rs", "data_member_options"),
    (
        LookedUp(Member),
        "kiln_sema/src/meta/define.rs",
        "name alignment bit_width no_unique_address",
    ),
    (LookedUp(Global), "kiln_sema/src/meta/recipe.rs", "std"),
    (LookedUp(Std), "kiln_sema/src/meta/recipe.rs", "meta"),
    (LookedUp(StdMeta), "kiln_sema/src/meta/recipe.rs", "exception"),
    (LookedUp(Global), "kiln_sema/src/meta/iterate.rs", "std"),
    (LookedUp(Std), "kiln_sema/src/meta/iterate.rs", "ranges vector"),
    (LookedUp(StdRanges), "kiln_sema/src/meta/iterate.rs", "range_value_t"),
    (LookedUp(Member), "kiln_sema/src/meta/iterate.rs", "emplace_back"),
    (LookedUp(Std), "kiln_sema/src/meta/value.rs", "array"),
    (
        LookedUp(Std),
        "kiln_sema/src/meta/traits.rs",
        "is_swappable_with is_swappable is_nothrow_swappable_with is_nothrow_swappable
         unwrap_reference unwrap_ref_decay tuple_size variant_size tuple_element variant_alternative
         is_invocable is_nothrow_invocable is_invocable_r is_nothrow_invocable_r
         invoke_result common_type common_reference",
    ),
    (LookedUp(Member), "kiln_sema/src/meta/traits.rs", "less equal greater"),
    (LookedUp(Member), "kiln_oven/src/vm/exc.rs", "what"),
    (Special, "kiln_sema/src/class/ctor_select.rs", "initializer_list"),
    (Special, "kiln_sema/src/overload/ics.rs", "initializer_list"),
    (Special, "kiln_sema/src/main_decl.rs", "main"),
    (Special, "kiln_codegen/src/func.rs", "main"),
    (Special, "kiln_sema/src/undefined_used.rs", "std"),
    (Special, "kiln_sema/src/self_ref.rs", "std move"),
    (Special, "kiln_sema/src/coroutine.rs", "main"),
    (Special, "kiln_sema/src/decl.rs", "align_val_t _"),
    (Special, "kiln_sema/src/meta/define.rs", "_"),
    (Special, "kiln_sema/src/meta/mod.rs", "std meta"),
    (
        Special,
        "kiln_sema/src/uninit.rs",
        "__sigsetjmp _setjmp getcontext savectx setjmp sigsetjmp vfork",
    ),
    (Special, "kiln_sema/src/unused_var.rs", "_"),
    (Special, "kiln_sema/src/except.rs", "bad_alloc"),
    (Special, "kiln_sema/src/alloc_decl.rs", "destroying_delete_t type_identity"),
    (
        Special,
        "kiln_sema/src/builtins.rs",
        "nothrow_t move move_if_noexcept forward forward_like as_const addressof __addressof",
    ),
    (Special, "kiln_sema/src/absolute_value.rs", "std abs"),
    (Special, "kiln_sema/src/templ/builtins/traits/invocable.rs", "reference_wrapper"),
    (
        Special,
        "kiln_sema/src/templ/builtins/traits/explain.rs",
        "is_trivially_copyable is_trivially_copyable_v value",
    ),
    (Special, "kiln_sema/src/templ/class.rs", "enable_if_t __enable_if_t"),
    (Special, "kiln_sema/src/templ/subst/types.rs", "enable_if type"),
    (
        Special,
        "kiln_sema/src/expansion.rs",
        "__wrap_iter __bounded_iter __static_bounded_iter __normal_iterator __gnu_cxx",
    ),
    (Special, "kiln_sema/src/meta/traits.rs", "array complex pair tuple ranges subrange"),
    (
        Special,
        "kiln_sema/src/meta/iterate.rs",
        "array basic_string basic_string_view initializer_list span vector",
    ),
    (
        Special,
        "kiln_sema/src/nullability.rs",
        "auto_ptr coroutine_handle exception_ptr function move_only_function shared_ptr unique_ptr",
    ),
    (
        Special,
        "kiln_sema/src/class/temporary/gsl.rs",
        "any array basic_regex basic_string basic_string_view const_iterator const_reverse_iterator
         deque forward_list iterator list map multimap multiset optional priority_queue queue
         reference_wrapper regex_iterator reverse_iterator set span stack unique_ptr unordered_map
         unordered_multimap unordered_multiset unordered_set variant vector",
    ),
    (
        Special,
        "kiln_sema/src/class/temporary/lifetime.rs",
        "any_cast at back begin c_str cbegin cend crbegin crend data end equal_range find front
         get lower_bound rbegin rend top upper_bound value",
    ),
    (
        Special,
        "kiln_oven/src/compile.rs",
        "construct_at __construct_at is_constant_evaluated is_within_lifetime uncaught_exceptions",
    ),
    (
        Special,
        "kiln_oven/src/compile/new_delete.rs",
        "allocator allocate deallocate current source_location nothrow_t type_identity align_val_t",
    ),
    (
        Special,
        "kiln_oven/src/compile/fast.rs",
        "char_traits assign compare find length greater less min max",
    ),
    (Special, "kiln_oven/src/vm/exc.rs", "exception"),
    (Special, "kiln_oven/src/vm/bitcast.rs", "byte"),
    (Special, "kiln_codegen/src/new_delete.rs", "align_val_t type_identity"),
    (Special, "kiln_codegen/src/mason_ctype.rs", "__va_list __va_list_tag"),
    (
        Special,
        "kiln_codegen/src/builtins.rs",
        "__sigsetjmp _setjmp getcontext savectx setjmp sigsetjmp vfork",
    ),
    // Fixed operators. A role and a lookup scope describe different facts.
    // INVOKE, including the fallback through *t1, and pointer reconstruction.
    (LookedUp(Member), "kiln_sema/src/templ/builtins/traits/invocable.rs", "() *"),
    (LookedUp(Unqualified), "kiln_sema/src/templ/builtins/traits/invocable.rs", "*"),
    (LookedUp(Member), "kiln_sema/src/templ/nttp.rs", "&"),
    (LookedUp(Unqualified), "kiln_sema/src/templ/nttp.rs", "&"),
    (LookedUp(Member), "kiln_sema/src/splice_object.rs", "&"),
    (LookedUp(Unqualified), "kiln_sema/src/splice_object.rs", "&"),
    // Synthesized calls can invoke a callable data member.
    (LookedUp(Member), "kiln_sema/src/decl.rs", "()"),
    (LookedUp(Member), "kiln_sema/src/meta/iterate.rs", "()"),
    (LookedUp(Member), "kiln_sema/src/coroutine.rs", "()"),
    (LookedUp(Member), "kiln_sema/src/range_for.rs", "()"),
    (LookedUp(Member), "kiln_parse/src/consteval_block.rs", "()"),
    // Range iteration and expansion statements.
    (LookedUp(Member), "kiln_sema/src/range_for.rs", "!= == ++ *"),
    (LookedUp(Unqualified), "kiln_sema/src/range_for.rs", "!= == ++ *"),
    (LookedUp(Member), "kiln_sema/src/expansion.rs", "+ - != == ++ *"),
    (LookedUp(Unqualified), "kiln_sema/src/expansion.rs", "+ - != == ++ *"),
    // Dependent range-for capture also runs with recording disabled.
    (LookedUp(Unqualified), "kiln_sema/src/written_refs_tokenless.rs", "!= == ++ *"),
    (LookedUp(Member), "kiln_sema/src/written_refs_tokenless.rs", "!= == ++ *"),
    // Rewritten candidates, correspondence checks and comparison with zero.
    // The non-bool extension admits an unscoped enum result for !.
    (LookedUp(Member), "kiln_sema/src/overload/oper.rs", "== != <=> < > <= >="),
    (LookedUp(Unqualified), "kiln_sema/src/overload/oper.rs", "== <=> < > <= >= !"),
    (LookedUp(Namespace), "kiln_sema/src/overload/oper.rs", "!="),
    // Repeated searches when recording correspondence and failed awaits.
    (LookedUp(Unqualified), "kiln_sema/src/written_refs_oper.rs", "== co_await"),
    (LookedUp(Member), "kiln_sema/src/written_refs_oper.rs", "== !="),
    (LookedUp(Namespace), "kiln_sema/src/written_refs_oper.rs", "!="),
    (LookedUp(Unqualified), "kiln_sema/src/class/compare/default.rs", "== != <=> < > <= >="),
    (LookedUp(Member), "kiln_sema/src/class/compare/analyze.rs", "== != <=> < > <= >="),
    (LookedUp(Unqualified), "kiln_sema/src/class/compare/analyze.rs", "== != <=> < > <= >="),
    (LookedUp(Member), "kiln_sema/src/class/compare/synth.rs", "== != <=> < > <= >="),
    (LookedUp(Unqualified), "kiln_sema/src/class/compare/synth.rs", "== != <=> < > <= >="),
    (LookedUp(Member), "kiln_sema/src/class/compare/three_way.rs", "== <"),
    (LookedUp(Unqualified), "kiln_sema/src/class/compare/three_way.rs", "== <"),
    (LookedUp(Member), "kiln_sema/src/templ/builtins/traits/cxx26.rs", "< > <= >= <=>"),
    (LookedUp(Unqualified), "kiln_sema/src/templ/builtins/traits/cxx26.rs", "< > <= >= <=>"),
    (LookedUp(Member), "kiln_sema/src/templ/builtins/traits/special.rs", "== ="),
    (LookedUp(Unqualified), "kiln_sema/src/templ/builtins/traits/special.rs", "=="),
    (LookedUp(Member), "kiln_sema/src/templ/builtins/traits.rs", "="),
    (LookedUp(Member), "kiln_sema/src/class/special/implicit.rs", "="),
    (LookedUp(Member), "kiln_sema/src/class/special/eligible.rs", "="),
    (LookedUp(Member), "kiln_sema/src/class/special/deletion.rs", "="),
    (LookedUp(Member), "kiln_sema/src/class/special/define.rs", "="),
    // Awaiters, frames, global builtins, matching deletes and deleting destructors.
    (LookedUp(Member), "kiln_sema/src/coroutine.rs", "co_await new delete"),
    (LookedUp(Unqualified), "kiln_sema/src/coroutine.rs", "co_await"),
    (LookedUp(Global), "kiln_sema/src/coroutine.rs", "new delete"),
    (LookedUp(Global), "kiln_sema/src/builtins.rs", "new delete"),
    (LookedUp(Global), "kiln_sema/src/new_delete.rs", "new new[] delete delete[]"),
    (LookedUp(Member), "kiln_sema/src/new_delete.rs", "delete delete[]"),
    (LookedUp(Global), "kiln_sema/src/overload/alloc.rs", "new new[] delete delete[]"),
    (LookedUp(Member), "kiln_sema/src/overload/alloc.rs", "new new[] delete delete[]"),
    (Special, "kiln_codegen/src/class.rs", "="),
    // The replacement handler and default invoker are tested by their
    // mangled names. A rename of a signature component matters too.
    (
        Special,
        "kiln_codegen/src/contracts.rs",
        "handle_contract_violation std contracts contract_violation
         invoke_default_contract_violation_handler terminate stdout stderr fprintf fflush",
    ),
    (
        Special,
        "kiln_codegen/src/vtable.rs",
        "__cxxabiv1 __fundamental_type_info __enum_type_info __function_type_info
         __array_type_info __pointer_to_member_type_info __pointer_type_info __class_type_info
         __si_class_type_info __vmi_class_type_info __cxa_pure_virtual __cxa_deleted_virtual",
    ),
    // These named runtime entries can reuse a declaration already emitted
    // in the unit. The spelling is the source name for C linkage.
    (
        Special,
        "kiln_codegen/src/global_init.rs",
        "__dso_handle __cxa_atexit __cxa_thread_atexit __cxa_guard_acquire __cxa_guard_release __cxa_guard_abort",
    ),
    (
        Special,
        "kiln_codegen/src/eh.rs",
        "std terminate __gxx_personality_v0 __cxa_call_unexpected __cxa_begin_catch
         __cxa_allocate_exception __cxa_throw __cxa_rethrow __clang_call_terminate",
    ),
    (
        Special,
        "kiln_codegen/src/try_catch.rs",
        "__cxa_rethrow __cxa_begin_catch __cxa_get_exception_ptr",
    ),
    (Special, "kiln_codegen/src/cleanup.rs", "__cxa_free_exception __cxa_end_catch"),
    (Special, "kiln_codegen/src/ubsan.rs", "__asan_handle_no_return"),
    (Special, "kiln_codegen/src/ubsan.rs", UBSAN_PREFIX),
    (Special, "kiln_codegen/src/dyncast.rs", "__cxa_bad_cast __dynamic_cast __cxa_bad_typeid"),
    (Special, "kiln_codegen/src/new_delete.rs", "__cxa_throw_bad_array_new_length"),
    (
        Special,
        "kiln_codegen/src/multiversion.rs",
        "__cpu_indicator_init __cpu_model __cpu_features2",
    ),
    (Special, "kiln_codegen/src/visibility.rs", "__cpu_indicator_init __cpu_model __cpu_features2"),
    (Special, "kiln_codegen/src/arm.rs", "__arm_sme_state"),
    (
        Special,
        "kiln_codegen/src/atomic.rs",
        "__atomic_is_lock_free __atomic_store __atomic_load __atomic_compare_exchange __atomic_exchange",
    ),
    (
        Special,
        "kiln_codegen/src/complex.rs",
        "__mulhc3 __mulsc3 __muldc3 __mulxc3 __multc3 __divhc3 __divsc3 __divdc3 __divxc3 __divtc3",
    ),
    (Special, "kiln_codegen/src/func.rs", "__floattibf __floatuntibf"),
    (Special, "kiln_codegen/src/tbaa.rs", "byte"),
    (
        Special,
        "kiln_codegen/src/builtins.rs",
        "move move_if_noexcept forward forward_like as_const addressof __addressof",
    ),
    (
        Special,
        "kiln_oven/src/compile.rs",
        "std move move_if_noexcept forward forward_like as_const addressof __addressof",
    ),
    (Special, "kiln_oven/src/compile/fast.rs", "is_constant_evaluated"),
    (Special, "kiln_oven/src/compile/regs.rs", "addressof __addressof"),
    (Special, "kiln_oven/src/compile/new_delete.rs", "std"),
    (Special, "kiln_oven/src/notes.rs", "is_within_lifetime"),
    (
        Special,
        "kiln_abi/src/mangle.rs",
        "main std allocator char_traits basic_string basic_istream basic_ostream basic_iostream",
    ),
    (Special, "kiln_abi/src/unit_symbols/closures.rs", "std"),
    (Special, "kiln_sema/src/bmi_image/scope.rs", "main std align_val_t"),
    (Special, "kiln_sema/src/oven_bridge.rs", "is_constant_evaluated"),
    (Special, "kiln_sema/src/unreachable_code.rs", "__builtin_unreachable"),
    (Special, "kiln_sema/src/contracts.rs", "_"),
    (Special, "kiln_sema/src/decl.rs", "std"),
    (LookedUp(Std), "kiln_sema/src/struct_bind.rs", "tuple_size tuple_element"),
    (LookedUp(Member), "kiln_sema/src/struct_bind.rs", "get"),
    (LookedUp(Member), "kiln_sema/src/range_for.rs", "begin end"),
    (LookedUp(Unqualified), "kiln_sema/src/range_for.rs", "begin end"),
    (LookedUp(Unqualified), "kiln_sema/src/struct_bind.rs", "get"),
];
/// Iterate fixed lookups and special declaration names, including prefix rows.
pub fn lookups() -> impl Iterator<Item = FixedLookup> {
    let groups = GROUPS.iter().flat_map(|&(class, site, names)| {
        names.split_ascii_whitespace().map(move |spelling| FixedLookup { spelling, class, site })
    });
    let comparison = CmpCategory::ALL.into_iter().flat_map(|cat| {
        let site = "kiln_sema/src/class/compare/mod.rs";
        std::iter::once(FixedLookup { spelling: cat.name(), class: LookedUp(Std), site }).chain(
            cat.results().iter().map(move |result| FixedLookup {
                spelling: result.name(),
                class: LookedUp(Member),
                site,
            }),
        )
    });
    let meta = kiln_oven::MetaOp::all().flat_map(|op| op.name().split("::")).map(|spelling| {
        FixedLookup { spelling, class: Special, site: "kiln_oven/src/meta/mod.rs" }
    });
    groups.chain(comparison).chain(meta)
}
