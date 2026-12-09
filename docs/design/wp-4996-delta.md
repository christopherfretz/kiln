# WP-4996 design amendment: delta for the implementer

Old design: docs/design/wp-4996-keys-default-deny.md at 0444b26989b5. New: the same file at this commit,
a complete replacement. Lines below are crates/kiln_sema/src/written_keys.rs at 8ebb1c0e8834. Probes (all valid on
clang++-19 and clang++-22 unless noted): docs/design/wp-4996-probes/ on this branch (inputs for tests, not for the PR as is).

The one idea: no predicate may SEARCH a substituted tree for hazards. Every predicate is a closed grammar over the
WRITTEN declaration (false on every kind it does not list, at every level), and the few concrete facts are read at
positions the written grammar fixes.

## Per section

§1 Diagnosis: rewritten around the three predicate-level holes; audit list below.

§2 Soundness model: (a)/(b)/(c) unchanged. New: "closed grammar" requirement; own extent now names the WRITTEN
declaration of every candidate (end of the `instantiated_from` chain; class parameters still dependent); P2 now says
outright that member declarations / base clause / partial selection of OTHER classes completed on the way are those
classes' facts at the base's bar (this was the old §10 open item; it is now a stated boundary and risk 1); new rule L:
nothing instantiated on demand (exception specification, variable initializer, function body, deduced type, default
argument) is covered by P1/P2, only `exc_spec_is_fixed` may consult one.

§3 R1 (`is_closed_r1_sizeof_probe`, 4833):
 - R1.1: add "F is an implicit instantiation of M, not an explicit specialization".
 - R1.2: run `signature_is_inert` on `written(candidate)`, not on the member of the class specialization. If the
   chain cannot be followed (None where one is expected, more than 8 steps): false.
 - R1.4 (`is_r1_literal_arg`, 5117): add the scalar type test (`is_r2_scalar_arg_type`, 5460) on the literal's type
   and on the `static_cast` result type; at most one `static_cast`.
 - R1.5: add "the call's canonical type is not a reference" before `type_has_fixed_layout`.
 - R1.6: replace `type_fn_targs_exc_fixed(...)` on F's parameter/return types by `addr_sites_proved(F)`; replace
   `failed_deduction_allows_addr_arg` (4933, 5090) by `failed_candidate_proved`. `allow_addr_arg` disappears: whether a
   candidate has an address-probe parameter is a property of its written signature.

§4 R2 (`is_closed_r2_noexcept_functor_call`, 5276):
 - delete both `CXXMemberCallExpr` arms (5301 concrete, 5325 pattern). Accepted: concrete `CXXOperatorCallExpr` for
   `()`, pattern `CallExpr` whose callee is the object expression.
 - functor: additionally `ctx(f) == R` and every member of R named `operator()` is a plain non-static member function
   (a FunctionTemplate or UsingShadow of that name: false). f not variadic, parameter count == argument count.
 - `is_declval_shaped` (5518): (1) pattern callee `UnresolvedLookupExpr`: enumerate `ast.unresolved_decls(..)`; every
   entry must be a redeclaration of ONE function template G (compare first declarations); qualifier none or
   namespace-only; (2) pattern callee `DeclRefExpr` (non-dependent call) stays accepted; (3) g is an implicit
   instantiation of G (5535: exclude explicit specializations), G at namespace scope, g has zero function parameters
   and no ellipsis, zero call arguments on both sides; (4) rest as today (one type argument X, inert pattern argument,
   call type and category == X&&, `exc_spec_is_fixed(g)`). Do NOT add an inert-signature check on G: libstdc++'s
   `declval` is `auto declval() noexcept -> decltype(__declval<_Tp>(0))` and would be lost.
 - `non_templated_record` (4799): `let Some(c) = cur else { return true }` (4804) becomes `return false`.

