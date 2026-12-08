# WP-4782: which template parameters does a call deduce?

Target: `crates/kiln_ast/src/ns_lookup_default_reach.rs` at 138d49d6d. All paths below are in
that file unless a crate is named. "Relying" = the use needs the parameter's default template
argument, so `require_param_reachable` runs for it. Relying is the default answer.

## 0. Decision

Stop reconstructing deduction from argument syntax plus a lookup re-run. For a resolved call
use two proofs that need no lookup and no scope:

- **O (original proof)**: the recorded specialization arguments show the parameter did not take
  its default in the program as compiled.
- **V (view proof)**: no argument of the call can change between "deduced context" and
  "non-deduced context" under any counterfactual view.

A parameter is deduced iff O and V both hold. The syntactic classifier survives only for
unresolved dependent calls (rules S), where arguments are still as written.
Consequence: `caller_decl` disappears from the classifier. The block-scope using, moved-instantiation scope and view-added overload shapes have no code path left.

## 1. Recorded data: what is used, what must not be used

Used:
- `SpecInfo::args` of the selected specialization: `ast.spec_info(callee_decl)`
  (`kiln_ast/src/templates.rs:160`), canonical through `ast.types.canonical_args`.
- `ast.templates.defaults` (`ColdMap<param DeclId, TemplateArg>`, `templates.rs:386`), read
  over `ast.redecls_of(ent)` as `entity_has_tmpl_default_at` already does.
- Every declaration of the unit (`ast.decls.ids()`), for the function-name census (rule N).
- `NsCounterfactual` (`ns_lookup.rs:522`): `add` and `remove` name existing `DeclId`s;
  `new_ns`, `rehome_ns`, `rename_ns` only create, move or rename namespaces. A view therefore
  never creates a function and never renames one.
- For unresolved dependent calls: the definition-time found set, `ast.unresolved_decls(e)`.

Must not be used (each was checked in the code):
- Written-reference rows. A row keeps the selected entity, `found` and the routes of the
  winner only (`kiln_sema/src/written_refs.rs`, `note_function_name_routes`,
  `take_written_name_candidate`); the size of the candidate set is not recorded, and the table
  may be off (`written_refs.is_on()`).
- `ExprFlags::HAD_MULTIPLE_CANDIDATES` (`expr.rs:324`): defined, never set by sema.
- `SpecInfo::defaulted`: set only by `suppress_default_args` for class and variable
  specializations (`kiln_sema/src/templ/class.rs:262`, `var.rs:137`); always 0 for functions.
- The shape of a converted argument as evidence that it was not a braced list. List
  initialization from `{x}` can leave plain `x` with no marker: `reference_list_init`
  (`kiln_sema/src/init.rs:2384`, reference-related single element, `init_from_expr`) and the
  [dcl.init.list]/3.2 branch of `init_from_list_in` (`init.rs:2115`; `keep_list_copy_braces`
  marks only a `CXXConstructExpr`). So the earlier `_ => true` arm of
  `is_arg_deducible_for_param` is fail-open for shapes B1 and B2 below (found by reading; not
  run). No rule below depends on recognising braces in a converted argument.
- Any lookup from `semantic_namespace(caller)`, a qualifier namespace or a naming class.

Assumption A (owned by the other view checks, not by this one): every surviving written name
still selects the same entity in the edited program, so typed argument expressions keep their
types.

## 2. Rules R: resolved calls

Applies when the callee declaration is a function template specialization:
`ast.spec_info(decl)` is `Some` for the `DeclRefExpr`/`MemberExpr` callee of a `CallExpr`,
`CXXMemberCallExpr`, `CXXOperatorCallExpr`, for `ast.exprs.constructor(e)` of a
`CXXConstructExpr` / `CXXTemporaryObjectExpr` (shape C1), and for `operator_new` /
`operator_delete` of a `CXXNewExpr` (with `placement` args) or `CXXDeleteExpr` (unresolved
dependent `new`/`delete` falls back to global/concrete-class candidates with the empty deduced
set). Let `ent = primary_template_entity(spec.template)`, `A = canonical_args(spec.args)`,
parameters `p_0..p_n` of `ent`. If `A` does not have one entry per parameter, every parameter
is relying.

