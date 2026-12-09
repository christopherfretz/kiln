# WP-4832 design: odr-use of an early-resolved function template-id

Scope: `&f<int>` / `f<int>` / `&S::m<int>` resolved early by
`resolve_single_template_id` (overload/address.rs ~694 on the PR head) and later
retargeted by `retarget_template_id` (~1199-1246). Base = origin/main 992ea6df5,
PR = #1470 head d852dd55b6fd. Probes are in `docs/design/wp-4832-probes/`; clang 19
and 22 agree on every one; "base kiln" is a base-equivalent debug binary.

## 0. Verdict

Model (b), completed: the early `DeclRefExpr` is a *provisional* resolution. Its
use effects (odr-use, instantiation, undefined-use record, exception-spec need,
immediate-function check) run at one *use point*, through one commit function,
in that order. Retarget and no-match drop them. (c) already holds in template
definitions and stays; (a) is rejected. The PR's plumbing is kept; its three
open-coded flushes become the commit function, `template_id_queued` is deleted,
ordering hooks are added. WP-4839 folds in. F3 (WP-4841) stays separate (2.3).

## 1. The model

### 1.1 Standard

- [over.over]/1,3, [temp.deduct.funcaddr]/1: with a target the template-id is
  an overload set and the target selects; without one the explicit arguments
  alone do ([temp.arg.explicit]/4).
- [basic.def.odr]/3,7: a function is *named by* (so odr-used by) an expression
  only if it is the **selected** member. A retargeted early specialization is
  never named.
- [temp.inst]/5,8,11: a definition is instantiated only if odr-used or needed
  for constant evaluation ([expr.const]/21: a constexpr function *named by*
  the expression); otherwise the implementation "shall not". /10 allows the
  declaration. Same for the *noexcept-specifier* (/15, [except.spec]/13).
- [expr.const]/18-20 (now [expr.const.imm]): whether `a<int>` is immediate
  depends on its body, so the order is fixed: instantiate, then check.
- [temp.deduct.funcaddr]/2: a placeholder return type is a non-deduced
  context; the body is instantiated only if deduction against the target
  succeeds.

Instantiating `A::f<int>` in the repro is therefore non-conforming.

### 1.2 clang (observed)

clang keeps the template-id an `UnresolvedLookupExpr`. Each template-id has one
*final* resolution, which builds the `DeclRefExpr`
(`FixOverloadedFunctionReference` -> `BuildDeclRefExpr`: `DiagnoseUseOfDecl`,
`MarkDeclRefReferenced`). Its time:

- **Target context** (initializer, argument, return, cast to a function-ish
  type): the conversion's *perform* step. Trial sequences form the
  declaration and mark nothing. Never performed means never marked.
- **No-target context** (`CheckPlaceholderExpr`: operand of a built-in
  operator, conditional operand, cast to void, discarded value): when the
  *parent* node is built. Parent never built means never resolved.
- **Dependent target** (`P p = &f<int>;`): unresolved until instantiation. In
  a dependent context a resolved reference is not odr-used
  (`OdrUseContext::Dependent`); the rebuild at instantiation marks it.
- constexpr and deduced-return definitions are instantiated at the mark,
  others queued (`MarkFunctionReferenced`).

| probe | clang | base kiln |
|---|---|---|
| `r1` repro; `g1` top-level constexpr init; `g4` argument; `g5` `static_cast`; `t2` call overload picks the retargeting candidate | accept | reject |
| `g3` non-constexpr `f` in a template | accept | reject |
| `g2` non-constexpr `f`, top level | accept | accept (`template_id_queued`) |
| `u1` early spec is an undefined `inline` template | silent | `-Wundefined-inline` (WP-4839) |
| `f1` `int(*fa)(int)=&a<int>`, `a` escalates | error | error |
| `i6` same, second `a(T,U)`, target `int(*)(int,long)` | accept | accept |
| `i2` `P p=&a<int>` in a template, `P=int(*)(int)` | error | **accept** (base bug) |
| `f3/d3/d4/d7` deduced return + mismatching target | accept | reject (WP-4841) |
| `d1/d2/d5/d6` deduced return, no target | body instantiated | same |
| `o1/o2/o10-o13` no-target operand, later error | instantiation error first | same |
| `o4` `take2(&f<long>, d)`, 2nd argument fails | instantiation, then argument | same |
| `o3/o9/o14` never performed; `o5-o8` parent never built | no instantiation error | error printed |

### 1.3 Where kiln marks too early

