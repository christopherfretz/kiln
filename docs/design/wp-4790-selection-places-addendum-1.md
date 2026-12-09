
# Selection-place attempt links: addendum 1

Adds to `wp-4790-selection-places.md`; D1-D5 stay. File:line references are at commit
8ed0c67f5009. "Base §n" is a section of that document.

## A1. An attempt carries the home it was noted in

Today a collector buffer is `Vec<SubstKeyId>` (written_keys.rs:448-452) and the home is read
again at attach time (:1657-1701). The sink then compares a place with the home that chose
it, which cannot fail; I2 rests only on `has_boundary_since` (:1325).

**Data** (written_keys.rs):

```rust
pub(crate) enum NotedHome { Unit, Entity { entity: DeclId, synth_class: Option<DeclId> },
                            Key { scope: KeyScopeId, serial: u32 } }
pub struct NotedAttempt { key: SubstKeyId, home: NotedHome }   // fields private to the module
pub type AttemptBuf = Vec<NotedAttempt>;
```

`KeyScope` gets `serial: u32` from a counter at both pushes (:951, :1023), because
`KeyScopeId` is a reused stack index. `AttemptCollector.key_scope` becomes
`home: Option<NotedHome>` (`None` in an exempt home). `AttemptBuf` replaces
`Vec<SubstKeyId>` in collector buffers, `KeyScope::attempt_keys`, `sfinae_attempt_keys`,
`expr_attempts`, the pool, and every function that passes them. Sites that only move a
buffer compile unchanged; those that merge by hand (written_refs_oper.rs:100-108 and its
twin, struct_bind.rs, `stash_expr_attempts`) call a new `merge_attempts(dst, src)`.