- **R1 explicit** ([temp.arg.explicit]/3-4, [temp.param]/14). Parameter `j` is explicitly
  specified iff `j < min(n_explicit, first_pack_index)`. Parameters after a template parameter
  pack are never explicit: the pack absorbs every remaining explicit argument. The current
  `j < n_explicit` test in `check_template_id_args` is fail-open (shape P1). Pack parameters
  stay skipped (a pack has no default).
- **R2 = O(j)** ([temp.deduct]/5: a parameter that is neither explicit nor deduced takes its
  default). Let `D_j` be the one written default of parameter `j` over the redeclarations of
  `ent`. O(j) holds only in these two cases:
  - O-a: `D_j` is `ArgView::Type(t)`, `!ast.types.is_dependent(t)`, the canonical `t` is built
    only from builtin types, pointers, references, arrays, function types, enumerations and
    named classes (no closure type; any other `TypeView` fails), `A[j]` is `ArgView::Type(a)`
    and `canonical(a) != canonical(t)`.
  - O-b: `D_j` is exactly the type parameter `(depth, k)` of the same list, `k < j`, both
    `A[j]` and `A[k]` are types and `A[j] != A[k]`.
  Soundness: had the default been used, `A[j]` would equal the default. Everything else
  (non-type and template template parameters, other dependent defaults, equal types, a missing
  or ambiguous default) is unproven: relying.
- **R3 = V(call)** ([temp.deduct.call]/6, [temp.deduct.type]/5.6, [over.over]). Scan all
  argument subtrees with `ast.exprs.children_into`, at most `ARG_SCAN_BOUND = 256` nodes per
  call; over the bound V fails. When the scan meets a call-like node it exempts
  `unwrap_callee_expr(callee)` and scans the other children. A node is a *function-name use*
  when it is not exempt and
  - its kind is `UnresolvedLookupExpr`, `UnresolvedMemberExpr`, `DependentScopeDeclRefExpr`,
    `CXXDependentScopeMemberExpr`, `CXXSpliceExpr`, `RecoveryExpr`, `OpaqueValueExpr` or
    `PseudoObjectExpr`, or
  - it is a `DeclRefExpr`/`MemberExpr` whose declaration kind `is_function()` or is
    `FunctionTemplate`, or
  - its type is `QualType::OVERLOAD`.
  V holds iff every function-name use is stable by rule N. The scan covers list elements,
  constructor arguments and `&`/parentheses without naming wrapper kinds, so a wrapper the
  classifier does not know cannot hide a name. A name deeper in the tree (`f(g(h))`) only
  costs precision.
- **R4 verdict** per non-pack, non-explicit parameter that the existing gate selects
  (`removed_tmpl` touches it, or `ctx.moved` and `entity_has_tmpl_default_at`):
  - `not V` with `ctx.moved`: always `refuse(ent)` (whether O holds or fails): at the new
    place the argument may gain an overload (turning a deduced parameter into a defaulted one,
    shape M2) or lose an overload (turning a defaulted parameter into a deduced one), silently
    naming another specialization even when the default is reachable.
  - O and V: deduced, no check.
  - Otherwise (`not O`, or `not V` without `ctx.moved`): relying, `require_param_reachable`.
- **R5 candidates other than the winner.** When `ast.exprs.member_overload(callee)` is present
  on a resolved call, the winner is classified by R; the other candidates get the empty
  deduced set. Rules S never run on a resolved call (its arguments are converted). In
  `check_decl_or_member_call`, test `spec_info(decl)` before `member_overload`.
- **R6 CTAD** ([over.match.class.deduct]). `check_ctad_type` ignores the arguments today
  (shape C2). Use the same two proofs: `spec` is that of the class of the selected constructor
  (`ast.decls.get(ctor).ctx()`), `D_j` the class template's defaults, V over the
  initializer's arguments. `find_init_ctor` returns the construct expression as well; without
  it, the deduced set is empty.

Unchanged: `collect_deducible_from_fn_decl` ([temp.deduct.decl]: declarations have no
overload sets and no lists), and `None` for standalone template references.

## 3. Rule N: a function name that is one function in every view

Answers "can the view turn this name into an overload set" without looking at the view.

