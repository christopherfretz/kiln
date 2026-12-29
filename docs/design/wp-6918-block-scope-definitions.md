# Outcome digest: block-scope definitions that no stream holds (working design note)

Status: a design ruling written by READING the tree at a0eae0da8a9f (line numbers are of that tree).
Nothing was built or run: every behaviour below is PREDICTED from the named code. This note is not part
of any pull request; the unit that implements it measures each prediction and states what it measured.
It builds on the live-set ruling (R1-R4, U1, F6), which stands.

## Verdict

1. The 'embedded' idea is sound. The hole is that coverage is PREDICTED, not recorded: `holder()`
   (`outcome/local.rs:507`) guesses by tree shape which row writes an entity, and nothing checks the guess.
2. The guess fails in three shapes: the holder's stream does not write the entity (default arguments), the
   holder has no row, and the holder's row is not live while code generation emits the entity anyway.
3. The third shape is wider than default arguments: a `used` / `constructor` / `destructor` member of a local
   class in ANY function that is not live reads equal today (attack list 1-3, 6-9).
4. Ruling: keep embedding; enforce one invariant GLOBALLY in `rows.rs::unit`, from two sets recorded at single
   points (definitions written, embedded entities named) and one unit-wide scan (entities emitted when unused).
5. Step 1 alone closes the family by `unknown`, and gives the second repro a verdict, not an unknown.
   Predicted cost on ordinary code: no new unknown row; lambdas passed to templates stay comparable.

## 1. The invariant, and where it is enforced

**Terms.** An embedded entity is one with `embedded(ast, d)` true (`local.rs:520`); it has no row
(`rows.rs:283-286`). Its UNIT is the nearest type on its semantic-parent chain, itself included, for which
`Ordinals::get` (`local.rs:906`) answers `Some`: the closure, local class or local enumeration that gets an
ordinal. A stream DEFINES a unit when it wrote the unit's definition (`first_definition`, `local.rs:647`,
fresh). A stream NAMES a unit when a key it wrote mentions it.

**Invariant D (two halves).**

- D1, emission: if code generation can emit anything for an embedded entity, the unit of that entity is
  defined by a LIVE row that has a digest.
- D2, reference: if a live row with a digest names a unit that has a definition and does not define it, its
  references include a row that does define it.

D1 gives the unit claim (a non-live row is `NotCompared`, `compare.rs` `verdict`, so a definition held only by
a non-live row is held by nobody). D2 gives the row claim (design page 5.5, assertion 2: an equal row whose
references are all equal). Today D1 is assumed through `holder()` and D2 through `reach` (`stream.rs:338`),
which pushes `holder(d)` whether or not that row's stream writes `d`.

**Local or global.** Global. A per-row check (`check_definitions`, `local.rs:634`) can only say 'what this
stream numbered, it defined'. D1 fails where the row is not live or does not exist; D2 fails in a row other
than the one that defines. Neither is visible from one stream. The per-row check stays as it is (it costs
nothing and fails closed earlier); it is no longer what the soundness rests on.

**The principle that stops the family.** `holder()` may be used to ADD live rows, never as evidence that a
definition is covered. Coverage is read from what streams recorded. A wrong prediction then costs an
`unknown`, not a false equal; a new site needs no new call.

### What is recorded (three things, each at one point)

- **`defined`, per stream.** Already there: `Locals::defined` (`local.rs:29-37`), filled only by
  `first_definition`. New: it leaves the stream. A row's set goes to the unit loop with the row. A shared
  default-argument or default-member-initializer stream keeps its own set in `Shared`
  (`expr.rs:32`: add `defined: Box<[DeclId]>`), and every use (`default_use`, `expr.rs:485`, cache hit or miss,
  and `end_shared`, `expr.rs:543`) adds that set to a walker field `row_defined` that is NOT among the fields
  swapped into `Uses.outer`. A use written in place adds through `first_definition` as today.
  Static-storage block variables are added in `variable` (`local.rs:364`) under their own id.