1. Parse-time build outside a template: `finish_overload_ref` ->
   `build_decl_ref` (expr.rs ~3270) and the member paths (member_expr.rs
   ~2835, ~3789) call `mark_function_referenced`; for constexpr and
   deduced-return specializations `note_used_for_instantiation` (templ/class.rs
   ~3050) instantiates at once. `template_id_queued` only withdraws a queued one.
2. Instantiation of an enclosing template: the non-dependent `&f<int>` is a
   *shared* expression; `mark_shared_expr_referenced` (templ/subst/shared.rs)
   marks it before the rebuilt dependent parent converts it.
3. A ULE re-resolved by substitution (subst/exprs.rs:798 etc.) is path 1.

In a template *definition* nothing is marked (`in_template()` return in
`mark_function_referenced`). That is (c), it is correct
([temp.res.general]/6), and it does not change.

### 1.4 The rule

> An early-resolved template-id reference is provisional. Its use effects run
> at its use point, once, through `commit_template_id_use`. A re-resolution
> that selects another function, or none, drops them.

`commit` = `mark_function_referenced(decl, loc)`, **then** the immediate check
on the recorded reference node. Nothing else marks a provisional reference.
kiln already applies this rule to the two other use effects (`pending_deleted`
with `template_id`, `pending_tid_warnings`); odr-use was the one still eager.

Not (a): a constexpr or deduced-return instantiation cannot be taken back
(diagnostics, nested instantiations, escalation status, session and image
records), and USED, the undefined-use record, the exception-spec instantiation
and imported-body marking would each need a withdrawal. Not a general (c):
keeping the ULE until the use is right in the abstract, but the early
reference feeds written refs, `template_id_refs` with its PCH/BMI carriage
(`COLD_TEMPLATE_ID_REF`), the numbering re-runs and every typed consumer. (c)
is used only for F3, where the *type* is unknown.

### 1.5 Use points

Mandatory (valid programs are right with these alone):

- M1 full-expression end: commit all pending, as the **first** step of
  `act_on_full_expr_in` (expr.rs ~854), before `evaluate_immediates_early`;
  also in `flush_pending_deleted` for its other callers (templ/mod.rs:2677).
- M2 before a constant evaluation: `flush_pending_deleted_in(roots)` (the
  oven_bridge sites, subst/types.rs:63) commits the entries inside `roots`.
- M3 a call through it: `act_on_deleted_callee`, when not dependent.
- M4 end of TU (templ/pending.rs ~123): backstop; trace in debug builds.
- Drop: `retarget_template_id`, `template_id_no_match`.

