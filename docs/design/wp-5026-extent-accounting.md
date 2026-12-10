# WP-5026: extent accounting — default-deny for the older written-reference key kinds

Base: `ext/wp-5018` at 1a2d87559af7 merged with main b25dc0733e07. The BaseClause kind of WP-4986 is required:
a base clause must be a key region, or every trait class would set its summary bit (§5) and §6 would be lost.
File and line references are at 1a2d87559af7. Kinds covered: DefaultArg, BaseClause, Alias, NttpType,
PartialMatch, Satisfaction (`charges_constant_evaluation`, written_keys.rs:61).

## 1. Diagnosis
A charge reaches a key only through `written_key_owner_for` (written_keys.rs:6915) or the deduction region of
WP-5018 (`frames_in_deduction_region`, 3376). Both walk the frame stack and END at the first frame they do not
list: the event is dropped. `note_key_constexpr_eval` (3599) returns at once without an owner (3603), is called
from two of about twenty Oven entries (oven_bridge.rs:767, 822), and ends in `_ => false`. Hence F5 (body
frame), F6 (class frame; a static member the variable arm does not know), F7 (no arm), F8. Siblings found by
probing (valid on clang 19 and 22, complete today, two values): an alias reading `HX<T>::value` directly; a
member typedef `using type = IC<bool, noexcept(W<T>())>` read from another key; an array bound of a member read
through `sizeof`; the declared type of a variable template, and a placeholder variable template, read through
`decltype`; a primary chosen after a FAILED partial (`accepted_partial_has_miss`, 3268, returns false at 3271).

