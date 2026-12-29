//! Non-operator lookups and declaration-name tests. Keep sites relative to
//! crates/ so callers can audit a row without a particular source checkout.

use super::{Lookup, NameClass};
use kiln_ast::class::CmpCategory;

/// One reason a declaration spelling matters. Several sites can use the
/// same spelling, even with different lookup rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedLookup {
    /// Unqualified spelling.
    pub spelling: &'static str,
    /// A lookup scope or `SpecialDeclaration` for recognition by name.
    pub class: NameClass,
    /// Source file under `crates/`.
    pub site: &'static str,
}

use Lookup::{Global, Member, Std, StdMeta, StdRanges, Unqualified};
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
];
/// Iterate fixed lookups and special declaration names outside the roles.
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