- **`named`, per stream.** At the single key source. `Ordinals` (`local.rs:861`) gets
  `touched: RefCell<Vec<DeclId>>`; `Ordinals::get` pushes `ast.first(d)` whenever it answers `Some` (also
  `Some(Err)`). `Names::note` (`names.rs:91`), the one place that calls the encoder, drains `touched` after each
  encode and stores the list beside the cached key; `decl_key`, `type_key` and `args_key` (`names.rs:63-87`)
  append the stored list to `names.named_now` on every call, hit or miss. The walker drains `named_now` where a
  stream begins and ends (row, shared stream), into `row_named`, and `Shared` carries `named` as it carries
  `refs`. Nothing at a naming site: a site cannot name without a key, and cannot get a key without `Names`.
  Recorded also inside discarded statements (over-approximation, safe).
- **`forced`, per unit.** One scan over `ast.decls.ids()` in `Live::new` (`live.rs`), the universe code
  generation scans (`module.rs:5183`). An embedded entity is forced when EITHER (a) it is a function with a
  body, not dependent, for which `fn_emission` answers `Always(_)` or `Unknown(_)` (the test `is_root` applies,
  `live.rs:75-83`, minus the row precondition; `retained`, `kiln_abi/src/emission.rs:442`), OR (b) it is a class
  that passes code generation's own filter. For (b) the per-class filter of `local_inline_classes_by_owner`
  (`module.rs:5186-5204`) with `local_class_has_early_inline_member` (`:5135`) and `has_decl_forced_attr`
  (`:5120`), and the module-purview filter of `local_classes_by_owner` (`:5041`), move to `kiln_abi` emission as
  one function that both sides call. The union is deliberate: where the two predicates disagree, more roots
  cost a false different at most.

### Where the check runs (`rows.rs::unit`, lines 34-80)

1. Seed: for each forced entity `e`, `holder(e)` (if it has a row) is a ROOT. This extends R1.
2. In the loop, after a row `R` is written: for each `e` in `named(R) \ defined(R)`, `live.reach(holder(e))`.
   This replaces the per-site duty in `Walker::reach` for embedded entities (the site code may stay).
3. After the fixpoint, RECONCILE, in a pass of its own:
   - D2: for each live row `R` with a digest and each `e` in `named(R) \ defined(R)` with
     `ast.definition(e)` present: let `Def(e)` be the written rows with a digest whose `defined` holds `e`.
     Nonempty: add them to `R.refs`. Empty and `holder(e)` is a live row that is itself unknown: add that row
     to `R.refs`. Otherwise `R` becomes `Unknown(NotCovered(Fact("block-scope definition held by no row")))`.
   - D1: for each forced `e` with unit `u`: if `Ordinals::get(u)` is an error, or no live row with a digest
     has `u` in `defined` (and no live unknown row is `holder(u)`), add one LIVE unkeyed row with `decl = e` and
     state `Unknown(NotCovered(Fact("emitted block-scope definition held by no row")))`. `compare.rs` then
     gives the unit `Unknown` and the row names the entity.
4. A forced `constructor` / `destructor` function has no row: F6's `init_order` takes these from the forced
   scan, under the key of the member.

Only rows that are live are written, so every definer found in step 3 is live and compared; adding it to
`refs` after the fact changes no liveness.

### What still rests on a claim, and how it is measured

Claim E: code generation emits something for an embedded entity only (i) while emitting an entity whose live
row defines or names its unit, or (ii) when it is forced. Read for `module.rs` (`emit_member` 1097-1179,
`emit_local_inline_defs` 1252-1302, `emit_remaining_local_inline_defs` 1231, default arguments lowered only at
a use, static locals created on reference). It is not proved by reading; U1 of the live-set ruling measures it,
sharpened as in section 6: 'embedded in a live row' is tested against the recorded `defined` sets, never against
`holder()`.

## 2. Where a local entity's definition can sit

'Emits' is what code generation does for the entity's own code (closure call operator, member bodies). In
EVERY line a forced member is emitted always, wherever the class sits (`module.rs:1176`, `:1231`); that case
is the last line and is not repeated. 'Today' is predicted. `E(Local)` = `Ordinals::get` finds no ordinal
(`type_declarations`, `local.rs:943`, walks only a function's body and member initializers, a parameter's
default argument, a field's and a variable's initializer), so a row that names the type is `RefersToUnkeyable`.