- **Census.** `View::fn_name_census()`, a `OnceCell<HashMap<DeclName, Two-state>>` beside
  `ns_name_presence` (`ns_lookup.rs:1292`, same `One(entity)` / `Many` shape). One pass over
  `ast.decls.ids()`: each declaration whose kind `is_function()` or is `FunctionTemplate`, with
  a non-empty name, is counted under its redeclaration chain only (`ast.first(d)` — never
  collapsing instantiations); any function with `ast.instantiated_from(d).is_some()` (or
  `ast.instantiated_from(ast.first(d)).is_some()`, such as non-template hidden friends
  instantiated from a class-template pattern) marks its name `Many`. All scopes count:
  namespaces, classes, block-scope declarations, friends, instantiated members. Using-shadows
  are not counted (their targets already are).
- **Stable.** A function-name use is stable iff it is a `DeclRefExpr` (not a `MemberExpr`) to
  `d` with kind `Function` or `CXXMethod`, `ast.spec_info(d)` is `None`,
  `ast.described_template(d)` is `None`, `ast.instantiated_from(d)` and
  `ast.instantiated_from(ast.first(d))` are `None`, the expression carries no explicit
  template arguments, and `census[name(d)] == One(ast.first(d))`.
  For an `UnresolvedLookupExpr` (rules S only): every `ast.unresolved_decls` entry, through
  `unwrap_using_shadow`, maps to that one entity, under the same conditions.
- **Why it is sound for adds and moves.** Ordinary lookup of a name that is not a call's
  postfix-expression performs no argument-dependent lookup ([basic.lookup.argdep]/1), so its
  result is a subset of the functions of that name declared in the unit. A view cannot create
  or rename a function (§1). With one function entity of that name in the unit, the name is
  one non-template function wherever the use or any other declaration is moved, whatever
  block-scope using-declarations, using-directives, template definition scopes or added
  declarations are involved. A function template or a specialization is never stable
  ([temp.deduct.call]/6.1; `f(g<int>)` is refused although clang deduces).
- A rule keyed on `delta_names` (names the view adds or removes) is not enough: a moved use
  can meet a function that was already there (shape M2).

Delete `ns_closure_has_overload`, `fn_cand_conflicts`, `is_overloaded_function_ref`,
`is_decl_ref_arg_deducible`, `is_unresolved_arg_deducible`, `all_non_pack_tmpl_params_explicit`
and every `caller_decl` parameter.

## 4. Rules S: unresolved dependent calls (template patterns)

Applies only when the call is type-dependent or its callee is unresolved
(`UnresolvedLookupExpr`, `CXXDependentScopeMemberExpr`, `DependentScopeDeclRefExpr`, an
overloaded `MemberExpr`, or a `DeclRefExpr` to a `FunctionTemplate`). There the arguments are
unconverted, so a braced list is an `InitListExpr` (shape S2 pins this). Each instantiation is
a resolved call and is checked again by rules R, with its own context.

`deduce_syntactic(P, arg, out, depth)` replaces `is_arg_deducible_for_param` and returns a set,
not a bool. `depth >= UNWRAP_BOUND`: nothing. Peel `ParenExpr`, `ConstantExpr`, and
`UnaryOperator` `AddrOf`/`Extension`. Then by kind, with a wildcard arm that adds nothing:

- **S1 list** ([temp.deduct.call]/1, [temp.deduct.type]/5.7). `InitListExpr`, or
  `CXXStdInitializerListExpr` over one. Strip references and cv from `P`:
  - `std::initializer_list<P'>` (`std_initializer_list_elem_type`), list not empty:
    `deduce_syntactic(P', e, out, depth + 1)` for each element `e`.
  - `P'[N]` (new `array_param_elem_and_bound`, from `is_array_param_type`), list not empty:
    the same for each element; then, when `N` is a deducible non-type parameter expression,
    `collect_deducible_nttp_expr(N, out)` (the length deduces `N`, never `P'`).
  - anything else, an empty list, a designated list: nothing.
  Nested lists recurse through the same rule with `P'`. An element `{}` adds nothing (array-of-empty-lists shape).
  The union over elements is exact: each element deduces independently, and inconsistent
  results make the candidate non-viable.