**Stamping.** `NotedAttempt` has two constructors, both in written_keys.rs:
1. `stamp_attempt(key)`: `home` = `selection_home()` now. Called by
   `note_selection_attempt_key` (:1583) and by `link_completion` (:2523; requiring a
   specialization complete is an event of the requester's home, base §2.2 R3).
2. `rehome(a, closing_scope)`: only when a key scope closes without a key
   (`finish_scope_attempt_keys`, :1944-1978). It requires `a.home == Key{closing scope,
   serial}` and restamps to the home current once the scope is gone ([temp.deduct]: a
   substitution that commits no key belongs to the immediate context of its opener).

Propagate, stash, take, drain and merge keep the stamp: `propagate_selection_attempts`
picks its destination as R1 does but no longer calls `note_selection_attempt_key`.

**Sink.** `Sema::sink_attempt(place, a)` holds the only calls of `Ast::link_attempt` in
kiln_sema (12 call sites today). It routes by `a.home` and never reads `selection_home()`:
- `Unit` / `Entity`: `link_attempt(place, a.key, owner_of(a.home))`; the existing
  `place_matches_owner` (kiln_ast written_refs_subst.rs:841-897) decides.
- `Key{scope, serial}`: the scope must still be open with that serial; then the existing
  fresh-row / `attempt_keys` logic (:1670-1697) with that scope's marks. At a close with a
  key (:1931-1943) every attempt must carry the closing scope's stamp.
- The direct link to a declared place (:1618-1621) is `sink_attempt(place, stamp_attempt(key))`.

**Mismatch** (owner refuses the place, stale key scope, bad `rehome`): not linked; the key
gets `PLACE_INCOMPLETE(Unplaced)` (carried; D2: it proves nothing); the triple goes to
`rejected_attempt_links`, whose place becomes `Option<SelectionPlace>`.
`KILN_VERIFY_WRITTEN_REFS=1` fails on every entry (base §2.3 check 1). No panic in release.

**I2 is enforced, not assumed.** A link exists only if the sink accepted it, with the
attempt's stamp as owner, and a stamp comes only from `selection_home()` at note time or
from `rehome`. `has_boundary_since` only routes. New invariant I5, a debug assertion in the
note path (:1592-1616): with no boundary between a collector's stamp and now, the
collector's home equals the current home. If it fires on valid code, the input of
`selection_home()` that changed (the spec-key override, :1385, or the rebuild flag, :1378)
is added to `HomeStamp`.

**Check 3 (construct ranges) is deleted.** No producer passes a range, it never enforced
I2, and a range cannot separate the places that get confused inside one home (sibling
token-less rows share a location; `new` and its type lie in one construct; synthesized code
has none). Remove `construct_range`, `verify_attempt_ranges`, `verify_link_ranges` and its
rekey code (kiln_ast written_refs_subst.rs:794-801, 955-968, 1379-1406), the three
`*_in_range` functions and `DeclaredPlace.range` (written_keys.rs:1647, :2156, :2192,
:460), the verifier loop (kiln_sema written_refs.rs:2051-2082) and its sentence in
spec/ast.md §18.14.12. A wrong neighbour inside one home is covered by the rules of A2
and A3 and by tests that assert a key's exact place set in both directions (A5).

**Mutation hook.** `KeyScopes` gets a hidden `fault_no_boundary: bool`, set from a hidden
`ParseOptions` field: `has_boundary_since` then returns `false` and I5 is not asserted. A
body instantiated during a caller's selection then notes into the caller's collector with
the body's stamp, and the sink rejects it at the caller's place (test 34).

## A2. Defaulted comparisons

Candidates for a defaulted `==`, `<=>` or secondary operator ([class.compare.default],
[class.eq], [class.spaceship], [class.compare.secondary]) are tried twice: by the analysis
(`analyze_cmp`, `explain_cmp_not_constexpr`, class/compare/analyze.rs:85-162) in the home
current at the `= default` (the unit, or the class specialization being instantiated), and
by body synthesis (`build_cmp_body`, class/compare/synth.rs:144, from
`define_defaulted_comparison` :91 and the unevaluated build of `resolve_cmp_exc` :560) in
the home `Entity(f)` of a synth entry.

**Place.** For the comparison of subobject `i` of defaulted function `f`: every
`DefaultedCmpMember` row with `cause = Decl(first(f))` and `index = i` (one row; two when
`<=>` falls back to `==` and `<`, [class.spaceship]). With no such row (a deleted
comparison, a skipped row): `decl_type_place(f)`, else R1 propagation. `i` counts direct
bases in declaration order, then non-static data members; an unnamed bit-field is skipped,
an anonymous struct is flattened, an array member is one subobject (its element comparison
is resolved once). A secondary operator has the single whole-object comparison `i = 0`;
the `==` implicitly declared for a defaulted `<=>` is a function `f` of its own.

**Analysis.** Remove the collector around `analyze_top` (:111-113). `Cx` gets
`attempts: Vec<(u32, AttemptBuf)>`; a collector is pushed and popped around each subobject
visit, the base (:216), the member (:251) and the whole-object visit of a secondary
operator (:191), and a non-empty buffer is stored with `cx.subobj_index`, in every mode
(`explain_cmp_not_constexpr` collects nothing today). After the rows are pushed (:116-121)
each buffer is attached by the place rule; reruns that push no rows use the recorded rows.

**Row lookup.** `special.cmp.member_rows: FxHashMap<DeclId, Vec<(u32, TokenLessId)>>`,
filled where the rows are pushed. It is only a cache: on a miss (rows from a PCH or a
module) it is rebuilt by one scan of `token_less_entries()`, and an entry is checked at use
(live, same cause, role and index). The place derives from carried rows only (I4).

**Synthesis (closing the hand-over).** A synthesized body has no written rows, so nothing
takes what `binary_operator` stashes on the expressions it builds (expr.rs:4449-4466); the
stash is then found at `pop_synth` (class/special/define.rs:357). One helper:

```rust
fn cmp_attempt_scope<R>(&mut self, f: DeclId, index: Option<u32>,
                        body: impl FnOnce(&mut Self) -> R) -> R
// expr_mark = ast.exprs.len(); push collector; body; pop;
// drain_expr_attempts_since(expr_mark, &mut buf); attach by the place rule
// (index None: decl_type_place(f), else propagate)
```

- `Synth` gets `subobj_index`, advanced where `Cx.subobj_index` is (analyze.rs:217, :252):
  after synth.rs:300 (base) and :331 (member).
- `cmp_attempt_scope(f, Some(i), ..)` wraps `cmp_visit_subobject` at :300 and :331 and
  `cmp_visit_expanded` at :258 (`i = 0`). Inside it fall the operator selection and its
  rewritten form ([over.match.oper]), `cmp_needs_synth_three_way` and the comparisons of
  `synth_three_way` (three_way.rs:40-46), the conversion to `bool`, `static_cast<R>`,
  `cmp != 0`, the early `return`, and the loop of an array member.
- `cmp_attempt_scope(f, None, ..)` wraps `cmp_build` in `build_cmp_body`: the joins, the
  final `static_cast<R>(equal)` and `return`. It drains what is left, so nothing remains
  at `pop_synth`. Check 4 (dangling hand-over) stays.

**Sink.** Rows are recorded under the analysis home; synthesis runs in `Entity(f)`. Add to
`place_matches_owner` (written_refs_subst.rs:859-873): an `Entity{entity, ..}` owner
accepts a `TokenLess` row of role `DefaultedCmpMember` whose cause is `Decl(d)` with
`first(d) == first(entity)`, whatever its `spec`. No other role gets this clause.

## A3. New-expressions, and operand rows

A new-expression ([expr.new]) has a **type place** (the entry of the type in its
new-type-id) and an **operator place** (the `new` keyword's operator entry or row).

- Allocation and deallocation function selection and the placement arguments' conversions
  link to the operator place. The object's initialization ([dcl.init.general]: constructor
  selection, class template argument deduction of a placeholder) links to the type place.
  This holds in every position: declaration, `return`, argument. `delete` has only the
  operator place.
- `act_on_cxx_new` (new_delete.rs:305) takes `ty_place: Option<SelectionPlace>`; callers
  stop wrapping the whole call in `with_selection_place` (kiln_parse new_delete.rs:120-122;
  templ/subst/exprs.rs:2367-2369). Collector A around the allocation part (:601-850 and
  the deallocation lookup it calls) is stashed on the result for the operator-row writer
  (`note_written_new_delete`, `note_written_spec_oper`). Collector B around
  `new_initializer` (:865-868) is attached to `ty_place` before the function returns
  (else propagated) and is never stashed on the expression.
- `PatternNode::ExprType(e)` means only "the type entry of a construct that names a type"
  (functional cast, cast, `new`, `sizeof`, `alignof`, `typeid`). Five writers store other
  entries in it: stmt.rs:2086, written_refs_oper.rs:214-216, written_refs.rs:311-315,
  overload/call.rs:290, overload/member.rs:594. They write a new node
  `PatternNode::ExprRow(ExprId)` (carried like the others; format versions move).
- `expr_type_place(e)` (written_keys.rs:2489) loses its fallback to `PatternNode::Expr`.
  New `expr_row_place(e)`: `ExprRow(e)`, else `Expr(e)`, else `Oper(e, 0)`. Of the 35
  callers, one keeps `expr_type_place` only if it handles a type-naming construct; one
  that wants an operand's row (return operand, switch condition, conditional operands,
  callee, base, binary operands, templ/subst/exprs.rs:174) calls `expr_row_place`.