| # | Site | Emits | Held today by | Under the ruling |
|---|------|-------|---------------|------------------|
| 1 | function body statements, incl. init-captures, structured bindings, conditions, statement expressions, compound literals, nested lambda bodies | on use of the function | the function's row | unchanged; D2 holds by `defined` |
| 2 | constructor member initializer list | on use | the constructor's row | unchanged |
| 3 | default argument, used by a live call (free, member, lambda parameter, instantiated) | at each use | the USER's row (shared stream); `holder` says the function | definers = users; namers get a user as reference (section 3) |
| 4 | default argument, no live use | never | no stream | nothing named, nothing emitted: nothing owed; forced: unit unknown (step 3: a row) |
| 5 | default argument of a block-scope function declaration (`local_decl`, `local.rs:264-339`, writes nothing for it) | at each use | the user's row; holder is a declared row or none | as 3 and 4 |
| 6 | default argument of a declared-only function | at each use | as 5 | as 3 and 4 |
| 7 | default template argument (`template<class T = decltype([]{})>`) | on use of the call operator | owner is the template parameter: `E(Local)` | stays unknown |
| 8 | default member initializer (class at namespace scope) | on use by a constructor or aggregate initialization | the member-initializer row and the users | unchanged; forced: that row becomes a root |
| 9 | default member initializer in a local class | on use | enclosing row (`local_field`, `local.rs:689`) | unchanged |
| 10 | initializer of a namespace-scope variable, static data member, variable template specialization | with the variable | the variable's row | unchanged |
| 11 | operand of `sizeof`, `alignof`, `typeid` (not evaluated), `noexcept(e)`, `decltype(e)` in a body | never | numbered, not written: row `NotCovered(unwritten block-scope definition)` | unchanged (per-row check kept) |
| 12 | requires-expression, concept-id in a body | never | only the answer is written; no ordinal | unchanged; a pattern has no row |
| 13 | function signature: return type, parameter type, `noexcept(...)`, trailing requires-clause | on use of the call operator (a caller can call it) | not walked: `E(Local)` | stays unknown |
| 14 | attribute arguments (`enable_if`, `diagnose_if`, `assume`, `aligned`), `annotate`, contract `pre` / `post` | `pre` / `post` when checked; others never | NOT READ in full (`attrs_where`, `local.rs:444`: annotations unknown) | generic: defined, or named and held, or unknown; see section 7 |
| 15 | bit-field width | never (constant) | class row defers the expression (`class.rs:237`); owner is not a walked scope: predicted `E(Local)`, class row unknown | unchanged |
| 16 | array bound, enumerator initializer (`class.rs:309`, not written), `static_assert`, alias (`using T = decltype([]{})`), base specifier, explicit template argument outside a body | never | no stream; `E(Local)` when named | nothing owed unless forced: then unit unknown |
| 17 | lambda as a template argument in a type inside a body (`S<[]{}> s;`) | on use | not an expression child of the body: predicted `E(Local)` | stays unknown |
| 18 | closure or local class as a TYPE argument (`sort(b, e, [](..){..})`, `h(lambda)`) | the specialization, on use | definition in the function's row; the specialization row names it | comparable: holder defines it (section 3) |
| 19 | immediate and constant-evaluated calls (`consteval`, constant initializers) in a body or initializer | never (value stored) | numbered where the expression is a child; defined if the stream writes the lambda, else row unknown | unchanged |
| 20 | body of a function that is itself not live (unused inline, `constexpr` used only at compile time, instantiated and not emitted) | never | the function's row, NOT LIVE | nothing owed unless forced: then the function is a root |
| 21 | ANY of the above holding a class with a forced member, or an unnamed local class with a member body (name reservation, `module.rs:1252-1302`, `:5135`) | ALWAYS | whatever the line says; never checked for liveness | D1: holder is a root; not defined by a live row: unit unknown |

## 3. The reference side: who defines it

A key is enough when the row that names the unit is tied to a row that WROTE the unit's definition. In
terms of 'who defines it':