Ordering (clang's timing; each only moves a commit earlier):

- O1 conversion perform: on the `Ok` exit of `conv::implicit_convert`
  (conv/mod.rs:1531) and the direct function binding in `bind_reference`
  (:967), commit the source. Never from `try_implicit_conversion`.
- O2 no-target operand: beside each operand `check_overload_use` in
  `builtin_unary` (expr.rs ~3923, not `&`), `builtin_binary` (~4593, not an
  assignment's right operand), `act_on_conditional` (~5516),
  `discarded_value_checks` (stmt.rs:546), and a cast to void.

### 1.6 Cost and invariants

- Cost: one `Vec::is_empty` test per full-expression, operator, conversion.
- Written refs: untouched (`resolve_written_ref`, `repoint_written_name`
  record what the name denotes, not a use).
- `template_id_refs`: unchanged; it becomes the entry's identity (3, step 1).
  The pointer-to-member copy the PR adds (member_expr.rs ~3779) is needed.
- `template_id_queued` (overload/mod.rs:477): dead; delete. The struct is
  snapshotted, so follow the snapshot layout/version rule.
- PCH/BMI: the list is transient (`#[snap(skip)]`) and must be empty at a
  snapshot or image write (debug assert). A retargeted early specialization
  is never marked, so nothing about it reaches an image or `inst.pending`:
  no image change, no `IMAGE_VERSION` bump.
- Pending-instantiation order moves to "at the conversion", which is clang's.

## 2. The findings

**2.1 F1 (HIGH).** Cause: the immediate check ran at the build, the
instantiation at the flush. Under 1.4 the check is part of the commit, after
the mark. Covers `&a<int>`, `a<int>`, `&S::m<int>` (the recorded node is the
`&` operand, as base passes it) and `(&c<int>)(n)` (M3). The eager
`note_immediate_ref` on deferred paths goes, and with it the two
`forget_immediate_ref` calls the PR added. `immediate_exempt()` is sampled at
the build and stored, because a leftover entry may commit in an outer context.
The same commit on the shared path fixes `i2`.

**2.2 F2 (LOW).** O2 restores base order where base matched clang
(`o1/o2/o10-o13`); O1 gives clang's order in arguments (`o4`). What is left
differs from clang only in full-expressions already in error: where clang
never resolves the template-id (`o3/o5-o9/o14`) kiln still prints the
instantiation error, now after the other error. Dropping the leftovers of an
erroneous full-expression would match clang; not in this package (a missed
hook would then lose a diagnostic instead of moving it).

**2.3 F3 (WP-4841): separate, builds on this.** It cannot fold in: the early
reference needs a type, the type needs the body, and [temp.deduct.funcaddr]/2
forbids the body until no target can reject the parameters. A reference typed
`auto (int)` and retyped at the commit is not acceptable (M1 cannot retype an
embedded node). So, for this case only, do not resolve early:

- `resolve_single_template_id` returns the ULE unresolved when the one
  specialization has an undeduced placeholder return type and no definition
  **and** the set is retargetable (more than one function template, or
  template parameters beyond the explicit arguments). A non-retargetable set
  keeps the early path: a target can only select the same function or none.
- Target contexts need nothing new: `resolve_address_of_overloaded` ->
  `deduce_funcaddr` -> `deduced_return_mismatch` (deduce_call.rs ~475, ~2012)
  instantiates the body only after the parameter types matched.
- No-target contexts need a late resolution (resolve + immediate commit) in
  `resolve_single_overload_candidate` (already at the operator, conditional,
  `decltype`, `sizeof` sites) and at the sites without it: stmt.rs:546,
  `auto` deduction, `implicit_convert` to a non-function target, cast to
  void, variadic arguments, `throw`, conditions.
- The risk is that audit: a missed site is a new rejects-valid ("reference to
  overloaded function could not be resolved") in ordinary code. Own probe
  matrix (`d1..d8` seed), own review, after WP-4832 lands.

**2.4 WP-4839: folds in.** The record is made by `mark_used_at` ->
`note_undefined_use` (undefined_used.rs:48), i.e. by the mark. A dropped
provisional use never marks (`u1`). Add `u1` here and close WP-4839 as
subsumed once it passes on the new head.

## 3. Code changes, in order

Keep from the PR: `SpecialState::pending_tid_uses` and every save/restore of
it (define.rs `Saved`, templ/class.rs `SavedState`, lambda scope, statement
expression, `coro_isolated`, default template argument, subst/local.rs,
`holding_pending_uses`, `setting_aside_uses_outside`); the flag around
`finish_overload_ref`; the deferral at expr.rs ~3278, member_expr.rs
~2835/~3796 and for the root of a shared expression; the drops; all tests.

1. Entry `PendingTidUse { ule, at, decl, loc, imm: Option<bool> }`. `ule` =
   the template-id's `UnresolvedLookupExpr`; `at` = the node the immediate
   check records; `imm` = `Some(exempt)` where base called
   `note_immediate_ref` after the mark, else `None`. Identity is `ule`, found
   with `overload_set_of(e)`; at the build the map has no entry yet, so the
   flag becomes `deferring_template_id_use: Option<ExprId>` carrying it. This
   removes the PR's key widening (`widen_pending_template_id`) and the walk in
   `take_pending_template_id_use`, survives `rebuild_over`, and makes the two
   entries of one `&S::m<int>` (member access, then `&`) one unit.
2. `commit_template_id_use(e)`, `commit_pending_template_id_uses()`,
   `drop_template_id_use(e)` in class/special/uses.rs, each acting on **all**
   entries of the `ule`. Commit: mark, then if `imm == Some(false)` run the
   function-side tests of `note_immediate_ref` and push `at` on
   `imm.pending.refs`. Split `note_immediate_ref` (consteval.rs:1013) into its
   context test and its function test for this.
3. Replace the open-coded flushes (uses.rs ~243, ~296; pending.rs ~126) by
   step 2. Partition in `setting_aside_uses_outside` by `at`.
4. Deferred paths store the entry instead of calling `note_immediate_ref`
   (expr.rs ~3283, member_expr.rs ~3805). Delete `forget_immediate_ref` at
   address.rs ~1151/~1194.
5. Delete `template_id_queued` and `fresh` (address.rs ~723-729, ~1199-1204).
6. M1: first statement of `act_on_full_expr_in`.
7. O1, then O2, last, each with its order tests.
8. spec/sema-overload.md: replace the PR's paragraph by 1.4 and 1.5.

No change to `mark_function_referenced`, the retarget resolution, numbering,
written refs, or image code.

## 4. Test plan (oracle: clang 19 and 22)

- [over.over]/1,3, [temp.inst]/5,11: `r1`; `g1`, `g4`, `g5`, `t2`; `g3`;
  `&S::sf<int>`, `&S::mf<int>`; retargeted default template argument.
- Non-retargeted must still instantiate: `&g<int>` to `int(*)(int)` at top
  level, in a template, as an argument, both orders in one full-expression,
  and a run test that links and calls it (the PR's two files).
- [expr.const]/18-20: the 4 regressed tests unchanged
  (dcl.constexpr/consteval-escalated-address-reason.cpp,
  consteval-escalated-extern-global-reason.cpp,
  consteval-template-address-escalation.cpp, expr.const.imm/p2-examples.cpp).
  New: `f1` with a second overload present; `i6` (accepted); `i2` (error in
  the instantiation); `i3` lines 6, 7, 9; a `consteval` template retargeted
  away (accepted).
- [expr.const]/21, evaluation before the full-expression ends: `i7`
  (`consteval` callee given `&g1<int>`, NTTP `X<&g1<int>>`, array bound
  `(&g1<int>)(1)`), plus a braced initializer with a narrowing check.
- [temp.inst]/15: `n1`. WP-4839: `u1`, top level and in a template.
- Order: `o1`, `o2`, `o4`, `o10`-`o13` exact; `o3`, `o5`-`o9`, `o14` recorded
  with kiln's output and a comment that clang prints no instantiation error.
- Unchanged: over.over/deleted*.cpp, template-id-no-match*.cpp.
- PCH and module image (`pch_snapshot.rs`, `modules_bmi.rs`): `r1` and the
  non-retargeted case with the templates in the preamble / exported module
  and the use in the consumer; `f1`-with-overload (error in the consumer); a
  transitive re-export.
- Gate: full unit, `KILN_ORACLE=19 --oracle-only`, hosted clang 22/19 lanes.

## 5. Risks and limits

- A context that completes an expression without `act_on_full_expr_in` and
  evaluates before M4 gives a wrong "undefined function" in a constant
  evaluation. M2 covers every Oven entry; the M4 trace finds the rest. Watch
  mem-initializers, default arguments, NSDMIs, attribute arguments.
- O1 in a caller that discards an `Ok` result as a trial would over-commit,
  and an unevaluated verify-only trial on caller operands (such as C++20
  `verify_paren_aggregate_init`, which calls `paren_aggregate_init` ->
  `conv::implicit_convert` inside `enter_unevaluated()`) would otherwise pop
  the caller's `PendingTidUse` and no-op `mark_function_referenced`. Every
  discarded speculative trial (`verify_paren_aggregate_init`, `enable_if`
  trial conversion, type-trait / builtin-template / `requires`-expression
  trials, empty pack sweeps, and speculative conversion/lookup probes) runs
  under `discarding_pending_uses` (snapshot + restore discarding inner
  entries), and mid-expression `act_on_full_expr` sites isolate outer uses
  with `setting_aside_uses_outside`. Real unevaluated operands (`sizeof`,
  `decltype`, `noexcept`, `typeid`) never queue entries and do not
  instantiate.
- Leftover entries merge outward at every restore. A drop matches by `ule`,
  so a stale entry cannot be dropped by another use, only committed late.
- Outside this package, each a row of its own:
  1. `i4`: a shared, non-root reference (`int(*p)(int)=&a<int>;` in a
     template) to a specialization that becomes immediate when the
     instantiation marks it is not checked (`recheck_shared_ref`,
     consteval.rs:833, runs before the mark). Accepts-invalid on base.
  2. `e1-e4`: clang instantiates a constexpr specialization named in a
     template *definition* ([expr.const]/21) and eagerly diagnoses `&c<int>`
     of a `consteval` template inside an uninstantiated template definition;
     kiln defers until instantiation. Conforming either way
     ([temp.res.general]/6); diagnostics differ (pinned in
     `template-id-consteval-uninstantiated-template-kiln.cpp`).
  3. `i3` line 8: `(&a<int>)(n)` is "call to immediate function" in clang,
     "cannot take address" in kiln. Wording only.
- No refusal case: every form in scope is handled by the rule.
