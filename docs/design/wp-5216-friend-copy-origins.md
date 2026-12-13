# WP-5216 r4: friend copy origins by construction

Verdict: the sketch is right (derive from reachability, stop stamping per construct) with two changes.
(1) Kind + location is the second rule; the first is the exact pair recorded at the one expression choke
point. (2) "Stamp, then clear the unreachable" becomes "write entries in one settle pass, only on reached
nodes": nothing to clear. Per-site stamping can go entirely: a hack with every site but the `expr()` exit
off gives 0 unaccounted and 0 orphans on F6, F7, F8 and both libstdc++ shapes.

## (a) The rule

State, transient per TU: `Sema.friend_copy.roots: Vec<(root DeclId, pattern DeclId, watermark)>` and
`.pairs: Vec<(new ExprId, pattern ExprId)>`. `ColdExprData::copy_origin` keeps its type and its PCH/BMI carry.
Registration, 2 sites and no per-phase code (lowest watermark per root wins):
- `Substituter::friend_decl` (templ/subst/decls.rs:3011): watermark = `exprs.len()` at entry; at exit push
  the instantiated Friend decl(s) with the pattern friend.
- `Sema::push_inst_frame` (templ/stack.rs:545): when `template` is friend-flagged (`misc().friend()`) and
  `entity` is not in a dependent context, push `(entity, template, exprs.len())`. This covers the body
  (MemberFunction), deferred noexcept (ExceptionSpec), lazily instantiated default arguments
  (DefaultFunctionArg, default_args.rs:113, decls.rs:2319) and any future frame kind.

