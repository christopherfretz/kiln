# WP-4996 design: VarInit / ConstexprBody keys by default-deny proof rules

Reference tree: PR #1570 head 882a69e2cd43 (base d2753e5735f6). Line numbers are of that head.
Spec: spec/ast.md §18.14 (keys, 11640), §18.14.3 (key scopes, 12003), §18.14.11 (completeness account, 12570; the
PR's VarInit/ConstexprBody text 12711-12752), §18.14.12 (attempt records, 12983).

## 1. Diagnosis

The r1/r2 close accounting decides completeness by enumerating hazards and defaulting to "complete":
`note_expr_eval_deps_for_scope` (written_keys.rs:4627), `note_constexpr_body_eval_deps` (4716),
`noexcept_operand_has_dependent_exc_spec` (4565), `has_dependent_exception_spec_rec` (4312),
`record_special_has_dependent_exc_spec` (4437), `record_dtor_has_dependent_exc_spec` (4539),
`field_has_dependent_default_init` (4415). Every arm ends in `_ => false`, so each expression form nobody listed is
complete. F2, F3 and F4 are three instances; `can_throw` (crates/kiln_sema/src/except.rs:461) alone has eleven consult
points (callee type, member callee, constructor, bound-temporary destructor, operator new, delete + destructor,
dynamic_cast, throw, default argument, default member initializer, elided copy) and overload resolution adds implicit
conversions, special members and non-selected candidates, none of which leaves a row.
The base already has the right polarity for values: `is_pure_dependent_value_expr` (3813) is a paired walk over the
pattern and the concrete expression whose default arm is `false` (3907). The two new kinds must use the same polarity.

## 2. Soundness model (chosen): default-deny proof rules over the key's own extent

A VarInit or ConstexprBody key is complete only if its whole initializer / body is built from forms on a closed list,
and each listed form carries a proof that every fact it consulted is one of:
 (a) a row or linked delegation of this key (existing machinery, region account §18.14.11);
 (b) written on the declaration of a row entity, with no substitution in between (checked by `exc_spec_is_fixed`, §5);
 (c) a property of non-templated code and builtin types only (the WP-4641 boundary the older kinds already use).
Anything else, including every expression kind added to kiln later, charges one miss. Because a VarInit/ConstexprBody
key commits only when its account is 0 (`finish_recorded_key`, 5741-5805, keep), a charged key does not exist, and
every reader (`collect_var_init_delegation` 4278, `collect_constexpr_body_delegation` 4291) then charges its own miss.

"Own extent" is defined so that nothing falls between keys:
 - the pattern and concrete expression trees of the initializer / return expression;
 - every type WRITTEN in those trees (explicit template arguments, qualifiers, cast targets): they must be inert (§5),
   so no constant evaluation can hide inside a type;
 - the signature of every overload candidate of an accepted call, selected or not. A deduction that succeeds commits
   no key (`close_deduction_key`, `DeductionClose::Succeeded => None`, ~2770), so nobody else accounts for what its
   signature evaluated; it therefore belongs to this key and must be inert too.
Outside the extent, and relied on exactly as every existing kind relies on it:
 - P1: the rows that a selected specialization's own declaration produced live in specs() under that specialization,
   and comparison takes "keys of every outcome together with the specialization rows in specs()" (§18.14.12);
 - P2: a failed deduction is a Deduction key with its own account, reached by an attempt edge (`note_attempt_edge`,
   6567); classes completed on the way have their own PartialMatch / BaseClause keys.

Why it cannot fail open: there is one predicate per shape, its default arm is `false`, it runs on the concrete tree
kiln actually built plus static (pattern-level, cache-independent) signature checks, and it never reasons about what
a form might consult: a form is accepted only when its consults are listed in this document. The rejected
alternative, "the evaluation records what it consulted", is not available cheaply: `callee_can_throw` (except.rs:610)
reads the specification off the callee expression's type, `resolve_operand_exc_specs` (~384) instantiates deferred
specifications in real instantiation frames, and `written_key_owner_for` (7510) ends at such frames by design, so
those events never reach the key. It would also miss consults skipped on a warm path (a specialization formed earlier).

What is given up in stage 1: every noexcept operand that is not a call of a fixed functor on arithmetic arguments;
every probe whose candidate signature contains `decltype`, an alias-template-id or a default template argument;
evaluated calls and reads of other dependent-initializer variables inside a VarInit/ConstexprBody. They charge.

## 3. Stage 1a: VarInit, the sizeof probe (ships alone)

Thread a new parameter `closed: Option<usize>` (the key-scope index) through `is_pure_dependent_value_expr` and its
helpers. All existing callers pass `None`; with `None` behaviour must be byte-identical to the base. With `Some`, the
`UnaryExprOrTypeTraitExpr` arm (3845) tries rule R1 after `is_pure_size_or_align_trait` (3961) fails.

R1, `sizeof(CALL)`: concrete and pattern nodes are both `sizeof` with an expression operand, and the concrete operand,
after `ParenExpr`, is a `CallExpr` for which ALL of these hold (else `false`):
 1. The callee is a direct `DeclRefExpr` to a function `F`; `F` is a specialization of a static member function
    template `M` (or is a static non-template member function); `ctx(M)` is the class `C` that owns the variable; a
    row of this scope has `entity == F`. The pattern callee has no qualifier, or a qualifier that names `C`.
 2. Candidate set = every member of `C` with `M`'s name (class-scope lookup hides bases and suppresses ADL,
    [basic.lookup.argdep]/1). Each must be a static member function or function template (a using-declaration, a
    non-static member, anything else: `false`), and each must pass `signature_is_inert` (§5).
 3. Every explicit template argument written on the pattern callee is a type and passes `inert_type` (§5).
 4. Every concrete argument is a literal (integer, bool, character, `nullptr`) under `ParenExpr`, implicit casts with
    `is_safe_builtin_cast` (95), or a `static_cast` with such a cast kind to an inert type. No `CXXDefaultArgExpr`:
    the argument count equals `F`'s parameter count unless `F` is variadic.
 5. Every parameter type of `F` (concrete), reference-stripped, is not a record; the call's type passes
    `type_has_fixed_layout` (3730).
 6. For every declaration-valued template argument reachable in `F`'s concrete parameter and return types that is a
    function: `exc_spec_is_fixed` (§5). (The converted-constant check of `&U::f` against a pointer-to-noexcept
    parameter reads that specification.)