- **S2 other list-like or converted kinds**: `ImplicitValueInitExpr`,
  `CXXScalarValueInitExpr`, `NoInitExpr`, `DesignatedInitExpr`, `DesignatedInitUpdateExpr`,
  `CXXParenListInitExpr`, `ParenListExpr`, `ArrayInitLoopExpr`, `CXXConstructExpr`,
  `ImplicitCastExpr`, `MaterializeTemporaryExpr`, `CXXBindTemporaryExpr`, `ExprWithCleanups`,
  `CXXDefaultArgExpr` ([temp.deduct.type]/5.5), `PackExpansionExpr`: nothing.
- **S3 names** ([temp.deduct.call]/6). A function-name use (R3's definition) adds
  `collect_deducible_in_type(P)` only when stable by rule N. `DeclRefExpr`/`MemberExpr` to a
  non-function declaration (variable, parameter, field, binding, enumerator, non-type template
  parameter) is typed (S4). Dependent names (`X::h`, `x.h`) add nothing: an instantiation may
  make them overload sets.
- **S4 typed** ([temp.deduct.call]/1, /4: a successful deduction of `P` against a type
  deduces every parameter in a deduced context of `P`). Whitelist: literals, `CXXThisExpr`,
  `PredefinedExpr`, `SourceLocExpr`, the call kinds, `CXXRewrittenBinaryOperator`,
  `UnaryOperator` (others), `BinaryOperator`, `CompoundAssignOperator`, the conditional
  operators, `ArraySubscriptExpr`, the explicit casts, `CXXTemporaryObjectExpr`,
  `CXXUnresolvedConstructExpr`, `CompoundLiteralExpr`, `CXXNewExpr`, `LambdaExpr`,
  `SubstNonTypeTemplateParmExpr`, the trait, `sizeof`, `noexcept`, `typeid` and `requires`
  kinds. Adds `collect_deducible_in_type(P)`.

`collect_deducible_from_call_args` keeps its pack handling ([temp.deduct.type]/5.8) and
`has_pack` still yields the empty set.

## 5. The moved-instantiation walk

- Classification is context-free: it reads the specialization's arguments, the defaults and
  the census. It needs neither the template definition's scope nor the point of
  instantiation, because the names in an instantiated body are already bound and rule N
  holds in every scope. `visit_moved_implicit_inst` keeps passing the moved user's `ctx`;
  that context is used only where it is right, as the placement for `require_param_reachable`
  (the instantiation happens no earlier than its moved user, [temp.point]).
- This also repairs the memo. `visited_moved_insts_placed/unplaced` cache one verdict per
  specialization, but the earlier classifier classified with `ctx.decl` of whichever moved user came first.
  With a context-free classification the cached verdict is the same for every user (M1).
- Fail-closed fallback: R4's `refuse(ent)` for "O and not V" under `ctx.moved` applies inside
  the walk as well.

## 6. Attack shapes for the tests

Prelude `P(D, X)`: `template<class T = D> int f(X); template<class T> int f(X) { return 0; }`.
E1 removes the first `f`. Verdicts: **R** refused and clang 19/22 reject the edit; **R\***
refused although clang accepts (deliberate over-refusal); **Ok** certified and runs.
`RefuseCase` asserts a clang rejection, so R\* needs a third case kind (kiln refuses, clang
compiles the edit) to pin the over-refusals. New shapes are from reading the standard and the
code: confirm each with the clang oracle before encoding it.

| id | shape | edit | verdict |
|---|---|---|---|
| A4 | block-scope `using M::h;`, `f(h)` | E1 | R (O fails: `int` = default) |
| A5 | `x.template m<>(h)` in `T::use_m`, `r` moved earlier | move | R |
| A6 | second `h` moved into `N` | E1 + move | R |
| A7 | `P(S, const T (&)[2])`, `f({{}, {}})` | E1 | R |
| B1 | `P(S, const T&)`, `S s;`, `f({s})` (braces lost, reference binding) | E1 | R |
| B2 | `struct S { int a; }; S mk();`, `P(S, T)`, `f({mk()})` (braces lost, prvalue) | E1 | R |
| B3 | `P(long, T)`, `f(0)` | E1 | Ok |
| B4 | `P(int, T)`, `f(0)` (deduced type equals the default) | E1 | R\* |
| P1 | `template<class... Ts, class U = int> int f(Ts..., U* = nullptr);` + same without the default; `f<int, long>(1, 2L)` | E1 | R |
| C1 | `struct S { template<class T> S(int); }; template<class T = int> S::S(int) {}`, `S s(1);` moved before the definition | move | R |
| C2 | `template<class T = int> struct B; template<class T> struct B { B(T); }; B b({});` | remove first | R |
| N1 | `namespace M { struct X {}; void h(X); }`, `void h(int);`, `P(long, void (*)(T))`, `f(h)` (other `h` reachable by ADL only) | E1 | R\* |
| N2 | `struct X { friend void h(X) {} }; void h(int);`, as N1 (hidden friend) | E1 | R\* |
| N3 | `void only(int);`, `P(long, void (*)(T))`, `f(only)` and `f(&only)` | E1 | Ok, same for both |
| N4 | `template<class U> void g(U);`, `P(int, void (*)(T))`, `f(g)`; `P(long, ...)`, `f(g<int>)` | E1 | R; R\* |
| N5 | `struct S { void m(); void m(int); };`, `P(S, void (T::*)())`, `f(&S::m)`; with one `S::m` and `D = S2` | E1 | R\*; Ok |
| N6 | `P(int, T)`, `f([](auto x) { return x; })` | E1 | Ok |
| N7 | `enum class E { h }; void h(int);`, `P(long, T)`, `{ using enum E; return f(h); }` (enumerator, typed) | E1 | Ok |
| N8 | `P(long, std::initializer_list<void (*)(T)>)`, `f({only, only})`; `P(int, ...)`, `f({h, h})` with two `h` | E1 | Ok; R |
| L1 | `P(S, std::initializer_list<std::initializer_list<T>>)`, `f({{1, 2}, {3}})`; `f({{}, {}})` | E1 | Ok; R |
| L2 | `template<class T = S, unsigned long N> int f(const T (&)[N]);` + same without the default; `f({{}, {}})` (`N` deduced, `T` not) | E1 | R |
| D1 | `template<class T, class U = T> int f(T, U);` + same without; `f(1, 2.5)`; `f(1, {})`; `f(1, 2)` | E1 | Ok; R; R\* |
| D2 | `P(decltype([] {}), T)`, `f(0)` (closure default: O unprovable) | E1 | R\* |
| M1 | two moved users in different namespaces, same specialization; both orders of `add` | move | same verdict in both orders |
| M2 | `void h(int); int k() { return f(h); } void h(double);`, `P(long, void (*)(T))`, `k` moved after `h(double)`, defaults untouched | move | R (R4, "O and not V") |
| S1 | `template<class X> int g() { return f(X::h); }`, never instantiated | E1 | R\* |
| S2 | `template<class X> int g(X x) { return f({x}); }`, `g(0)`; assert the pattern argument is an `InitListExpr` | E1 | R |
| S3 | resolved member call `x.m({s})`, `m` an overloaded member template with the default on its out-of-line definition | move | R (R5: rules R, not S) |

Earlier positive controls that certify a call whose deduced type equals the default (B4) now refuse:
change their default type, or move them to the R\* kind.

## 7. Cost

- Kept: the per-session memoized linear walk and the placement ordering of the earlier classifier.
- Removed: per-argument namespace-closure and base-class walks (up to `UNWRAP_BOUND` scopes,
  one `lookup_local` each).
- Added, all behind the existing gate (touched default, or moved use of a defaulted parameter):
  R2 is O(1) per checked parameter; R3 is at most 256 nodes per call, once per call and only
  when some parameter passed R2; the census is one lazy pass over the declarations per view,
  then one hash read per query; S1 visits each list element once, depth `UNWRAP_BOUND`.
- `step(1)` per scanned node and per census declaration, as elsewhere in the file.
  `wp4782_moved_implicit_inst_scales_linearly` must stay green.

## 8. Also part of this change

- `spec/ast.md` §4.3, default-argument reachability paragraph (line ~1427): replace the
  braced-list / overload-set wording with rules R, N and S.
- `changelog.d/wp-4782.md`: list the deliberate over-refusals (B4, N1, N2, N4, N5, D1, D2, S1).

## 9. Outside this change

- A view that adds an overload next to a use that is neither moved nor gated (no touched
  default) can flip a deduced parameter to its default. R4 sees it only when the check runs;
  whether another view check refuses that edit was not established.
- Precision can be recovered later by having sema record, per call, which template parameters
  took their default (touches deduction and PCH/BMI carriage). Not needed for soundness.