- `return e;` ([stmt.return]): see A8 (D15) — return copy-initialization, deduction, and
  completion link to an emitted UDC row or an on-demand `TokenLessRole::ReturnInit` row at
  the `return` keyword, while `return new T(x);` / `return new auto(x);` keep `new`'s
  initialization on `new`'s type/`NewInit` place and allocation on `new`'s operator place.

## A4. Exemptions D3 and D4 stay; both are reachable

- **D4** ([over.match.class.deduct], alias templates). `alias_guide` and
  `build_alias_guide` (templ/ctad.rs:1670, :1717) push `BuildingDeductionGuides`, deduce the
  guide's return type from the alias's type and substitute the guide's parameter types
  (:1894-1920). A type that stops being dependent is resolved there: `typename
  SP<Y*>::type` with `Y = int` completes `SP<int*>`, `link_completion` runs with that frame
  innermost, and the key gets `PLACE_INCOMPLETE(DeductionGuide)` (test 31). Implicit guides
  of a class template (`implicit_guides`, :639) keep every type dependent and never reach
  it. The existing test accepts "the flag or a place" and its shape resolves
  `SP<int*>::type` at the template's definition; it is replaced.
- **D3** ([expr.const]). The Oven re-enters sema through `lend_oven` (oven_bridge.rs:603),
  which pushes the stamp. Function definitions, defaulted comparisons and virtual
  destructors then push a frame or a synth entry and are not exempt. Reflection
  metafunctions push none: `std::meta::is_constructible_type` ([meta.reflection.traits])
  runs the trait engine under `lend_oven` (meta/traits.rs:378, :422) and a constructor
  template it tries is noted with the stamp innermost (test 32). Ordinary `constexpr` and
  `consteval` calls select their callees in sema before evaluation and never reach D3.