Proof for R1: selection among candidates with literal arguments and pointer / non-dependent scalar / ellipsis
parameters uses builtin conversions only (c); which candidate signatures formed is recorded by the `F` row, by
attempt edges (P2), and by P1; inert signatures evaluate nothing that is not a row; the result is `sizeof` of a
fixed-layout type.

VarInit close in `var_init_with_place` (templ/subst/decls.rs ~496-650): replace the call to
`note_expr_eval_deps_for_scope` by `ok_closed = is_pure_dependent_value_expr(init, Some(c), None, 0, Some(ks))`; when
false, add one miss to the scope before `key_scope_close_as`. The pure-initializer early-out (`is_pure_var_init`)
stays as it is (pure initializers need no key).

Consumer result: `has_FormatProvider<T>::value = (sizeof(test<llvm::format_provider<Decayed>>(nullptr)) == 1)` with
candidates `char test(SameType<Signature_format, &U::format> *)` and `double test(...)` passes R1 for both target
arguments (`const char *const &`, `const unsigned int &`): the explicit argument is a class template-id over a
typedef of `decay_t<T>` (inert), candidate 1 is a pointer to a class template-id whose arguments are a non-dependent
type and `&U::format` (allowed for the selected candidate, rule 6 checks `format_provider<X>::format`, whose pattern
has no exception specification), candidate 2 has no parameters. `uses_format_provider<T>`'s base-clause key then
links the VarInit key (existing code in `add_dependent_value_misses`, 5846) and reads `uses_format_member<T>::value`
exactly as at the base. `uses_stream_operator` and the `decltype(probe(declval<U>()))*` shape charge in stage 1
(`enable_if_t<...>` / `decltype` in the candidate signature).

## 4. Stage 1b: ConstexprBody, noexcept of a fixed functor call (same PR or the next one)

Body shape: pattern and concrete bodies are a `CompoundStmt` with exactly one statement, a `ReturnStmt` with an
operand. Anything else (declarations, `if`, loops, a second statement, try blocks, defaulted bodies): miss. The
return expression is checked with the same paired walk (`closed = Some(ks)`); a `DeclRefExpr` to a `ParmVar` is
`false` (the key has no argument values in its identity). The `CXXNoexceptExpr` arm applies rule R2.