§5 Predicates:
 - `inert_type` (4437): signature `(t, own: &[DeclId] or depth test, q: bool, depth)`; drop `allow_addr_arg`. Keep the
   `!is_instantiation_dependent_type => true` shortcut (4445); it is now sound because the walk is on written types.
   New arm `Function` (return, params, exception specification without expression). `TemplateTypeParm` /
   `CanonTemplateTypeParm`: false when `q` and the parameter belongs to `own`. Everything not listed in §5: false
   (check that `MemberPointer`, arrays, `Decltype`, `Auto`, `Decayed`, `UnaryTransform`, dependent `Record` stay in the
   default arm).
 - `inert_nns` (4522): sets `q = true` for `Type` components; `Identifier` needs an inert prefix; `Splice` false.
 - `inert_declared_template_name` + `inert_arg_list` + `inert_template_arg` (4479, 4543, 4550) become
   `inert_template_id`: class template or alias template only; every default argument of the named template must be
   non-instantiation-dependent; arguments are matched to parameters by position; `Expr`/`Profile` only for a non-type
   parameter with a non-dependent, non-class declared type; `Value { ty }` only when `ty` is non-dependent (4563 as
   today); `Template` / `TemplateExpansion` / `Null`: false.
 - `inert_expr_targ` (4568) becomes `inert_value_expr`: literals, and a `DeclRefExpr` to a non-pack non-type template
   parameter with a non-dependent non-class type (4582 gains the type test). Delete 4585-4612 (bare `Q::id`, bare
   `DependentScopeDeclRefExpr`, `&` forms).
 - `signature_is_inert` (4620): on `written(W)`; template parameters type-only (4639: non-type parameters no longer
   allowed), no defaults; return type inert without the address form and without placeholder; parameter shapes
   (i)/(ii)/(iii); 4682 `continue` becomes shape (i) with the non-record test; the whole parameter type goes through
   `inert_type` BEFORE `strip_ref_and_sugar_for_inert` (4700 drops an `Elaborated` qualifier unseen today).
 - new `address_probe_param(W, i) -> Option<(S, Vec<(j, P)>)>`: the written recognizer of §5.
 - new `addr_sites_proved(F)`: positional read on the canonical concrete parameter type; `Value` constant must be
   `Scalar::Pointer { base: PtrBase::Function(f), .. }` with zero offset.
 - new `addr_target_is_fixed(f, K)`: direct member of K, every member of K with that name is a plain member function
   (no template, no using, no requires, no placeholder return type) passing `exc_spec_is_fixed`.
 - new `failed_candidate_proved(ks, cand)`: at least one Deduction delegation for cand; all committed, numeric account,
   outcome Failed or Rejected; rows restricted to type-like declarations, entity-less rows, or member functions passing
   `addr_target_is_fixed`. A `Var`, `Field`, `EnumConstant`, `VarTemplate`, `FunctionTemplate`, `UsingShadow` row: false.
 - delete `type_fn_targs_exc_fixed`, `arg_list_fn_targs_exc_fixed`, `const_val_fns_exc_fixed` (5155-5270).
 - `exc_spec_is_fixed` (4719): unchanged, already closed.

§6 Key identity: unchanged. §7: updated lists. §10: unchanged finding, now tied to P2. §11: four items added (own-
parameter qualified names, address arguments elsewhere, value reads by delegation, decltype operands).

Spec: rewrite spec/ast.md §18.14.11 lines 12728-12800 from design §2-§5 (grammars normative, P1/P2/L stated).