- If test 31 or 32 cannot be made to show its reason, that reason, its home case and its
  wire value are deleted instead of kept unexercised.

## A5. Tests

Numbers continue base §5. Keys on, under the verifier, C++20 unless noted; each asserts the
exact place set of every named key in both directions. Common prefix:

```cpp
struct S {}; struct R {};
struct E { template <class T, class = typename T::nope> E(T); E(int); };
bool operator==(const E&, const E&);
bool operator==(const S&, const S&); bool operator==(const R&, const R&);
```

| # | source (after the prefix) | expected |
|---|---|---|
| 20 | `struct P { int a; S s; bool operator==(const P&) const = default; }; bool eq(const P& x, const P& y) { return x == y; }` | verifier passes, no dangling hand-over. `E::E<S>`: only the `defaulted-cmp-member` row of `P::operator==` with index 1. `E::E<P>`: only `written:operator` at the `==` in `eq` |
| 21 | `struct P2 { S s; R r; bool operator==(const P2&) const = default; };` with and without a use | `E::E<S>`: only the row with index 0. `E::E<R>`: only index 1. Same sets with and without the use |
| 22 | `struct D : S { R r; bool operator==(const D&) const = default; };` + use | `E::E<S>`: index 0 (the base). `E::E<R>`: index 1 |
| 23 | `struct A { S s[2]; R r; bool operator==(const A&) const = default; };` + use | as 21 |
| 24 | `template <class X> struct PT { X s; R r; bool operator==(const PT&) const = default; }; bool u(const PT<S>& a, const PT<S>& b) { return a == b; }` | `E::E<S>`: index 0 row of `PT<S>::operator==`; `E::E<R>`: index 1; none rejected |
| 25 | `#include <compare>`; `struct W {}; bool operator==(const W&, const W&); bool operator<(const W&, const W&); struct E3 { template <class T, class = typename T::nope> E3(T); }; std::strong_ordering operator<=>(const E3&, const E3&); struct Q { W w; std::strong_ordering operator<=>(const Q&) const = default; }; bool lt(const Q& a, const Q& b) { return a < b; }` | `E3::E3<W>`: exactly the two index-0 rows (`==` and `<`) of `Q::operator<=>`. `E::E<W>`: index-0 rows only, of `Q::operator<=>` and of its implicit `operator==`. `E3::E3<Q>`: only `written:operator` at `<` |
| 26 | `struct N { S s; bool operator==(const N&) const = default; bool operator!=(const N&) const = default; };` + `a != b` | `E::E<N>`: index-0 row of `N::operator!=` and `written:operator` at `!=`; never a row of `operator==` |
| 27 | `struct NoEq {}; struct Y { NoEq n; bool operator==(const Y&) const = default; };` (defined as deleted) | no row; `E::E<NoEq>`: only the declarator place of `Y::operator==`; verifier passes |
| 28 | driver fixture: `#include <string>`, `#include <system_error>`, `struct P { int a; std::string s; auto operator<=>(const P&) const = default; }; bool lt(const P& x, const P& y) { return x < y; }` | exit 0; no `place=unplaced` line without a reason; twin with `bool operator==(const P&) const = default` |
| 29 | `struct M { template <class U, class = typename U::nope> M(U); M(int); }; template <class T> T* mk1(int x) { return new T(x); } template <class T> T* mk2(int x) { T* p = new T(x); return p; } M* a = mk1<M>(1); M* b = mk2<M>(2); M* c = new M(3);` | `M::M<int>`: `spec-entry:type` at the `T` of `new T` in `mk1<M>`, the same in `mk2<M>`, `written:type` at `M` of `new M`. Never an `operator` row, the return type, or the declarator of `p` |
| 30 | 29 plus `struct Tag {}; template <class U, class = typename U::nope> void* operator new(decltype(sizeof 0), U); void* operator new(decltype(sizeof 0), Tag); struct R2 { template <class U, class = typename U::nope> R2(U); R2(M*); }; template <class T> R2 mk3(int x) { return new (Tag{}) T(x); } R2 d = mk3<M>(4);` | `operator new<Tag>`: only the `new` operator row in `mk3<M>`. `M::M<int>`: only the type place in `mk3<M>`. `R2::R2<M*>`: only `tokenless:converting-ctor in=mk3<M>` |
| 31 | `template <class T> struct SP { using type = int; }; template <class T> struct SP<T*> { using type = long; }; template <class X, class Y> struct Pair { Pair(X, typename SP<Y*>::type); }; template <class U> using A = Pair<U, int>; A a(1, 2L);` | `partial:SP<int *>` carries `reason=deduction-guide` (strict), also after a PCH and after a module import |
| 32 | C++26 with reflection: `#include <meta>`, prefix, `static_assert(!std::meta::is_constructible_type(^^E, {^^S}));` | `E::E<S>` prints `place=unplaced reason=const-eval`; verifier passes |
| 33 | kiln_sema unit test: stamp a key under an entity frame, pop the frame, then (a) attach to a unit `Written` place, (b) propagate and attach, (c) stash, take and attach | each time: rejected, `PLACE_INCOMPLETE(Unplaced)`, no link. A keyless key-scope close restamps and the link is accepted |
| 34 | mutation: base cases 1, 3, 6, 12, 13 with `fault_no_boundary` set (`wp4790_no_boundary_fault_is_rejected`, next to the matrix test in kiln_parse/tests/written_refs.rs) | every case: at least one verifier diagnostic "rejected by sink", and the key has no `Written` place of a caller. The same cases without the hook pass |
| 35 | source census: `.link_attempt(` occurs once in kiln_sema/src outside tests | the sink is the only writer |