## 2. The rule
Definitions.
 - Extent: a unit of instantiation work with an identity that can be reached again without being redone.
   (k) a key scope. (e) an entity extent: the completion of a class specialization or member class (partial
   selection, base clause, member declarations); the declaration of a function specialization (signature,
   explicit-specifier; WP-5018's `SignatureEval`); the declaration of a variable specialization. (o) an
   on-demand part: a function body (and a return type deduced from it), an exception specification, a default
   argument, a default member initializer, a variable or static data member initializer (and a type deduced
   from it), a member enumeration's definition.
 - Event: a charge of the closed list of §4, raised wherever the evaluation happens.
 - Holder of an event: the innermost open extent. Frames that are no extent are transparent.

Rule X (extent accounting). A key is complete only if every extent its computation reached is accounted:
 X1. An event is recorded by its holder: a key scope in its account; an entity extent in a summary bit kept
     with the entity. Nothing between an event and its holder drops it: there is no "no owner" outcome.
 X2. Reaching an on-demand part charges the reaching holder unless a closed static proof shows the part cannot
     depend on template arguments, or the part has a committed key of its own that the reacher records as a
     delegation (VarInit, ConstexprBody). The answer does not depend on whether the part is instantiated now.
     An initializer proves the value of the object it initializes only if it is not value-dependent (or is
     pure) AND the object's declared type in its pattern is not dependent (r2 amendment, H4).
     Events inside an on-demand part are not attributed: X2 already decided for the whole part.
 X3. Reaching an entity extent charges the reaching holder iff its summary bit is set; applied when a first
     instantiation ends and at every reuse.
 X4. A key scope of a charging kind that closes without a committed key after it recorded a charge charges
     its parent holder. A key scope that commits is a delegation (parent key) or a key of the entity (§5).
Every frame above a key's frame is therefore its own region, a child key, an entity extent or an on-demand
part; any other frame kind is transparent and its events are the key's. The key's frame index is the
watermark: nothing above it is exempt by not being listed.

## 3. Mechanism and hook points
Data (all in `KeyScopes` / `TemplState`):
 - `extents: Vec<Extent { depth: u32, entity: DeclId, missed: bool }>` replaces `signature_evals` (591).
 - `extent_miss: FxHashSet<DeclId>` (first declaration) replaces `fn_spec_eval_miss` (templ/mod.rs:437), with
   the same retire (templ/funcs.rs:74) and snapshot carry; a module interface carries it too (§9).
 - `no_value_depth: u32`. No new field on frames or keys.

H1 holder. New `extent_holder()` beside `constexpr_eval_owner` (3541), walking `inst.stack.frames` from the top
at index `i`:
 1. while the Oven is lent back by a running evaluation (`lend_oven`, oven_bridge.rs:603, the state
    `selection_home`, 1581, reports as `Exempt`) and `i` is below the lending depth: `Blocked`;
 2. `i < extents.last().depth`: `Extent` (the innermost entity extent began above this frame);
 3. an on-demand frame (MemberFunction, FunctionSpec, ExceptionSpec, StaticDataMember, VarTemplateInit, Nsdmi,
    DefaultFunctionArg, Enum, Annotation): `Blocked`;
 4. `key_scope != 0`: not recording (a repeat; its committed key carries the account): `Repeat`; a charging
    kind, or a kind that commits only at account zero (VarInit, ConstexprBody: a charge is a miss of that
    scope): `Key(id)`; a Deduction scope with an active `DeducedDefaultAttempt`: `Attempt` (default-argument
    or signature miss by the frame shapes of 3349 / 3411); else continue;
 5. any other frame: continue. At the bottom: `Extent` if one is open, else `None`.
A shadow scope of the verifier counts as recording. `note_extent_miss()` applies the result: `Key` sets
`misses = 1` if it is 0 (as 3344); `Extent` sets `missed`; `Attempt` as WP-5018; `Blocked`, `Repeat`, `None`
nothing; it returns at once while `no_value_depth > 0`. `note_key_unproven_operand` (3551),
`note_deduced_eval_miss` (3446) and `note_signature_eval_miss` (3456) become calls of it (with
`ScopeEvent::ConstexprLookup(e)` for `Key` when there is an expression). `frames_in_deduction_region` (3376) and
`in_signature_eval` (3425) are deleted; `in_deduced_eval_attempt` (3435) is `extent_holder() != None/Blocked`.

H2 entity extents (X1). `begin_extent(entity)` / `end_extent()` generalize `begin_signature_eval` (3466) /
`end_signature_eval` (3480): function specialization, templ/funcs.rs:200/214 and 333/341 (unchanged sites);
class, `instantiate_class_as` (templ/class.rs:1891) from before `select_class_spec_partial` (1915) to every
return after it, and `instantiate_member_class` (2042); variable, `instantiate_var_spec_decl` (templ/var.rs:180).
`end_extent`: if `missed`, insert into `extent_miss`, then `note_extent_miss()` for the holder below (X3, first
instantiation). `deduced_signature_missed` (3493) stays the reuse reach of a function specialization.

H3 reuse of an entity extent (X3). First statements of `link_completion` (2741, after the `subst_keys_on`
test, before the `spec_info` filter so that member classes count): if `extent_miss` holds the entity and it is
not being defined, `note_extent_miss()`. This covers the reuse return of `instantiate_class_as` (1904), every
completion wrapper (class.rs:1255-1452) and templ/var.rs:76, 222: the paths R3 already requires to be identical
for first completion and reuse.

H4 on-demand parts (X2). `reach_part(kind, entity)`: `if !part_proved(kind, entity) { note_extent_miss() }`.
Proofs (closed; anything else is unproved): the entity is not instantiated from a template; body:
`!has_dependent_constexpr_definition`'s pattern test (`body_may_need_dependent_lookup`, 4258) or a linked
ConstexprBody key; initializer: `!has_dependent_initializer` (4900), the concept delegation of 3704, or a linked
VarInit key, where `has_dependent_initializer` also holds when the variable's pattern type is dependent and
`dependent_object_init_unproved` does not prove the object (r2 amendment: a written initializer that is not
value-dependent proves only itself; the value of an object of a dependent class type also comes from that class's
default member initializers, the selected constructor and, for a polymorphic class, its overriders, and a conversion
to a dependent type can select a conversion function template). Such an object is proved only by the extent rules:
the concrete class and, transitively, its bases and class-typed fields are not polymorphic template
specializations, have no summary bit (X3) and have proved default member initializers
(`class_value_init_proved`), and every node of the concrete initializer is transparent (H5's list) or a
construction, call, default argument or default member initializer whose part is proved
(`concrete_init_is_proved`). No key kind exists for a constructor or a default member initializer, so there is no
delegation: anything else charges (event (b)). The test applies wherever the initializer proof is used: the root
walk's variable arm (`var_template_init_account`, both the specialization and the static member branch), X2's
`reach_part`, the binding delegation of a row's entity and the purity of a variable read; default argument: the pattern parameter's default is not value-dependent
(`initializer_may_need_dependent_lookup`); default member initializer: `!has_dependent_default_member_init`
(4368); exception specification: the pattern declares none, `noexcept`, `throw()`, or a non-value-dependent
operand, and the function is not an implicitly declared or defaulted member of a templated class; enumeration:
`!has_dependent_enumerator_value` (4922). Reach sites outside constant evaluation, beside the request hooks
that already hold for first use and reuse alike:
 - `try_deduce_return_type` (deduce.rs:954), first statement, when the pattern's declared return type holds a
   placeholder (the test of 964-968). `deduced_return_mismatch` (templ/deduce_call.rs:485) and
   `overload_member_type` (3393) call it instead of instantiating directly.
 - templ/var.rs:66-73 (placeholder variable specialization) and `note_var_reference` (templ/class.rs:2490,
   before the `decl_only` test) when the pattern type holds a placeholder or is an array of unknown bound.
 - `resolve_exc` (class/special/excspec.rs:53), first statement.
Inside constant evaluation the reach is the root walk (H5). Backstop: `pop_inst_frame` (templ/stack.rs:644),
after the pop of an on-demand frame, calls `reach_part` for its entity, so a first reach is charged by
construction and the listed sites exist for reuse.

H5 evaluation roots. `with_oven` (oven_bridge.rs:632) takes `root: EvalRoot { Expr(e), Noted(e), Var(v),
Call(f), Continuation }` and notes it (`Var` / `Call` by `reach_part`), so no entry can omit it; `eval_const`
(760) and `eval_const_at` (809) keep their call before the cache lookup and pass `Noted`.
`note_key_constexpr_eval` (3599) changes:
 - gate: return unless a key scope or an extent is open and the top frame is not an on-demand frame; then one
   `extent_holder()`; `Blocked`, `Repeat`, `None` return (replaces 3603);
 - variable arm: `var_template_init_account` (3704) no longer answers `Complete` for an entity without
   `spec_info` (3706): a static data member or enumerator of a class specialization charges when
   `has_dependent_initializer`. For an `Extent` holder of a class or variable the entity's own canonical
   arguments are passed as `key_args`;
 - `DeclRefExpr` / `MemberExpr` naming a function (callee or not): `has_dependent_constexpr_definition`;
 - `CXXDefaultArgExpr`: `reach_part(DefaultArg, parameter)`, not descended; `UserDefinedLiteral` joins the
   call arm; `CXXBindTemporaryExpr`: the destructor by the call arm; a construction or temporary of a
   polymorphic class that is a template specialization charges;
 - the last arm is `_ => true`. Descended without charge, by name: literals, `ParenExpr`, `ParenListExpr`,
   unary / binary / compound / conditional operators, `ArraySubscriptExpr`, `CXXRewrittenBinaryOperator`,
   implicit / C-style / functional / static / const casts, the `InitListExpr` family (value-init, paren-list,
   array-init loop and index, `std::initializer_list`, designated), `MaterializeTemporaryExpr`,
   `ExprWithCleanups`, `OpaqueValueExpr`, `ConstantExpr`, `SubstNonTypeTemplateParmExpr`, `SizeOfPackExpr`,
   `ConceptSpecializationExpr`, `CXXThisExpr`, `ChooseExpr`, `GenericSelectionExpr`.
`Substituter::static_assert_decl` (templ/subst/decls.rs:2449) raises `no_value_depth` around the condition: a
static assertion holds or the program is ill-formed; it computes no value.

H6 scope close (X4). End of `close_attempt_key_with_omission` (1364): a recording scope of a charging kind
with `misses != 0` or a `ConstexprLookup` event that committed no key calls `note_extent_miss()` once popped.

H7 partial selection. `accepted_partial_has_miss` (3268) becomes `partial_selection_missed(spec)`: true when
any key in `spec_partial_keys[spec]` (accepted or failed; `record_spec_partial_attempt`, 2722) has
`subst_misses != 0`, or the template has partial specializations and no attempt key is cached. The early
return at 3271 goes; `binding_uses_incomplete_partial` (3254) is otherwise unchanged.
A variable template specialization gets the same accounting (r2): before its initializer is proved, a read in the
root walk's variable arm and X2's initializer reach call `var_partial_selection_charges`. With a clean selection
the holder records the accepted partial's delegation (when that key has rows or delegations), as a row's entity
does for a class. With `partial_selection_missed` a DefaultArg, BaseClause, NttpType, PartialMatch, Satisfaction,
VarInit or ConstexprBody key, an entity extent and a deduction attempt charge, for the accepted partial and for
the primary after a failed attempt alike; an Alias key records an attempt edge to every attempt key instead
(WP-4649), as a class reader carries them through its row. A variable template-id makes no row, so the edge is the
reader's only record of the selection.

## 4. Closed list of events
(a) a value-producing unevaluated form without proof (`unevaluated_operand_is_proven`, 3570, unchanged);
(b) a read of a variable, static data member or enumerator whose initializer is unproved; (c) a function named
in an evaluated root whose definition is unproved; (d) a default argument, default member initializer or
exception specification that is unproved; (e) a return type or variable type deduced from an unproved body or
initializer; (f) a node kind outside H5's list; (g) X3; (h) X4. Transitive calls need no event: a proved body is
the same code for every argument, and every function, polymorphic templated object and closure that can enter
it comes from the root, where (c) and (f) check it. This replaces the WP-4641 limit.

## 5. Delegation soundness
A key relies on work outside its own region in three ways only, and each leaves a record in the key.
 D1. A child key scope closed in its region: a delegation entry, linked or counted (§18.14.11, unchanged), and X4.
 D2. An entity extent, named by a row or a completion link of the key. Sound iff every evaluation in the
     extent was held by a key OF THAT ENTITY (its PartialMatch attempt keys, its BaseClause key, the keys of
     substitutions in its member declarations): a reader of the key's rows reaches those accounts from the
     entity (WP-4996's P1 / P2). What no key of the entity held is the summary bit, and X3 charges the reader.
     For partial selection the reader also charges (kinds of `accounts_for_dependent_values`, and VarInit /
     ConstexprBody) or carries the attempt edges (Alias, WP-4649) when `partial_selection_missed`.
 D3. An on-demand part: never through its entity (WP-4996's L), only by X2.
F6: the initializer of `HX<T>::value` is an on-demand part with no proof and no key, so the signature extent
of `f3<T>` gets the bit and every caller charges, first use or reuse; a VarInit key would be delegated to, and
it commits only at account zero. F8: the PartialMatch scope holds what runs under its frame, so
`partial:Prov<...>` charges itself; a reader of `Prov<long>` (primary after the failed attempt) is covered by
H7; b11's VarInit scope sees `partial_selection_missed` and does not commit. F5: X2 at
`try_deduce_return_type`. F7: X2 at the `CXXDefaultArgExpr` arm. Not charged, by D2, and pinned:
`template <class T> struct Bc : IC<bool, noexcept(W<T>())> {};` read as `Bc<T>::value` leaves the reader
complete while `base-clause:Bc<int>` reads `unaccounted=1`.

## 6. What stays complete
 - `has_FormatProvider` / `uses_format_provider` (llvm/Support/FormatVariadicDetails.h): the member
   declarations of `has_FormatProvider<T>` are an alias template-id (keyed), a function pointer typedef and a
   member template; `value`'s initializer is on-demand and has its VarInit key. The `format_provider<X>`
   attempt keys read `detail::use_*_formatter<X>::value`, whose initializer `= __v` is pure; the non-pure
   builtin (`__is_convertible`) is held by the BaseClause key of `std::is_convertible`, a key of that entity
   (D2). No summary bit is set on the chain.
 - `std::__call_is_nothrow<const hash<int>&, const int&>` (libstdc++ 14): the base clause root is a call with a
   linked ConstexprBody key and a non-templated tag argument; `__invoke_result` / `__result_of_impl` evaluate
   only pure `::value` reads in keyed positions; `_S_test` and `declval` declare their return types (no
   placeholder, H4 does not fire) and have fixed exception specifications.
 - `unproven-operand-controls.cpp`: `Id<T>`, `Box<T>`, `Mk<T>` raise no event; `IC<..>::value = v` is pure.
 - Lost: WP-4996's boundary pin (`char test(typename Prov<T>::sel *)`, `sel` a member typedef computed from
   `noexcept(W<T>())`). Cost by X1 + X3: the typedef is an unkeyed evaluation in `Prov<T>`'s extent. Right,
   because it is exactly the member-typedef sibling of §1; the pin flips to `unaccounted=1`.
 - Any other `.refs` change must fall under one event letter of §4 and is listed per file with that letter;
   a control that charges only through a speculative fold is reported, not exempted.

## 7. Census estimate (by reading; replaced by the measured table)
No kind can fall; deduce does not move (not a charging kind). Expected moves of complete keys to a miss:
 - conformance-written-refs: default 10-25 of 172, alias 5-15 of 110, nttp-type 3-8, partial 5-10, sat 5-15.
 - libstdc++ 20 / 23: default 5-20 of 532 / 570, alias 0-10, partial 0-5, sat 10-40 of 1715 / 2034 (computed
   static members such as `_S_store_size` read in constraints or member declarations, (b)).
 - libc++ 20 / 23: 0-10 per kind.
 - llvm-support (C++17): default 300-900 of 28059 (callables with deduced return types written in templates,
   (e); computed static members read through signatures, (b)); alias 100-500 of 75668 (direct reads of computed
   static members; the kind is 100% complete today, which is the hole); partial 50-300 of 43358 (F8's C++17
   path; unkeyed member-declaration evaluations such as `char buf[sizeof(T)]` for a templated `T`, (g)).
Each rise is a value that depended on an evaluation no row and no key recorded. The census prints one line
`extent-charges:` with a count per event letter; every moved key must be explained by it.

## 8. Cost
An event costs one holder walk, ending at the first key scope, extent boundary or on-demand frame (the bound
of `written_key_owner_for`). A reach is one hash probe; extent begin / end a push and a pop. The root walk is
skipped in O(1) inside on-demand frames (function bodies, the hot case) and when no key scope or extent is
open; elsewhere it visits each node of a root once per entry, as today inside key scopes. Deep recursion adds
one `Extent` (12 bytes) per entity being declared; fan-out reuse costs one probe per completion request and
never re-walks an extent. Charges saturate at one per key, so first use and reuse give equal accounts.

## 9. Tests (tests/conformance/written_refs, `-fkiln-written-ref-keys`; valid on clang 19 and 22)
Charge, each for DefaultArg, BaseClause, Alias, NttpType, PartialMatch and Satisfaction where the shape allows:
 - `extent-body-return`: F5 (`noexcept(W<T>())`, `sizeof(S<T>)`, `decltype(auto)`); a placeholder variable
   template; each also after an unrelated earlier use instantiated the callee.
 - `extent-signature-member`: F6; the alias that reads `HX<T>::value` directly; an enumerator of a member enum.
 - `extent-default-arg`: F7 (`noexcept`, `sizeof(S<T>)`, a dependent constexpr call); member and constructor.
 - `extent-partial` (C++17 and C++20): F8; the primary after a failed partial read through a member typedef,
   by a first and by a second reader; b11.
 - `extent-class-decl`: member typedef `IC<bool, noexcept(W<T>())>`; array bound through `sizeof`; variable
   template declared type; a member class; an unkeyed typedef in a field's class; first and second reader.
 - `extent-siblings`: conversion function, constructor, operator call and default member initializer, each
   direct (pinned), through a callee signature and through a member typedef; an exception specification through
   `decltype(&X<T>::f)`; `apply(&g<T>)`; a virtual call on a templated object; a lambda in the root; a
   charging child scope that fails softly after an event.
 - `extent-dependent-object` (r2, F1): a variable template and a static data member of a dependent class type
   with a non-value-dependent initializer, whose value comes from a default member initializer, a constructor
   initializer or a virtual overrider; a nested aggregate member, a private default member initializer and a
   conversion function template; read by every kind. Controls: a dependent class type with proved parts.
 - `extent-var-partial` (r2, F2): the accepted partial and the primary after a failed attempt of a variable
   template read by each kind (an Alias carries edges; `wp5026_r2_var_template_partial_selection_edges_and_charges`
   checks the edge to the accepted key, which the dump does not print). Controls: a pure partial condition.
Complete:
 - `extent-controls`: pure member typedefs; the `Bc<T>::value` pin of §5; a non-dependent default argument; a
   non-templated and a non-dependent-bodied callee with deduced return type; `static_assert` with an unproven
   form in a class body; a fixed exception specification through `&X<T>::f`; a `_v` read with the class's own
   arguments in a member typedef.
 - unchanged: `unproven-operand-controls`, the WP-4996 reductions, every `*-proof` test.
Carry and sweeps: PCH and module interface for `extent-class-decl` and `extent-signature-member`;
`KILN_VERIFY_WRITTEN_REFS` on the suite and the census corpus reports no account divergence between a first
run and its shadow repeat (the detector for a reuse path without a reach site).

## 10. Spec text, spec/ast.md §18.14.11
Replaces "An evaluation inside a class instantiation or another key's scope reached from the signature belongs
to that instantiation or key, as in the key's own region." and the WP-4641 sentence:

> **Extents.** The computation of a key's value is accounted by extent. An extent is a key scope, an entity
> extent (the completion of a class specialization: partial selection, base clause and member declarations;
> the declaration of a function or variable specialization) or an on-demand part (a function body and a
> return type deduced from it, an exception specification, a default argument, a default member initializer,
> a variable initializer and a type deduced from it, a member enumeration's definition). A charge belongs to
> the innermost open extent; no instantiation frame ends the search for it. A key scope records it in its
> account. An entity extent records it in a summary kept with the entity, and every substitution that
> reaches the entity, at its first instantiation or later, is charged once while the summary is set. An
> on-demand part is charged to whatever reaches it, at every reach, unless its pattern is proved independent
> of template arguments or it has a committed key of its own that the reacher records as a delegation;
> charges inside it are not attributed again. A scope that closes without a key after it recorded a charge
> charges its parent. A key thus relies on other work only through a delegation it records, an entity whose
> every evaluation was held by a key of that entity, or a proved part; and on a specialization's partial
> selection only if every attempt key, accepted or failed, exists with account zero. In a constant evaluation
> every node kind is listed as transparent or charges, and every entry to the evaluator notes its root. A
> static assertion computes no value and raises no charge.

## 11. Riskiest points
1. Reuse equals first use. A first reach is charged by construction (extent end, frame pop); a reuse only
   where a reach site exists (H3, H4). A path that uses a complete class or a deduced type without a
   completion request stays open (the census's `unrecorded-selection` count shows R3 has such paths). The
   shadow-repeat comparison of §9 is the gate.
2. One summary bit per class. An unkeyed layout evaluation (`char buf[sizeof(T)]`) charges readers that only
   name a typedef, and it spreads through fields and unkeyed typedefs (not through base clauses, which are
   keys). If the measured rise is dominated by it, the remedy is to key more member-declaration positions,
   not to weaken X3.
3. F8's C++17 cause was not located by reading. H1 makes the open PartialMatch scope the holder of anything
   under its frame, and the class extent (begun before selection) the holder otherwise. If the form is folded
   before a root contains it, the folding site calls `note_key_unproven_operand`. Find the cause first: the
   test requires the charge on the partial keys themselves.
4. Sealing the Oven entries makes speculative folds charge. Sound, but it can cost a control (§6).