- **R defines it itself** (`e` in `defined(R)`): nothing more.
- **Some written row defines it** (`Def(e)` nonempty): those rows join `R.refs`. They are live. The key
  plus an equal definer is the whole entity.
- **Nobody defines it, and it has a definition**: `R` is unknown (or keeps its digest with a reference to its
  unknown holder row, when that is why nobody does).
- **It has no definition** (`struct L;` in a body, used as `S<L*>`): the key is the whole entity.
- **It has no key** (`E(Local)`): `RefersToUnkeyable`, as today.

The second repro (`h([a = 1] { return a; })` in a default argument of `g`, used in `f`): the closure's
definition is written by the shared stream that `f`'s row embeds, so `Def(closure) = {f}` and row
`h<closure>` gets `f` as a reference. A: `a = 1`, B: `a = 1L`: `f` differs, `h<closure>` is equal with a
differing reference, unit different. No unknown. The cause today: `reach` adds `holder(closure) = g`, and `g`'s
row ignores default arguments by design (`parameter`, `local.rs:342`), so 'all references equal' held falsely.

`std::sort(v.begin(), v.end(), [](int a, int b) { return a < b; })` in `f`: every specialization row
that names the closure finds `Def(closure) = {f}`; `f` is live (it is why those rows are live). No unknown,
and no new reference in practice (`reach` adds `f` today).

A key-only naming site (R4's pinned list) that names an embedded unit now reaches the holder (step 2 of the
check). For entities with rows R4 is unchanged.

## 4. Rows of their own, or embedded

| | Embedded + recorded coverage (this ruling) | A row per closure / local class |
|---|---|---|
| False-equal risk | one global check; residue is claim E, measured | none from holders; NEW risk at every use of an enclosing function's variable, constant or type from the closure's row (today a local index in one stream, `decl_ref` `local.rs:94-173` refuses across functions) |
| False different under reordering | inserting a local type shifts later ordinals: the owner differs (it changed anyway), rows naming later types pair wrongly | the same: the key is (owner, slot, ordinal) either way |
| Line shift | none | none |
| Attribution | a change in a lambda body is reported at the enclosing function | at the closure; finer |
| Rework | two sets through `Shared`, one scan, one pass in `unit` | keys for block-scope variables, captures across rows, a row kind per unit, liveness from code generation's lazy closure emission |

Recommendation: stay embedded. A row per closure buys finer attribution and pays with the largest rework and a
new cross-row surface, and does not improve stability, because the ordinal is the key in both designs.

Hybrid, with this dividing line: a unit is embedded when the end of its owner chain is an entity whose row's
stream writes the tree the unit sits in: a function (body, member initializers), a variable (initializer), a
field (default member initializer, the member-initializer row). The one owner that is keyed but has no such
row is the parameter: (function, slot). Step 3 gives THAT a row, for the default argument, not for the
closure. Every other owner (namespace, class, alias, template parameter, signature) has no key and stays unknown.

## 5. Attack list

All PREDICTED; nothing was run. 'used-k(N)' abbreviates
`struct L { __attribute__((used)) static int k() { return N; } };`. Pairs are A with N = 1, B with N = 2,
unless said. Derivation common to 1-9: `row_kind` gives the member no row (`rows.rs:283`); `is_root`
(`live.rs:75`) sees only rows; `verdict` (`compare.rs`) skips non-live pairs; code generation emits the member
from `emit_local_inline_defs` (`module.rs:1252`) by `emit_member` (`:1176`) or the end-of-unit drain (`:1231`).

Predicted equal today, IR differs:

1. `inline void f() { used-k(N) }`. `f` is `OnUse`, its row not live. Ruling: `f` is a root; different.
2. `constexpr int c() { used-k(N) return 0; } static_assert(c() == 0);`. As 1. With
   `__attribute__((constructor)) static void k() { g = N; }` also an entry of the start-up list (F6).
3. `template<class T> constexpr int t() { used-k(N) return 0; } static_assert(t<int>() == 0);`. The instantiated
   class is drained at the end of the unit (`module.rs:5206-5213`); `t<int>` is not live. Ruling: root.