## A6. Decisions

- **D6.** Every noted attempt carries its note-time home to the sink; only a keyless key-scope close may rewrite it. A mismatch is not linked, flags the key (D2) and fails the verifier.
- **D7.** Check 3 (construct ranges) is removed; I2 is enforced by D6, in-home precision by per-construct rules and exact-place tests.
- **D8.** A defaulted comparison's attempts link per subobject to the `DefaultedCmpMember` rows of that index, from the analysis and the synthesized body alike; the body's hand-overs are drained by scope.
- **D9.** A new-expression's initialization links to its type place, its allocation to its operator place; `ExprType` holds type entries only, operand rows use `ExprRow`. Conditional-operator arm conversions link each direction's attempts to its source arm's conversion row (`ConvertingCtor`/`ConversionFunction`/`BuiltinConversion`), recording a `TokenLessRole::ConditionalArm` row (`conditional-arm[0]`/`[1]` at `?`) only when `-fkiln-written-ref-keys` is enabled and an attempt actually attaches to that arm (zero rows in keys-off mode or for attempt-free arms, and no `cond_arm_place` fallback in `[expr.cond]/6`).
- **D10.** D3 and D4 stay, each with a strict test of a shape that reaches it.

## A7. Declarations without a written type, lambda captures, and `decltype` scopes