Exact pairs, 1 site: the exit of `Substituter::expr` (exprs.rs:540, both return paths 557-565 and 600-622)
pushes `(r, e)` when `r` was created by this call and the top inst frame belongs to a registered friend: a
bool in the frame, set by the registration, inherited by a nested frame whose entity is lexically inside the
friend (a lambda's call operator), plus a scope in `friend_decl`. `try_rollback_exprs` (lib.rs:2918)
truncates `pairs`.

Settle: one idempotent function, `Sema::settle_friend_copies`, called after `end_of_tu_instantiations`
(kiln_parse/src/decl.rs:206), before the PCH/BMI writers and any client query. For each root F with pattern
P, in registration order (a nested class template's P is settled before F):
1. `reached` = the nodes of the decl-scoped walk from F (the walker of `Ast::decl_reachable_exprs`,
   reach.rs:1401) created after the watermark. One addition: a `SubstNonTypeTemplateParmExpr` replacement
   child is followed iff it was created after the watermark (reach.rs:680 keys this on the entry: circular).
2. Pattern index of P, built once per P: every non-wrapper node of the same walk from P, keyed by `Loc`,
   value = its root origin (itself, or its own entry when P is an instantiated friend of an outer template).
3. Each reached node without an entry gets, in this order:
   - R1 exact: its `pairs` partner, if the partner is in P's index (innermost pair wins).
   - R2 written counterpart: the indexed node at the same `Loc`. `DeclRefExpr`/`MemberExpr` candidates must
     name the same entity, an instantiation of it, or a parameter/local of equal kind, name and location.
     Same kind is preferred. Tie-break: the candidate in the same child slot of the parent's origin; else
     the k-th in walk order when both sides have the same multiplicity; else the first.
   - R3 implicit wrapper (`ImplicitCastExpr`, `ConstantExpr`, `MaterializeTemporaryExpr`,
     `CXXBindTemporaryExpr`, `ExprWithCleanups`): the operand's origin, or the operand when it is shared.
   - R4 enclosing: the same-slot child of the parent's origin when the kinds and arity agree (R4a);
     otherwise the parent's origin (the allowed fallback).
   - R5 synthesized: no pattern expression exists; marked as a copy without original (D1).
4. Nothing else writes entries. `pairs` and `roots` are cleared.

Soundness.
- Complete: step 3 is total, so every node reachable from F and created after the watermark has an entry. A
  node below the watermark existed before any building for F: a shared original, or settled in a PCH. This
  rests on the two registration sites and the clients' own walker, never on which construct built the node.
  A wrong gate for `pairs` only lowers precision (R2-R4 take over).
- No orphan entries: entries are written at settle only, on reached nodes only; rollbacks precede it and
  nothing is built after it. Clone propagation (kiln_ast/src/expr.rs:3321) is removed. F7 closes by itself.
- Valid origins: every origin comes out of P's index (R1 filtered by it, R2 drawn from it, R3/R4 inherited):
  a root original of this pattern friend, never another declaration's operand.

## (b) Answers

- Is kind+location well defined? Location yes, kind no. Every macro expansion and macro argument run has
  its own expansion entry (kiln_source manager.rs `add_expansion`), so each token occurrence has a unique
  `Loc`: macro.cpp has 0 pattern nodes sharing (kind, loc), 124 copies, 0 imprecise. Kind changes under
  instantiation (`UnresolvedLookupExpr` to `DeclRefExpr`, `CallExpr` to `CXXOperatorCallExpr`, `ParenListExpr`
  to `CXXConstructExpr`): hence R1 first, and R2 by location first, kind second.
- Several nodes at one location: wrappers are excluded from the index and handled by R3. What remains is
  rare: 10-17 pattern locations per libstdc++ TU, 3 in misc.cpp (range-for `__begin` references,
  rewritten `!=`/`<=>`), R2 ambiguous = 0 on both libstdc++ cases, 4 in misc.cpp (tie-break rule above).
- Operator/call rebuilds: R1 pairs the rebuilt root with the written call; the synthesized `operator()`
  callee has no entity-compatible candidate (the object's `DeclRefExpr` names a variable), so it falls to R4.
  F8's surrogate object and lambda capture get their own counterparts through R2 (f8: 0 imprecise).
- Lambdas: the new closure class and body are reached from F through the `LambdaExpr`; R1/R2 map them.
- Range-for: a non-dependent range has its desugared nodes in the pattern (R2); a dependent one has none (R5).
- Default arguments of another declaration and NSDMIs: the walker does not enter `CXXDefaultArgExpr` /
  `CXXDefaultInitExpr`. The friend's own lazily instantiated default arguments are a phase r3 never marks
  (unaccounted at the PR head in noexpr.cpp, nested.cpp, redecl.cpp); the frame registration covers them.
- Nested instantiation of other templates: excluded by ownership, not by the watermark. Their nodes belong
  to other declarations, the decl-scoped walk never reaches them, and the index filter refuses a foreign
  origin. nested.cpp (another template with own friends, NSDMI, array bound, default arguments): 0
  unaccounted, 0 foreign pairs. Excluding the id ranges of nested inst frames is wrong: f8's lambda body is
  built inside a nested frame.
- Watermark scope: one number per root, taken at `friend_decl` entry (at the first friend frame for a
  friend loaded from a PCH/BMI, whose earlier nodes are settled). All later phases are above it.
- Scratch constraint comparisons (overload/redecl.rs `ensure_friend_cmp_constraints`) live in a Sema table,
  are not reachable from the friend and get no entry; r3's "mark if rollback declines" goes away.
- Cost on `<iterator>` + `<iostream>` (lib.cpp, c++26/clang-compat 22, 151276 exprs): 85 instantiated
  friends, 148 nodes stamped (R1 98, R2 14, R3 42, R4 4), under 840 pattern nodes indexed in total. c++20:
  43 friends, 6 nodes. The hack calls `decl_reachable_exprs` per friend (five arena-sized `Vec<bool>`,
  reach.rs:37-44): 321 ms in a debug build, all allocation. That must not ship; see item 3.

Prototype counts (c++26/22; c++20/19 equal), PR head -> hack: unaccounted / orphan entries / imprecise:
- f6.cpp: 9/0/0 -> 0/0/0 (12 nodes R5); f7.cpp: 0/3/1 -> 0/0/0; f8.cpp: 0/0/3 -> 0/0/0
- lib.cpp and macro.cpp: 0/0/0 -> 0/0/0 (148 and 124 copies, unchanged)
- lib2.cpp (20 more std headers with uses): 0/0/0 -> 0/0/0 (205 -> 192 copies, see D5)
- New shapes, all failing at the PR head: misc.cpp 14/0/11 -> 0/0/0 (7 R5); noexpr.cpp 12/0/0 -> 0/0/0
  (4 R5); redecl.cpp 1/0/0 -> 0/0/0; nested.cpp 3/0/2 -> 0/0/2 (2 R5; the 2 imprecise are location-less
  `CXXDefaultArgExpr` under a rebuilt call, which R4a fixes).
The hack lacks R4a, the R2 tie-break and the pruned walker, and stores R1 eagerly. In this directory:
prototype.diff, zz_probe.rs (probe test), cases/, base_all.log, proto_v2_small.log, proto_v2_lib.log.

## (c) r4 implementation list

1. `Sema.friend_copy` state, the two registration sites and the `expr()` exit pair, as in (a). Add the
   frame bool to the inst frame (stack.rs:243 area) and the truncation in `try_rollback_exprs`.
2. `settle_friend_copies` with R1-R5, called from kiln_parse/src/decl.rs after `end_of_tu_instantiations`,
   and again before the PCH/BMI writers if anything can still instantiate in between (it is idempotent).
3. Walker: give `Reach` (kiln_ast/src/reach.rs) a floor mode that skips expr/stmt/type ids below the lowest
   watermark (stmt and type floors taken at the same moment), with visited sets sized `len - floor` and reset
   per root by a touched list. Never prune declarations by id. In debug builds compare with the full walk.
4. Delete in templ/subst: `record_expr_copy_origin`, `callee_replaces_pattern`, `expr_attached_to_call`,
   `stamp_rebuilt_call_callee`, `stamp_rebuilt_init_list`, `stamp_rebuilt_paren_list`, `wrapper_inner_origin`
   (exprs.rs:174-470), `stamp_stmt_expr` (stmts.rs:820) and every `before`-style capture feeding them (about
   40 sites in exprs.rs, stmts.rs, decls.rs 576-610 and 1263-1270, types.rs 142-149, except.rs 1218-1230,
   requires.rs 532-613, mod.rs 1885-1899). Delete the `record_copy_origins` field (mod.rs:312) with its set
   and inherit sites (class.rs:3552, decls.rs:3012, overload/redecl.rs, except.rs:1180, requires.rs
   346/392/401), `Ast::clear_copy_origin`, and the clone propagation (kiln_ast/src/expr.rs:3321).
   Acceptance grep: `record_copy_origin` has exactly one caller, the settle.
5. Spec, spec/ast.md 5.1 (line 5262): replace the paragraph that enumerates functions and discard paths by
   the rule of (a): registration, exact pairs, settle time, R1-R5, the three invariants, and the statement
   that entries exist from settle on. Section 23.4.2 "Copy-origin provenance": keep items 1-4 as the
   classification by friend shape; replace item 5 by R1-R5 (no construct list); add default arguments and
   the R5 state. Bump the PCH/BMI versions only if D1 changes the encoding.
6. Tests in crates/kiln_parse/tests/friend_copy_origin.rs through `verify_friend_accounting` (line 116),
   extended with: zero orphan entries over the whole AST, and "imprecise = 0" (no entity-compatible same-kind
   pattern node at the node's location other than its origin). Cases: F6, F7, F8 verbatim; the `<iterator>`
   + `<iostream>` shape in both configs with the copy count pinned; nested.cpp (exclusion); macro.cpp;
   `T t;` / `T x{}` locals; range-for over dependent and non-dependent ranges; lambdas with captures;
   surrogate and function-object calls; rewritten comparisons; friend default arguments; deferred
   `noexcept(noexcept(...))`; a friend redeclaring a namespace-scope function; a two-level nested friend.
   Add specializations of friend function templates to the harness roots (D2). Keep
   friend_copy_origin_carry.rs, plus one PCH case whose friend body is instantiated in the including TU.
   The PR reports the libstdc++ copy counts before/after and the release-build time of the settle.

## (d) Decisions (taken)

- D1: ADOPTED. A node with no pattern expression at all (`T t;` default-init `CXXConstructExpr`, the
  condition-variable reference and conversions of `while (T w = 0)`, range-for desugaring over a dependent
  range) is a marked copy without original: `ReachableExpr { is_copy: true, copy_origin: None }`, public
  `Ast::is_friend_copy(e)`, stored as a self-edge in the same map (versions bumped, no layout change). Spec it
  as the third state of the contract.
- D2: CONFIRMED scope: bodies of implicit specializations of friend function templates (also of non-template
  classes) are marked, and the harness adds them as roots.
- D3: CONFIRMED: entries appear at settle (after end_of_tu_instantiations); queries are post-TU only. Say so in
  the spec.
- D4: CONFIRMED: default arguments of friends are in scope (part of the head).
- D5: CONFIRMED as at the PR head: an NTTP replacement under a `SubstNonTypeTemplateParmExpr` in a friend copy
  stays owned by the friend with the pattern `DeclRefExpr` as origin.

The `wp-5216-cases/` directory holds the probe inputs, the uncommitted prototype (`prototype.diff`) and the
probe test (`zz_probe.rs`) used for the counts above; the prototype is evidence, not the implementation.