R2, `noexcept(E)`: the concrete operand, after `ParenExpr`, is one object call:
 1. Node kind `CXXOperatorCallExpr` for `operator()` (or `CXXMemberCallExpr` naming `operator()`); the selected
    function `f` is a non-template, non-static member function; a row of this scope has `entity == f`.
 2. The object expression is declval-shaped (below); its type, reference- and cv-stripped, is a record `R` that is
    non-templated (§5). The definition of `R` itself declares at least one `operator()`, and every member of `R`
    named `operator()` is a plain function (no template, no using-declaration).
 3. Every other argument is declval-shaped or a literal, under implicit casts with `is_safe_builtin_cast` only, and
    its type, reference- and cv-stripped, is arithmetic, `nullptr_t`, or a pointer to arithmetic or void.
 4. The call's own type is a non-class type or a reference (no temporary, so no destructor is consulted).
 5. `exc_spec_is_fixed` holds for `f` and for every declval-shaped callee.
 6. No other node kind occurs anywhere under the operand (`CXXDefaultArgExpr`, `CXXBindTemporaryExpr`,
    `MaterializeTemporaryExpr`, constructs, `new`, `delete`, casts other than rule 3's: `false`).
Declval-shaped: a `CallExpr` with zero arguments whose callee is a direct `DeclRefExpr` to a specialization `g` of a
namespace-scope function template with exactly one template argument `X`, a type; the pattern's explicit argument
passes `inert_type`; and the call's type and value category equal `X&&` after reference collapsing. The last check
makes the result a function of `X` alone, whatever `g`'s declaration computed.
Proof for R2: `can_throw` on this tree reads exactly the callee types of the listed calls (arms at except.rs:494-500;
no other arm can fire because no other node kind is present); those specifications are fixed (b); `R` and the
arithmetic argument types make the candidate set, surrogate call functions and conversions properties of
non-templated code (c); `R` and the argument types come from the key's template arguments through inert types.

ConstexprBody close in templ/class.rs (~3320) and templ/funcs.rs (~534): replace `note_constexpr_body_eval_deps` by
the body-shape test plus the paired walk; on failure add one miss.

Consumer result: `std::__call_is_nt<const hash<int>&, const int&>(__invoke_other)` is
`return noexcept(std::declval<_Fn>()(std::declval<_Args>()...));`. `hash<int>` is an explicit specialization
(non-templated) declaring `size_t operator()(int) const noexcept`; `declval` is declared `noexcept` in its pattern.
The ConstexprBody key is complete, and `std::__call_is_nothrow<...>`'s base-clause key links it (5846, existing).
The other four `__call_is_nt` overloads (member pointers, a `using` declaration in the body), lambdas, function
pointers and functors that are template instantiations charge. If 1b is not shipped, every noexcept charges and
only the two `uses_format_provider` target keys become complete.

## 5. Shared predicates (new, all default-deny)

`inert_type(t)`, on a pattern-level type, by `TypeView`: a non-instantiation-dependent type: true.
`TemplateTypeParm`: true. `Pointer`, `LValueRef`, `RValueRef`, `ExtQual`, `Elaborated`, `Using`: the inner type.
`Typedef`: its underlying type. `TemplateSpecialization` whose template is a declared class or alias template (not a
template template parameter): every argument is a type that is inert, a pack expansion of one, or an expression that
is a literal or a `DeclRefExpr` to a non-type template parameter. `DependentName`: its qualifier is inert.
`PackExpansion`: its pattern. Everything else (`Decltype`, `DependentSizedArray`, `Function`, `MemberPointer`,
`DependentTemplateSpecialization`, `PackIndexing`, ...): false. Depth limit 32: false.

`signature_is_inert(M)`, on the candidate as declared in the class specialization `C` (only its own template
parameters are still dependent): no requires-clause; template parameters are type parameters or packs without a
default, or non-type parameters of non-dependent type without a default; no function default arguments; the declared
exception specification is `None` or `BasicNoexcept`; the return type is inert; every parameter type,
reference-stripped, is a non-dependent non-record type or a `Pointer` whose pointee is inert. Only for the candidate
that was selected, an expression template argument may also be `&Q::id` or `Q::id` with `Q` inert (the name is a row
in specs() under `F`, P1; rule R1.6 covers its specification).

`exc_spec_is_fixed(f)`: `f` is a function, not a constructor or destructor, not implicit, not defaulted. Walk `f`
and its pattern chain (`spec_info(f).template`'s templated declaration, then `instantiated_from`, to the end): on a
declaration that is a template pattern or a member of one, the declared `ExcSpec` (kiln_ast/src/types/func.rs:340)
must be `None`, `Nothrow`, `DynamicNone`, `NothrowAttr` or `BasicNoexcept`; on a non-templated declaration
`NoexceptExpr` is also accepted. `f`'s own resolved specification must not be `Deferred` or `DependentNoexcept`.
Anything else: false.

Non-templated record: its definition and every enclosing context have no `DEPENDENT_CTX`, no `instantiated_from`,
and `spec_info` is absent or `ExplicitSpecialization`; no enclosing context is a function (local classes, closures).

## 6. Key identity

Confirm r2 (`var_init_key_identity_with_pattern` 4196, `constexpr_body_key_identity` 4240): static data member or
member function of a class template specialization = `(first(pattern member), canonical class arguments)`; the
pattern member pins the partial specialization, the arguments pin the class; fail closed for explicit
specializations, dependent arguments, a parent selected through a partial whose PartialMatch key has a miss
(`accepted_partial_has_miss` 3320), a parent that is a specialization of a member class template (F1), and anything
deeper than one non-template nesting level (`base_clause_key_identity` 4862 returns None). Variable templates:
`(first(template), canonical arguments)`, None for explicit specializations, partial-derived specializations and
templates that have any partial specialization.
One addition, the same rule as 4862 applies to the parent: in both functions' `spec_info` branch return None when
`instantiated_from(info.template).is_some()`, i.e. for a member function template or member variable template of a
class template specialization (`O<A>::f<int>`, `O<A>::v<int>`) and for friend function templates defined in a class
template. Their identity would not carry the enclosing arguments; this is F1 one level down.
PCH and BMI: no identity state is serialized beyond `(kind, template, args, extra)`; a reader recomputes the identity
from the entity and looks the key up; an absent key is a miss. Because only account-0 keys commit, a carried key is
complete by construction.

## 7. Keep / delete / rewrite

Keep: `SubstKind::{VarInit, ConstexprBody}`, RegionPart 11/12, `note_var_init_region` / `note_constexpr_body_region`
(templ/mod.rs ~3189) and the parser calls; scope opening conditions in decls.rs, class.rs, funcs.rs;
`constexpr_eval_instantiations` (oven_bridge.rs:707); `selection_home_key_scope` (1454); both identity functions and
both `collect_*_delegation`; the delegation linking in `add_dependent_value_misses` (5846) and in
`note_key_constexpr_eval` (3427); `collect_binding_partial_delegations` / `collect_accepted_partial_delegation`
(3250/3271, stricter than the base); `DeducedDefaultAttempt::delegations`; the withhold-unless-0 rule (5800);
carry code in kiln_ast/src/written_refs_carry.rs, pch_snapshot.rs, bmi_image/refs.rs.
Delete: the seven enumerating functions named in §1, and their call sites.
Rewrite: the three close sites (§3, §4); `is_pure_dependent_value_expr` gains `closed` and the R1/R2 arms.
Revert: the `|| self.is_pure_var_init(source, Some(concrete))` widening in `note_satisfaction_var_template_init`
(3503-3545). It relaxes Satisfaction keys from own-parameter purity to general purity, is not needed by this
package, and was not reviewed as a Satisfaction change.
Formats: PCH 295 / policy 14 and BMI 190 stay (two serialized enum values, new delegation targets). This design adds
no serialized state. Take the next free numbers at merge if main has moved.
Spec: rewrite §18.14.11 lines 12711-12752. Replace the fail-closed enumeration by the rule of §2 ("complete only for
the listed forms; every other form is a miss"), list R1, R2 and the three predicates normatively, and state P1/P2.

## 8. Tests (tests/conformance/written_refs, one file per group, `-fkiln-written-ref-keys`)

Must charge (base-clause key `unaccounted != 0`, no var-init / constexpr-body key in the dump):
 - F1 `O<A>::I<int>::v` for two `A`; plus `O<A>::f<int>()` constexpr member template and `O<A>::v<int>` (§6).
 - F2 implicit move constructor / destructor of `W<T>` with member `Inner<T>`.
 - F3 and its variants (template default constructor; forwarding constructor beating a deleted copy; template
   `operator=` with a defaulted move assignment).
 - F4 `noexcept(delete declval<D<T>*>())`, user and implicit destructor.
 - One per remaining consult point: `new`, placement new, conversion function, user-defined binary operator,
   `typeid`, `throw`, call through function pointer and through pointer to member, default argument, aggregate with
   a default member initializer, `sizeof(W<T>)`, lambda call, `dynamic_cast` to reference.
 - noexcept of a functor that is a template instantiation (`F<T>` with `operator() noexcept(noexcept(probe(...)))`,
   and with plain `noexcept`): both charge in stage 1.
 - sizeof probes that R1 must reject: candidate `test(EI<noexcept(W<U>())> *)`; return type `char (&)[1 +
   noexcept(W<U>())]`; candidate with `class = enable_if_t<...>`; candidate taking `Wrap<U>` by value; candidate
   brought by a using-declaration; explicit argument `X<noexcept(W<T>())>`; callee qualified by another class
   `Q<T>::test<T>(nullptr)`; argument `declval<T>()`; `SameType<void (*)() noexcept, &U::f>` where `U::f` has a
   dependent specification (R1.6); the `decltype(probe(declval<U>()))*` shape; a body with two statements; a body
   returning a parameter.
Must be complete (`unaccounted=0` with a linked var-init / constexpr-body delegation):
 - reduction of `has_FormatProvider` / `uses_format_provider` with a provider chosen by partial specialization, for
   a pointer type and an integer type; the missing-provider case must show an attempt-edge delegation;
 - reduction of libstdc++ 14 `__call_is_nt` / `__call_is_nothrow` for an explicit-specialization functor with
   `noexcept` and one without (value false, still complete), zero and two arithmetic arguments;
 - warm path: the same traits read a second time, and read after the specialization of `test` was already formed by
   an earlier unrelated use (the key must not depend on deduction having run inside the scope).
Carry: the two positive reductions defined in a PCH and in a module interface, read by the consumer TU: complete
there with the same delegation; one charging case stays charged after carry.
Sweeps: `KILN_VERIFY_WRITTEN_REFS` clean on the written_refs suite and on the census corpus; regenerate
tests/written_refs_census/llvm-support-cxx17.txt and check (1) no count rises against the base d2753e5735f6,
(2) the `uses_format_provider` leaf family shrinks, `uses_stream_operator` (19) is unchanged, `std::__call_is_nothrow`
(234) shrinks only by the fixed-functor instances, (3) var-init / constexpr-body key counts fall far below r2's
18718 / 32382 (those were the enumeration's default arm). Dump the three target keys from the real headers and attach
the lines to the PR.

## 9. Riskiest points

1. That the tree checked at close is everything that was consulted. The static signature and inert-type checks exist
   because a deduction can be skipped when the specialization already exists; the warm tests above are the guard.
   If any R1/R2 condition turns out to need a dynamic fact (an event that fired during this scope), stop and fail
   closed instead; do not add an event-based exception.
2. Candidate enumeration for R1 (members of `C` by name). If kiln's lookup result for the call is available on the
   row, compare it with the enumeration and deny on any difference.
3. `closed = None` must leave the older kinds unchanged: the census for kinds other than base-clause may not move.
4. Widening later: a new form is added only with a written proof in §18.14.11 of the (a)/(b)/(c) shape and a
   charging test for each consult point of that form.

## 10. Observed outside this package (file separately; do not fix here)

The constant-evaluation hook of the older kinds skips these operands without charging
(`note_key_constexpr_eval`, 3440-3444: `RequiresExpr | CXXNoexceptExpr | UnaryExprOrTypeTraitExpr |
ExpressionTraitExpr => continue`), and non-pure builtin traits fall in its `_ => false` arm. Probe on a current main
build:
  template <class T, bool B = noexcept(W<T>())> struct X : IC<bool, B> {};
gives `default:X<int>#1 rows=0 unaccounted=0` and the same for `<long>`, while the two values differ through the F3
constructor template. That is the F3 class in the DefaultArg kind; by reading, BaseClause, Alias and NttpType
arguments behave the same. The new kinds here are held to the stricter bar within their own extent; keys they reach
keep their own accounts (P2), so a decision is needed on whether the older kinds are raised to the same bar.
Also worth one check: a base-clause argument reading a variable template whose initializer is
`__is_base_of(B, D)` (libstdc++ `is_base_of_v`, not in `is_pure_type_trait`, 61) is complete at the base.

## 11. Stage 2 (each item only with its own proof and charging tests)

Candidate signatures with `decltype` operands and alias-template-ids (`uses_stream_operator`, the
`decltype(probe(declval<U>()))*` probe); arguments of class type; functors that are template instantiations with
fixed member specifications; evaluated reads of variables and calls with committed VarInit / ConstexprBody keys;
bodies with local `using` declarations (the member-pointer `__call_is_nt` overloads); a recorder inside `can_throw`
(one implementation, every specification read through one helper) before any construct, temporary, new or delete
form is admitted.