A declaration with no written type specifier (`auto` / `decltype(auto)` local, global,
or static data member, condition declaration `if (auto c = ...)`, structured binding
`auto [p, q] = ...`, range-for or expansion-statement loop variable, or a declarator
with neither a written type nor a written declarator-id ref) has no written type
entry of its own. Picking the last reference parsed inside its initializer or range
expression (or peeling the initializer AST) is unsound: an unrelated decoy argument
such as `other` in `auto c = pick(r, other);` or `g`/`idx` in `auto c = g[idx];`
would receive the variable's own copy-constructor or completion attempts. Likewise,
linking a lambda capture or closure special-member check to the captured variable's
earlier `DeclType` entry attaches capture selections to the wrong construct.

- **D11 (`DeclInit`).** `TokenLessRole::DeclInit` (tag 29, `decl-init`,
  `cause = Decl(v)` or `None`) is emitted on demand when `-fkiln-written-ref-keys`
  is enabled and an initialization, deduction, or completion attempt occurs on a
  declaration lacking a written type place, located at the declarator-id (`[` for
  structured bindings; `:` for failed range-for or expansion-statement range
  protocol checks without a `RangeBegin` row). Successful range-for range
  completions attach to `RangeBegin`. Declarations with a written type (`M c = ...`)
  continue to link to their written type ref (`Written`/`Spec`/`SpecEntry`).
- **D12 (`LambdaCapture`).** `TokenLessRole::LambdaCapture` (tag 30,
  `lambda-capture`, indexed by 0-based capture ordinal `#i`, `cause = Decl(field)`)
  is emitted on demand per capture at the capture's written location (the capture
  identifier for explicit `[c]`, `[&c]`, `[c = expr]`, `[*this]`, or the
  capture-default `=`/`&` for implicit captures) when `-fkiln-written-ref-keys` is
  enabled and an attempt occurs during init-capture deduction/init, by-copy capture
  completion or copy-init, or closure special-member analysis/synthesis
  (`with_field_selection_place`, recovering capture location and ordinal from
  carried `Ast::closure_lambda`). `place_matches_owner` accepts a `LambdaCapture`
  row for any `Entity { entity, synth_class: Some(cls) }` owner when
  `first(parent_ctx(cause)) == first(cls)`.
- **D13 (`DecltypeScope`).** `TokenLessRole::DecltypeScope` (tag 31,
  `decltype-scope`, `cause = None`) is emitted on demand at the `decltype` or
  `template` keyword of a `decltype(e)::` / `template [: r :]<args>::` qualifier
  when completing the deduced qualifier type raises attempts (never an operand ref
  inside `e`).
- **D14 (Other declarator, call, range-for, expansion, `delete`, and error paths).**
  - Member declarators, deferred static members, explicit instantiations, friend
    declarations, and member variable templates link declarator-level attempts to
    their declarator-id `Written`/`SpecTarget` ref or declared type place (else
    `DeclInit` at the declarator-id), never to an arbitrary earlier ref.
  - `act_on_cxx_delete` collects and stashes attempts on the `CXXDeleteExpr` for
    its `delete` operator row; `act_on_call_built` pushes the callee's own row
    place around argument conversion and dependent calls; failed calls inside
    `requires`-expressions fall back to their pattern `SpecEntry` place; failed
    or ambiguous template-ids, NNS qualifiers, and address-of-overload (`&fn<T>`)
    deductions collect and attach directly to their own `Written`/`ExprRow` ref
    (using `with_collected_selection_place` so nested address-of-overload
    deduction is never stolen by an enclosing `DeclInit` collector).
  - All three new roles are omitted when keys are off or no attempts occur,
    preserving keys-off dumps and zero keys-off overhead. PCH `FORMAT_VERSION`
    moves to 280 and BMI `IMAGE_VERSION` moves to 188.

## A8. Elimination of `written_operand_place_since` and `convert_for_init` caller sweep

Scanning the last written ref parsed inside an arbitrary subexpression
(`written_operand_place_since`) is unsound as a selection place for any construct
whose operand can contain unrelated decoy references (`return pick(r, other);`,
`sizeof(ref(g()))`, `alignof(ref(g()))`, `typeid(ref(g()))`). Likewise, copy-init
and completion callers that push no selection place (`throw e;`, parameter default
arguments, placeholder `new auto(e)`, `catch (M e)`, GNU statement-expression
results `({ e; })`, coroutine return/promise hooks, and shared-template variadic
arguments) would either leave attempts unplaced or leak them to an enclosing
context.