4. `void g(int x = [] { used-k(N) return L::k(); }()) {}` (the reported repro). `g` is live and does not
   write the argument (`local.rs:342`). Ruling: no definer: unit unknown (step 3: different).
5. The same default argument on a declared-only `void g(int x = ...);`, never called. `holder` ends at a
   declared row or `None` (`local.rs:507-516`). Ruling: unit unknown.
6. `struct S { int m = [] { used-k(N) return 0; }(); };`, no constructor of `S` used. The member-initializer
   row is no root (`live.rs:101`). Ruling: that row is a root; different.
7. `static_assert([] { used-k(N) return true; }());` at namespace scope. Owner is the namespace
   (`kiln_ast/src/lambda.rs:257`); no holder. Ruling: unit unknown.
8. `using T = decltype([] { used-k(N) });`. Owner is the alias; no stream. Ruling: unit unknown.
9. `enum E { a = [] { used-k(N) return 1; }() };` and `struct B { int b : [] { used-k(N) return 3; }(); };`.
   The enumerator initializer is not written (`class.rs:309`). Ruling: unit unknown.
10. `inline void f() { struct L1 { void m() { used-k(N) } }; }`. The inner class is found by itself
    (`module.rs:5191`: its context is a function). Ruling: holder chain ends at `f`; root; different.
11. `export module m; inline void f() { struct L { int k() { return N; } }; }` (no imports). Module purview
    emits local class members strongly (`module.rs:5041`); `unit_unknown` (`rows.rs`) answers only for imports
    or several units. Uncertain. Ruling: the module filter is part of `forced`.
12. A: `inline void u() { struct { int m() { return 1; } } a; (void)a; } int f() { struct { int m() { return 2; } } b; return b.m(); }`
    B: without `u`. If the reserved names (`reserve_internal_inline_name`, `module.rs:1620-1645`) are counted
    per unit, the symbol of `f`'s member changes while `f`'s row is equal. Uncertain (the counter was not traced).
    Ruling: the unnamed class passes the shared filter, `u` is a root in A and absent in B: different.

Predicted: a ROW reads equal with all references equal while its IR differs (unit different through the user):

13. `template<class T> auto h(T t) { return sizeof(t); } void g(int x = h([a = 1] { return a; })) {} int f() { g(); return 0; }`,
    B: `a = 1L` (the reported second face). Row `h<closure>`; `reach` (`stream.rs:338`) adds `g`. Ruling: adds `f`.
14. The same with `int f() { int k(int x = h([a = 1] { return a; })); return k(); }`. Holder is `k`'s declared
    row (`decl.rs` `declared_function` writes only that a default exists). Ruling: adds `f`.
15. `template<class T> struct V { virtual ~V() {} T t; }; template<class T> V<T>* mk(T t) { return new V<T>{t}; }`
    `void g(void* x = mk([a = 1] { return a; })) {} void f() { g(); }`, B: `a = 1L`. Rows `mk<closure>` and class
    `V<closure>` (allocation size, layout) name the closure; holder `g` equal. Ruling: both get `f`.
16. `struct S { void m(int x = h([a = 1] { return a; })); }; void S::m(int) {} void f(S& s) { s.m(); }`.
    As 13 with a member function. Ruling: adds `f`.

The ruling must handle these (predicted correct today or failing closed; they must stay so):

17. `void f(std::vector<int>& v) { std::sort(v.begin(), v.end(), [](int a, int b) { return a < b; }); }`,
    B: `a > b`. `f` different, the specialization rows equal with `f` as reference. No unknown.
18. `inline auto mk() { return [](int x) { return x + 1; }; } int f() { return mk()(1); }`, B: `x + 2`.
    `f` names the call operator; holder `mk` defines it. Different through `mk`.
19. `inline auto mk() { return [n = 1] { return n; }; } int f() { return sizeof(mk()); }`, B: `n = 1L`.
    A key-only naming site: step 2 of the check must reach `mk`, or `f` is unknown. Never equal.