## Audit of open arms / skipped children at 8ebb1c0e8834 (item 1 of the brief)

 - 5209 `_ => true` (type walk default); 5164 revisited type => true; 5188 `Elaborated` ignores its qualifier (F5);
   5206 `Record` checks only its own `spec_info` args and `is_none_or` accepts a non-specialization (nested class /
   enum of a specialization: F5 variants); 5241 `_ => {}` accepts `Expr`, `Profile`, `Template`, `TemplateExpansion`,
   `Null`; 5264 / 5266 every non-function-pointer scalar and shadow run => true.
 - 4445 non-dependent shortcut applied to an already substituted member; 4455-4474 `allow_addr_arg` passed into
   `Elaborated` qualifiers, `DependentName` qualifiers, alias underlying types, nested argument lists; 4563 `Value`
   accepted by type only (fine at written level, stays); 4572-4576 literals for a parameter of any type; 4582 non-type
   parameter reference of any type; 4585 bare qualified `DeclRefExpr`, 4594 bare `DependentScopeDeclRefExpr` (F6);
   4599-4612 `&` of a qualified reference to any declaration kind.
 - 4620 signature checked on the member of the class specialization; 4639 non-type template parameters allowed; 4677
   return type with `allow_addr_arg`; 4682 `continue` for a non-dependent parameter (record types, class-level
   substitution results); 4700 qualifier dropped before the shape test; no placeholder test on the return type.
 - 4804 broken context chain => true.
 - 4933 / 5090-5115: only rows with a function entity examined, key outcome not examined, one delegation enough.
 - 5301 / 5325 member-call spellings: member name and qualifier unchecked.
 - 5535 selected `g` only; 5557 pattern lookup result not enumerated (F7); explicit specialization of `g` and `g`'s
   parameter count not checked. R1: explicit specialization of the selected member template not excluded.
 - Closed already: `is_safe_builtin_cast` 95, `is_pure_dependent_value_expr` 3829 (`_ => false`), `is_r1_literal_arg`
   5117, `is_r2_argument` 5478, `exc_spec_is_fixed` 4719. `type_has_fixed_layout` 3742 accepts references and any
   pointer: harmless once R1.5 rejects a reference call type.

## Rulings

 - F5: pattern-level, positional. `&P::id` only as a direct argument of the class template-id that a parameter points
   to; proof read from the same position of the canonical concrete type. A substituted-level walk of qualifiers and
   enclosing specializations is not sound: alias template-ids and typedef sugar vanish, so it can never be closed.
 - F6: no value reads at all in any candidate (selected or failed): literals and non-type template parameters of a
   non-dependent non-class type only. A failed candidate's Deduction rows may name types and fixed member functions only.
 - F7: callee lookup result is exactly one function template; implicit instantiation; zero parameters. Functor
   `operator()` set: all plain members of a non-templated record. Arguments: same declval rule or scalar literals.
 - Targets: both stay complete by reading the real headers (design §3, §4). Target A depends on the new `Function`
   arm and on P2 (libstdc++ `decay` chain); without either it is lost.

## Siblings probed (probes/) and the answer

charge: s_alias, s_nested, s_ret (address form off position); s_classlevel, s_classtypedef (class-parameter
evaluation in the candidate: written-level check); s_autoret, s_ftemplate, s_var, s_base, s_failaddr (target of the
address not fixed); f6, f6_failed (value reads); s_nttpclass, s_nttpconv (C++20 class-type non-type parameters);
s_deftarg (default template argument); s_typedef (own parameter in a qualifier); f7, s_gusing, s_gdefparm, s_memcall.
complete: c_controls, s_gdefault, s_adlg (single template, zero arguments), t_stdcall (real libstdc++).
moot: s_gspec (clang rejects the mismatching explicit specialization; the rule still excludes it), s_surrogate
(ambiguous call).
boundary: b_typedef_tlevel (member typedef of another class named through class parameters: complete by P2; pin it,
and if kiln charges it for another reason keep the test as a pin of whatever it reads and report that).

## Tests

Add the §8 list to tests/conformance/written_refs (the probes are ready-made bodies; rename entities, keep both
`static_assert`s so clang proves each repro distinguishes two keys). Existing positive file
subst-var-init-and-constexpr-body-keys.cpp must stay complete unchanged; if a case there now charges, report it
instead of widening a grammar.