- **D15 (`ReturnInit` and deletion of `written_operand_place_since`).**
  `Sema::written_operand_place_since` and `Sema::return_operand_place` are deleted.
  Declarator-ref and NNS callers (`note_declarator_ref`, `note_written_nns`,
  `note_written_nns_decl`) return their exact `WrittenRefId` / `QualLink::Entry`
  directly. `act_on_return` and `act_on_return_list` (as well as GNU
  `stmt_expr_result_value`) collect attempts directly and attach them to an emitted
  UDC row (`written_udc_token_less_place_since`) or an on-demand
  `TokenLessRole::ReturnInit` (tag 32, `return-init`) row at the `return` keyword
  (or result expression start for GNU statement expressions). `return new T(x);` and
  `return new auto(x);` keep D9 intact because the `new`-expression runs and attaches
  before `act_on_return` begins.
- **D16 (`TypeQuery`).** `act_on_trait_expr` (`sizeof(e)`, `alignof(e)`,
  `__alignof(e)`, `__datasizeof(e)`), expression-operand `act_on_typeid`
  (`typeid(e)`), and type-query / type-trait type forms lacking a written type ref
  (e.g. `decltype(...)`) collect attempts directly and attach them to an on-demand
  `TokenLessRole::TypeQuery` (tag 33, `type-query`) row at the operator or trait
  keyword, never scanning refs inside the operand expression.
- **D17 (`ThrowInit`, `NewInit`, and default arguments).**
  - `act_on_throw` (`build_throw`) collects completion, destructor, and copy-init
    attempts and attaches them to an emitted UDC row or an on-demand
    `TokenLessRole::ThrowInit` (tag 34, `throw-init`) row at `throw`.
  - `act_on_cxx_new` attaches deduction (`new_ctad_elem`, `deduce_new_auto`),
    completion (`check_allocated_type`), object-initialization (`new_initializer`),
    and array-element-destructor attempts to `ty_place` when a written type exists,
    else to an emitted UDC row or an on-demand `TokenLessRole::NewInit` (tag 35,
    `new-init`) row at the allocated type specifier (`tid.loc`).
  - Parameter `decl_type_place` is recorded in `parse_param_list` before parsing
    any default argument (and skipped for placeholder/`decltype` parameter types),
    and `act_on_param_default_init`, `act_on_param_default_arg`,
    `act_on_param_default_list`, and `attach_default_arg` collect and attach to an
    emitted UDC row, else `decl_type_place(param)` (which resolves `SpecEntry` in
    `DefaultFunctionArg` instantiations), else `DeclInit` at the parameter location.
- **D18 (Other audited `convert_for_init` / copy-init callers).**
  - `catch (M e)` (`parse_catch` and `subst::exception_decl`) pushes the handler's
    written type place (else `DeclInit`) around `act_on_exception_decl`
    (`require_complete` and `init_exception_var`).
  - Coroutine `coro_member_call` collects call attempts onto the synthesized call
    expression and `note_token_less_coro_member` drains them onto the hook's
    `TokenLess` row (`PromiseYieldValue`, `PromiseReturnValue`, etc.);
    `build_coroutine_stmts` collects return-object conversions onto their UDC row,
    `decl_type_place(f)`, or `ReturnInit` at `floc`. `check_call` avoids falling
    back to a callee parameter's `decl_type_place` when a local attempt collector
    is open.
  - Shared-template `check_variadic_args` (`templ/subst/shared.rs`) pushes the call
    expression's row place around the variadic class-copy check.
  - All four new roles (`ReturnInit`, `TypeQuery`, `ThrowInit`, `NewInit`) are
    emitted only when `-fkiln-written-ref-keys` is enabled and an attempt occurs
    (zero rows when keys are off). PCH `FORMAT_VERSION` moves to 281 and BMI
    `IMAGE_VERSION` moves to 189.