20. `auto cmp = [](int a, int b) { return a < b; }; bool r = pick(cmp);`. Holder is the variable's row; defines.
21. `int f() { return sizeof([] { used-k(N) return 0; }()); }`. `f` live; closure numbered, not defined: row
    unknown by the per-row check; forced: holder is the unknown live row. Unit unknown.
22. `void f() { if (false) { used-k(N) } }`. Written either way (`stmt.rs:95-110`); `f` live. Different.
23. `void f() { struct L; S<L*> s; }`. `L` has no definition: no definer is owed; must not become unknown.
24. `constexpr const int* q() { static constexpr int n = 1; return &n; } const int* r = q();`. The stored
    pointer names a variable of another function: unknown (`decl_ref`, `local.rs:94-173`). Must stay closed.
25. `void g(int v = [] { return 1; }(), int line = __builtin_LINE());` with two callers. A default written
    in place is defined by each using row: `Def` is a set, not one row.
26. A generic lambda passed to two templates: all call-operator specializations are in the closure's stream
    (`local.rs:556-621`); both specialization rows find the function as definer.

## 6. Text changes and steps

### Design page (`docs/design/wp-6891-outcome-digest.md`)

- **1.4 Live rows.** Add to the roots: 'the row that `holder` gives for every embedded entity that is
  emitted when unused (the emission query's answer for the function, or code generation's own early-emission
  filter for its class; one shared function).' Add: 'An embedded entity is covered by a row only if that row's
  stream recorded its definition; which row was expected to write it is never evidence.'
- **5.3, line 680** ('default arguments ... the row of the caller'). Add: 'A closure or local class in a default
  argument is defined by the rows that use the argument. With no live use it is defined by no row; if
  something of it is emitted, the unit is unknown.'
- **5.5.** Assertion 5 of the live-set ruling, sharpened: 'every function and variable code generation created
  that is embedded has its unit in the recorded `defined` set of a live row with a digest, or the unit verdict is
  unknown.' Add assertion 6: 'for every equal row whose references are all equal, every embedded unit its keys
  mention is defined by that row or by one of its references.'
- **6.4, second paragraph.** Replace 'no row can be falsely equal, because an ordinal names a type only
  together with the owner's stream, which is compared too' by: 'An ordinal names a type only together with a
  stream that wrote its definition. That stream is recorded, not assumed: a row that names a block-scope type
  refers to a row whose stream wrote the definition, and is unknown when no row did. The stream is the owner's
  for a body or an initializer, and a user's for a default argument.'
- **6.4, third paragraph.** After the list of owners: 'An owner with no key (a namespace, a class, an alias, a
  template parameter, a signature) gives no key; a row that names such a type is unknown.'
- **7.3 Unevaluated operands.** Add: 'A class in an unevaluated operand can still have a member that is emitted
  when unused. Then the row that holds the operand is a root, and it is unknown unless it wrote the class.'
- **11 (not read, open measurements).** Add claim E of section 1 as an open measurement.

### Spec (`spec/sema.md` §9a)

- Replace 'A reference to a type from another row leaves this check to the defining row.' by: 'A row that names
  a block-scope type it does not define refers to a row whose stream wrote that definition. If the type has a
  definition and no written row holds it, the row is `NotCovered(block-scope definition held by no row)`.'
- After the sentence on shared default arguments: 'The types such a stream defines count as defined by every
  row that uses it.'
- New paragraph: 'A member of a block-scope class that is emitted when unused makes the row expected to hold the
  class live. If no live row with a digest wrote the class, the unit has one live unkeyed row for the member,
  `NotCovered(emitted block-scope definition held by no row)`.'
- First paragraph, 'one in a default argument to the function': add 'for its key; its definition is in the
  streams that use the argument'.
- Measured-examples table: add rows only for programs the implementer ran.

### Steps

**Step 1: record and reconcile (closes the false equals).** Everything of section 1: `defined` and `named`
through `Shared`, `touched` in `Ordinals`, the forced scan with the shared filter, the three steps in
`unit`, the forced functions in F6's list. No new row kind, no change to any stream's bytes.

- Done when: (a) pairs 1-3, 6 and 10 read different; (b) 4, 5, 7, 8 and 9 read unit unknown with the row
  naming the member; (c) in 13-16 the named row lists the using function among its references and the unit is
  different; (d) 17-20, 23 and 26 give the verdicts stated, and 17 has no unknown row; (e) a test fails if
  the encoder is called from anywhere but `names.rs`; (f) the written-reference tables are re-taken only if
  their bytes changed, and the change is named.
- Tests: each pair above as a two-program test with the expected verdict and, for (c), the reference list;
  one test that a default argument used from two rows gives both as definers; one that a shared stream hit from
  the cache still adds to the second row's `defined`.
- Cost in unknowns, predicted: none on rows of ordinary code. A lambda or local class in a body, an
  initializer or a default member initializer is defined by its holder, and a default-argument closure that a
  specialization names is defined by the user that caused the specialization. New unknowns arise only for (i) a
  forced member with no live definer (pairs 4, 5, 7-9) and (ii) a named unit that nobody defines, which today is
  a false equal or `E(Local)` already. The implementer reports the count of both new reasons over the test
  corpus's digest runs; a count above zero outside the new tests is examined before the step is submitted.
- Other cost: more live rows (holders of forced entities, of unnamed local classes with member bodies, and
  holders reached from key-only sites). That is a false different at worst.

**Step 2: measure claim E.** The sharpened assertion 5 and assertion 6 in the differential test, in or
right after the unit that builds U1. Mutation pairs for the table of section 2: one per line, each moving a
`used` member and a plain lambda into the site.

- Done when: the run reports, per pair, emitted embedded entities against `defined` of live rows, with no
  violation; every violation found is a finding against step 1, fixed there.

**Step 3, only if step 1's count asks for it: a row for the default argument.** `RowKind` for (function,
slot), key from the function's key and the slot, stream = the shared stream as written today. Live when a live
row uses the argument or when it holds a forced entity. Users keep embedding the digest. An argument that is
rebuilt at each use has no such row.

- Done when: pairs 4 and 5 read different; no stream of a user changed; the row appears only for parameters
  that have a default argument holding a local type.

### Where this touches the previous ruling

R1: one more class of roots. R2: `holder()` seeds liveness and proves nothing. R4: a key-only site reaches the
holder of an embedded unit. U1: assertion 5 reads the recorded sets. F6: forced embedded functions enter
`init_order`. Nothing else of it changes.

## 7. Not checked

- Nothing was built or run. Every 'today' above is a reading of the named code.
- Not read: `outcome/masks.rs`, `tables.rs`, `written.rs`, `place.rs`, `trace.rs`, `bytes.rs`, most of
  `stmt.rs` (only declaration statements and `if`), `class.rs` beyond `record`, `member_field`,
  `member_function` and `enumeration_row`; code generation's `func.rs`, lambda lowering, `vtable.rs`,
  `global_init.rs` beyond the attribute test; design page sections 0, 2-4, 8-12; spec §8c and §8d.
- Whether `fn_emission` answers `Always(Retained)` for a `used` member of a local class was read from
  `emission.rs:236-349` and not traced through `elsewhere_reason`. The union with code generation's filter is
  there so that the answer does not matter.
- Whether a closure's own call operator can carry `used`, and what code generation then does (its scan
  skips closures, `module.rs:5193`).
- Named module units without imports (pair 11), and whether the emission query knows the module rule.
- The reserved-name counter of unnamed local classes (pair 12).
- A `used` static local, and a static local named by a key (a template argument `&n`): whether the encoder
  passes `Ordinals::get` for it. If not, `named` misses it and the block-variable refusal is what holds.
- How contract `pre` / `post`, `assume` and attribute arguments are written, and which owner their closures get
  (section 2, line 14). The check is generic, but no pair for them is predicted.
- Whether `local_class` writes every nested class and member body (D1 treats the unit as covering them).
- Whether a closure record appears in a namespace's or class's member list, so that `emit_inline_member_defs`
  (`module.rs:1567`) could emit something of it early.
- The encoder's memo across key requests: `touched` assumes one `IdentityCx` per request
  (`bmi_ast/inst/identity/unit.rs:52-70`), so a replayed span cannot hide a type from the request that owns it.
