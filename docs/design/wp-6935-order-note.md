# Design review: the emission-order component of the outcome digest (the sequence guard)

Read on `origin/ext/wp-6935`: first at 1c8059a110ce (the base cure), then, as the branch moved, **ruled on
9e9fff5ad48cde62286e5697eee2d27cdb7ed9f7** (the pushed guard), with the text of draft PR #2110 at that head. When the
note was finished the tip was 5926402c5ec5 (one commit more; of it only the diff of `order.rs`, the spec sentence and
the new pairs' `expect` files were read: section 5). Nothing was built or run. **Every statement about the code is
PREDICTED (read, not run) unless it is marked MEASURED**: a program that was run by someone else. The consumer is called "a tooling client".

## The ruling in five lines
1. **The emission order is held; the claim as a whole is not yet true.** `order.sequence` has an entry for every
   input of code generation's schedule that comes from the tree (the member lists and all eight tables it reads), so
   with equal rows the emission order is the same, and with it inferred `nounwind`, call or invoke, the start-up
   lists and the used lists. Two position questions are in neither rows nor sequence: **which redeclaration the first
   emitted use names** (visibility, code model, `target_version`), and **orders by `DeclId` over entities the front
   end made itself** (creation order, which lookup changes, not source order).
2. **Events stay as pushed, with two entries tightened** (a variable instantiated at a reference that is emitted on
   use; early names): both make an ordinary split of a block differ although no code can change.
3. **Top-level blocks need no marks beyond the pushed event counts.** A function emitted on use is emitted only after
   the whole walk; a split changes code only through what is handed over before an open block and through class
   completeness. Both are in the sequence.
4. **A differing sequence reads unknown, always, for now.** The model (`order.effects`) leaves the verdict and stays
   in the harness as an alarm; it is neither widened nor narrowed to first-use order (that would be wrong, program
   P3). End state: the walk as one shared plan that code generation executes and the walker digests; the queue stays
   in code generation. `init_order` keeps its own digest and is equal by the guard when the sequences are equal.
5. **The next family member is found by logs from code generation, not by more pairs**: its emission order, its
   completeness questions, the redeclaration it took, its `DeclId` sorts over made entities, each checked on single
   units over the corpus; plus three generators and a pinned list of the tables code generation reads.

## 1. How code generation schedules (what the ruling rests on)
All in `crates/kiln_codegen/src`, at 9e9fff5ad48c (these files are unchanged from 1c8059a110ce).
- **The walk** (`module.rs` `run_tu`, `emit_members`): the members of the unit in order; a namespace, linkage
  specification or export block is ONE top-level declaration. Before its first member, `emit_parse_time_defs` emits
  what the front end handed over while the block (with its nested blocks) was open: explicit instantiation
  definitions (`listed_explicit_class`, `listed_explicit_fn`, `explicit_member_insts_after`) and variables
  instantiated at a reference (`ref_var_insts`).
- **After the walk**, in this order: C tentative definitions, left-over `ref_var_insts`, `late_explicit_insts`,
  key-function vtables (sorted by the `DeclId` of the key function's definition, explicit vtables merged by their
  anchor), `end_of_tu_defs`, local inline classes not yet visited (sorted by `DeclId`), then `emit_deferred`.
- **On-use definitions** (discardable and not retained) are never emitted during the walk. The walk puts them into
  `deferred` (a map) or `to_emit` (a queue); a first reference moves them to the queue; only `emit_deferred` drains
  it, depth first, and every call of it is after the walk (`module.rs` 696, 699, its recursion; `multiversion.rs`
  429). A definition the walk reaches enters the queue at the LATER of its definition being walked and its first
  emitted reference (`defer_global_fn`, `get_fn`); a member defined in its class and an instantiation not held for
  the end of the unit at its first emitted reference (`inline_def`); one held for the end at its hand-over.
- **What reads the order**: `func.rs` `no_throw_calls` (a definition is `nounwind` when every callee is known not to
  throw NOW) and `eh.rs` `emit_call_op` (call or invoke, by the same state): order changes attributes and, inside a
  scope with cleanups, bodies. `global_init.rs`: `gi.ordered` slots and `gi.ctors` entries in emission order.
- **Class completeness** is that of the END of the top-level declaration being walked (`walk_epoch`,
  `class_incomplete_now`); after the walk every class is complete. It decides a `void ()` placeholder for a function
  type (`get_fn`, `thunk_fn`) and `align` / `dereferenceable` of references and `this` (`ref_attrs`, `this_layout`).

**"Is a function emitted on use ever emitted before the end of the unit?"** No, with one path: `get_fn` emits at once
a definition read with an imported body (`read_with_imported_body`, `module.rs` 3545); a unit that imports reads
unknown as a whole (design page 6.3). Emitted during the walk although inline, and not "on use": a `used`,
`constructor` or `destructor` function, an inline destructor that is its class's key function (`class.rs`
`emit_global_structor`), an explicit instantiation definition, a variable's initializer function. That a function emitted on use is
never emitted before the end of the unit holds (1,312 generated pairs: MEASURED).

## 2. The position questions: the PR's list, judged
| Question (PR's row) | Held on the pushed head by | Judgment |
|---|---|---|
| place of a declaration, of a class member | an event (kind, declaration or definition, key) | complete |
| explicit instantiation emitted before the open block | event or `Directive` entry + count of events before the top-level declaration | complete; the count stands for begin and end marks |
| variable instantiated at a reference | `AtReference` entry + count, live ones | sound; too strict for one emitted on use (section 4) |
| explicit instantiation of what is defined later | `Late` entry | complete (a pattern's place needs no event) |
| end-of-unit instantiations | `at_end`, live or held in a function | complete |
| class complete where a use is emitted | pairs (row with a walk epoch, class completed later), two levels | no counterexample found; not proven (3 C) |
| early name of an internal `constexpr` instantiation | `Name` entry | numbering only; leaves the sequence (section 4) |
| which declaration emits a vtable | events of key functions | complete: vtables are emitted after the walk |
| order of local inline classes | "the row around them, and the events" | **not held** for classes in instantiations (3 B) |
| inferred `const` / `pure` | rows | not a position question as read: a cache of a tree query |

**Missing rows** (the list is not complete):
- **M1. The redeclaration a use names.** `get_fn` (`module.rs` about 3528): a declaration created by a use of `d`
  takes `decl_visibility(d, false)` when `d` is not the first declaration, else the first's; `get_gvar` (about 4123)
  likewise; `code_model_of(d)`, `target_version_so_far(d)`, in C `decl_sig_at(first, d)`. The row writes
  `visibility.visibility(latest)` and ONE flat attribute list over the chain (`decl.rs` `declared_function`,
  `local.rs` `attrs_of`). Held by nothing.
- **M2. The effects** (call or invoke, inferred `nounwind`, `llvm.global_ctors` / `gi.ordered`, `llvm.used`) are no
  inputs; the list should name them as following from the order, by the induction of section 3. **Not judged**:
  `cov_defer_insts` (coverage) and `di.top_cut` (debug information), which read top-level ends.
- **M3. Orders by `DeclId`.** Every iteration of a hashed container in code generation is sorted by `DeclId` first
  (`alias.rs` 264, 409; `module.rs` 1242, 3800; `vtable.rs` 427 to 445; none follows hash order or a name). For
  written declarations that is the event order. For an entity the front end made (an instantiation, an implicitly
  declared member) it is the moment of creation.
- **M4. Numbering** (`.str.N`, `__cxx_global_var_init.N`, `$_N` from `reserve_internal_inline_name`,
  `defer_global_fn`, `reserve_eager_function_name`): ignored by the IR comparison (`xtask/outcome-diff/src/ir.rs`
  `base`); the design page should say that numbers in internal names are outside the claim.

**The tables.** A grep of `ast.templates.*` and `ast.decls.*` in `crates/kiln_codegen/src` finds eight schedule
tables: `ref_var_insts`, `is_late_explicit_inst`, `late_explicit_insts`, `explicit_member_insts_after`,
`end_of_tu_defs`, `top_level_ends`, `completed_records`, `fn_def_insts`. `sequence.rs` reads each: the ground for
line 1 of the ruling, and a list a test can pin (T5).

## 3. Is the guard sound?
**The argument for the order.** Emission is a sequence of steps, chosen by the walk (tree-driven) or by the queue,
which is filled by the walk and by first references made while a body is emitted. By induction: with equal sequences
the walk gives the same step; with equal rows the same body makes the same references in the same order against the
same state (declared set, `nounwind` map, queue); so the next step is the same. Assumptions: (A1) code generation
reads only the tree (design page 5.3, not proved); (A2) a body's code is a function of its row, the state and the
completeness answers; (A3) no step follows hash order. A3 holds as read. A2 fails at M1 (a body's code also follows
which redeclaration it names), and one step of the walk has an order that is not in the sequence (M3). Hence:

**A. The redeclaration a use names (M1): false equal, PREDICTED.** Both units have the events `f`, `g`, `f` and equal
rows; P1a declares `f` hidden, P1b with default visibility (the use names the first declaration):

```cpp
// P1a                                            // P1b
__attribute__((visibility("hidden"))) void f();   void f();
void g() { f(); }                                 void g() { f(); }
void f();                                         __attribute__((visibility("hidden"))) void f();
```

The same with a variable: `extern int x; int g() { return x; } extern __attribute__((visibility("hidden"))) int x;`
against the attribute on the first declaration. Uncertain, to be measured (P2): a using-declaration, which has no
event, may fix which declaration a later use names: `namespace n { extern int x; } using n::x; namespace n { extern
__attribute__((visibility("hidden"))) int x; } int g() { return x; }` against the using-declaration after the second
block. Cure, in rows: the row writes the facts of EVERY chain member in chain order (the earlier ruling on symbol
facts already asks for `Lv { vis, explicit }` per declaration; add the code model and `target_version`), and a
reference writes the facts of the declaration it names when the members do not agree. Until then: U2.

**B. Orders by `DeclId` over made entities (M3): PREDICTED, low confidence.** `emit_remaining_local_inline_defs`
emits the retained members (`used`, `constructor`, `destructor`) of local classes of instantiated functions in
`DeclId` order. For an instantiation made at once (a `constexpr` function needed in a constant expression; it is not
in `end_of_tu_defs`) that is the order of the constant expressions that asked, which an eventless declaration sets:

```cpp
// P5a; P5b: the two static_assert lines swapped. PREDICTED: llvm.global_ctors lists the two m in the other order.
template<class T> constexpr int a(T) { struct L { __attribute__((constructor)) static void m() {} }; return 1; }
template<class T> constexpr int b(T) { struct L { __attribute__((constructor)) static void m() {} }; return 2; }
static_assert(a(0) == 1);
static_assert(b(0) == 2);
```

The same holds for the two sorts in `alias.rs` when what they sort is an instantiation. Cure: where a live entity
that such a sort orders is made by instantiation or implicitly declared, the sequence is unknown (U3).

**C. Completeness: no counterexample found.** The pushed pairs take as emitters the function and variable rows with a
walk epoch and aliases, and as classes those named by the emitter or by a row it names. The askers I found fit: the
emitter's own signature and `this`; those of every function it declares by a reference (a default argument is in the
caller's row, a member initializer is followed further); an extern variable's type; an indirect call's type. Vtables
and thunks come after the walk, or with an eager virtual member as emitter. A model of who asks: T1b is its check.

**D. The measured shapes** (the input's two block programs, the class by value, the instantiated class completed
after the split, the unused function that sets the end-of-unit order) each have their entry and their pair (MEASURED
on the pushed head: 51 user kinds in every order, 73 split cases, no equal with other IR). **Real code, not a hole
(S6):** a split changes IR whenever a function emitted at its definition takes a reference to a class that is
completed later in the same block:

```cpp
// P4a; P4b: "} namespace n {" between a and b. PREDICTED: a's parameter is `align 8 dereferenceable(16)` in P4a
// and `align 1` in P4b. The pushed head writes the pair (a, V<int>) on one side only: the sequences differ.
template<class T> struct V { T* p; long n; long size() { return n; } };
namespace n {
void a(V<int>& v) {}
long b(V<int>& v) { return v.size(); }
}
```

## 4. What an event is, and why the eventless kinds are safe
**Events (as pushed, kept):** each declaration of a function, variable, class or enumeration that the walk meets, at
namespace scope or as a member of a class that is walked, in walk order: tag declaration or definition, kind, key (a
keyless one leaves its kind only). A redeclaration is an event of its own. Beside the events: `Directive`,
`AtReference`, `Late` entries with the count of events before the open top-level declaration; `at_end`; the pairs.

**Two entries to tighten** (under ruling 4 an entry that differs without need is an unknown on the client's edit):
- `AtReference`: the count is written only for a variable the emission query answers `Always` for (a retained one).
  One emitted on use is only put into `deferred` at its hand-over, and no emitted reference can come before that (the
  first reference is its anchor): its queue place is its first emitted reference wherever it was handed over. The
  pair `sequence-split-static-member` (expected equal, IR equal: MEASURED) must read equal by equal sequences.
- `Name`: leaves the sequence. It decides `$_N` numbers of internal names, which are outside the claim (M4).

**Eventless, and why no false equal follows:**
- **The blocks themselves** (namespace, linkage specification, export): a block is a scope that is walked. What a
  split changes is the count of the hand-over entries and the epochs of the pairs. This lets a wrap read equal.
- **Templates, partial specializations, members of patterns**: code generation does nothing at a pattern. What its
  place decides (instantiated now or at the end; a directive before the definition) is in `at_end`, `Late` and the
  `Directive` entries. Explicit specializations and explicit instantiation definitions ARE events or entries; an
  explicit instantiation declaration changes the emission answer, which the row writes.
- **Using-declarations, using-directives, namespace aliases, typedefs**: nothing is emitted; what lookup found is in
  the rows as keys. What a key does not say is WHICH declaration of the chain was found: M1, P2.
- **`static_assert`, deduction guides, concepts; implicit declarations and instantiations**: nothing is emitted at
  their place. What they instantiate shows in `at_end` or at its first emitted reference, what they complete in the
  pairs, the order in which they create in B.
- **Friend declarations**: a friend defined in a class is emitted on use, or (`used`) with its class, an event.
  **`#pragma` items, file-scope assembly**: unit items, ordered in `unit`; a pragma's effect on a declaration is in
  its row (a region pragma on one redeclaration only: M1). **Block-scope declarations**: in the row around them.

## 5. Top-level blocks, and the real pair
**(a) How a block is emitted.** `order.rs` has no notion of a block: it reads keys, references, `Place`, the `DeclId`
of a definition and `end_of_tu_defs`. Code generation emits a block's hand-overs first, then its members in order,
and the on-use functions they need after the whole walk. For a block of inline functions a split changes no step and
no queue place: no function's IR can change (PREDICTED; MEASURED on 1,312 and 672 pairs). A split changes IR in two
ways only: it moves a hand-over, or it ends a top-level declaration before a class is complete (both MEASURED; P4).

**(b) The marks.** None beyond what is pushed: the count written with each hand-over entry is equal on both sides
exactly when the block boundaries before the hand-over agree, and the pairs carry the epochs. Marks on every block
would make every wrap differ and buy nothing. Cost for the client's wraps after the tightening: a split reads unknown
only when it cuts a block before an explicit instantiation definition or a retained variable instantiated at a
reference, or opens a window between an eagerly emitted user and the completion of a class it names: real differences.

**(c) The harness rule** ("equal sequences and the model sure on both sides: the model must answer equal, else a
pinned alarm; unit equal with other IR fails") is the right check of the MODEL. It tests the guard only on pairs
someone wrote. Missing: generated pairs that keep rows and sequence equal (T2 to T4) and the single-unit logs (T1).

**The real pair** (three staying inline functions wrapped in place, one overload set separated, a block-scope
using-directive respelled; IR identical: MEASURED). The one input of the old model that such an edit can change
without reordering a declaration is its `rank`, the `DeclId` of the definition: for a definition the front end made
(an implicitly declared member; an instantiation made at once, as for a `constexpr` helper) that is the moment of
creation, and separating an overload set or respelling a using-directive changes which candidates are formed when.
PREDICTED cause: two such functions changed places in a chain record. The commit after the head I ruled on says the
same for implicit members and gives them no place in the model (its reduced pairs expect `unit equal`); instantiated
definitions keep their `DeclId` rank, so the family is not closed in the model (S8). In the GUARD made entities have
no event: the sequence is equal for this pair unless a retained hand-over stands behind the wrap; under ruling 4 the
model is then not asked, and the pair reads equal. Code generation's own `DeclId` sorts are the same family: 3 B.

## 6. When the sequence differs
**Now: unknown, always** ("order of declarations changed"): `order()` in `compare.rs` returns the unknown instead of
asking `effects`. Reasons:
- The model is right only where its gate (`is_followed`) is right, and the gate is a list of the ways code generation
  comes to a function: the body emitter itself; 26 of 42 user kinds were missing at the base (MEASURED). The pushed
  gate refuses every variable, class, member initializer or declared row that names a counting function, so on real
  units it answers unknown anyway; it keeps "equal" only for small units of plain functions.
- The client adds, deletes and reorders no declaration; with the tightening its pairs have equal sequences. The
  price is paid by reorder pairs of the test tree (S4 counts them). And the PR's "Open" list (definition order
  against first use, explicit instantiations `Unsure`, the model's killing tests) leaves the critical path.

**The model stays an alarm in the harness, as pushed** (`model_objects`, `MODEL_ALARMS`), not widened. It is also
not narrowed to first-use order: the queue takes the LATER of definition and first use.
```cpp
// P3a                                   // P3b: the last two definitions swapped
inline int h(); inline int f();
int a() { return f() + h(); }
inline int f() { return h(); }           // P3a: queue f, h: f is emitted before h and is not nounwind
inline int h() { return 1; }             // P3b: queue h, f: f is nounwind
```

First uses are equal, the IR differs (PREDICTED); the pushed model reads different here, correctly. Its false alarm
on `sequence-inline-definitions` (MEASURED) is the safe side and costs nothing once it is out of the verdict.

**End state: the walk as a shared plan.** One function in `kiln_abi` returns the tree-driven steps (visit, hand-over
before a block, late instantiation, vtable order, end-of-unit hand-over, each with its epoch); code generation
executes it in place of `emit_members`, `emit_parse_time_defs`, `emit_explicit_member_insts`, `emit_ref_vars` and the
tail of `run_tu`; the walker digests the same list filtered to live keys, so the sequence cannot drift from the walk.
Cost: about 600 lines of control flow in `module.rs` interleaved with emission state (`parse_time_handed`,
`explicit_anchor`, `held`), IR unchanged byte for byte; a design round and two packages. The QUEUE is not shared:
references fill it, and predicting references is writing the body emitter twice. Equal across a reorder is worth
building only when a client reorders; then the emission log (T1a) is the oracle of a model.

## 7. `init_order`
`start_sequence` and `ctor_dtor_functions` (`crates/kiln_abi/src/startup.rs`) are a model too: code generation does
not call them; `crates/kiln_codegen/tests/emission_query.rs` compares. Ruling:
- `init_order` keeps its meaning: the order in which the unit's start-up entries run (variables with start-up code,
  then `constructor` / `destructor` functions with priorities): the one order question that still has an answer
  when the sequence differs.
- **Equal sequences and equal live rows: `init_order` is equal by the guard**, also where a constructor function is
  not emitted at its definition: `init_order` writes such a function with a tag "placed by a use" instead of becoming
  unknown, and the comparison answers equal for a tagged digest only when `order.sequence` is equal, else unknown
  with today's reason. Harness: equal sequences and equal rows with differing `init_order` digests fail the test.

## 8. Tests
- **T1. Logs from code generation** (a test-only switch; lists of declarations, mapped to keys by the harness).
  (a) the emission order of definitions: equal for every pair with equal rows and equal sequences; it sees a changed
  order before a pair happens to show it in an attribute. (b) every `class_incomplete_now` that answered
  "incomplete", with the entity being emitted: each must be among the unit's pairs. (c) every `get_fn` / `get_gvar`
  whose named declaration is not the first and whose facts differ from the latest's: the row must be unknown or hold
  them. (d) every `DeclId` sort that ordered a made entity. (b) to (d) need no pair: single units, whole corpus.
- **T2. Eventless movers** (a generator): move each `static_assert`, using-declaration, using-directive, alias,
  typedef, template definition and friend declaration across its neighbours; rows and sequence stay equal by
  construction, the IR must be identical (the test of section 4).
- **T3. Edits of what is not live**: in an unused inline function swap two operands, or move a statement into the
  next unused function (the family of the input's unused `p` and of P5). An equal verdict needs equal IR.
- **T4. The redeclaration grid**: attribute (visibility, code model, `target_version`) x chain member that carries
  it x place of the first user x reached directly, through a using-declaration, through a block-scope `extern`.
- **T5. The pinned table list**: a test greps the schedule tables that `crates/kiln_codegen/src` reads and compares
  with a list in which each names its entry of the sequence. A ninth table fails the test.
- **T6. Itself**: `every_unit_equals_itself_and_two_runs_agree` also requires `order.sequence` to be a digest for
  units with standard headers (containers, strings, streams, smart pointers, algorithms); a `lost` there fails.

Where: T4 to T6 and the grids in `crates/kiln_driver/tests/outcome_pairs.rs` (a hosted unit job of the driver that
runs close to its time limit: S9 first; a grid over a minute in a debug build is cut or moved). T1 to T3 over the
corpus belong to `cargo xtask outcome-diff` (informational, no part of the gate): the pull request states the counts.

## 9. An order-independent `nounwind`
A pass over the finished module that sets `nounwind` by a fixpoint over the call graph would take the attribute out
of the order question, and it is not the end state. The reference compiler's answer IS order-dependent, and kiln
holds its IR against it (`ir` tests against the oracle; the IR baseline is clang 22's, `docs/VALIDATION.md`): each
function the fixpoint proves and the reference order does not would differ, so those tests would need a blind spot
for `nounwind`. Call or invoke is chosen while a body is built (`eh.rs`), so bodies would still follow the order
unless invokes are rewritten afterwards. And completeness, the named redeclaration and the start-up lists stay
position-dependent: the sequence is needed anyway. Worth it only for a client that reorders, and never as default.

## 10. Step 0: measurements before any change (on 9e9fff5ad48c)
- **S1.** P1a / P1b, function and variable: IR of both, the verdict. Expected: other IR, `unit equal`. **S2.** P2
  both ways: which declaration the use names; IR; verdict.
- **S3.** P5a / P5b: are the two `m` emitted, in which order; the verdict (if not listed this way, try `used`).
- **S4.** The price of ruling 4: count and names of the pairs (`tests/outcome`, the three generated tests) that read
  `unit equal` today with differing sequences. **S5.** `order.sequence` of single units that include each standard
  header of T6: digest, or which `lost` case.
- **S6.** Over the wrap generator's pairs and the 73 split cases: how many have differing sequences, by which part
  (events, the three counts, `Name`, `at_end`, pairs), how many of those with identical IR. Then P4a / P4b.
- **S7.** P3a / P3b: IR and the model's answer (pins why the model is not narrowed). **S8.** The real pair's chain
  records: do the members that changed places have a made definition; the same with an instantiated `constexpr`
  helper in place of the implicit member. **S9.** Wall time of the three generated tests (debug), and their job.

## 11. One pass on top of 9e9fff5ad48c
**Reads unknown for now:** **U1.** every pair with differing sequences. **U2.** a function or variable row whose
chain members do not all carry the same visibility attribute, code model and `target_version`, when a live row names
it ("a use can name an earlier declaration"), until the per-declaration facts are in the rows. **U3.** a unit in
which a `DeclId` sort of code generation orders a live made entity (the retained member of a local class in an
instantiation; an alias target that is an instantiation): the sequence is `lost`.

**Order of work:** (1) step 0, results into the PR text. (2) `compare.rs`: differing sequences give unknown;
`effects` only feeds `model_objects`. (3) `sequence.rs`: `AtReference` count only for `Always`; `Name` out; U3.
(4) U2 in `decl.rs` and the variable rows (or the per-declaration facts, if the unit that owns them has landed: D2).
(5) `init_order`: the tag and the comparison rule. (6) T5, T6, T4, T2, T3. (7) T1: (b) first, then (a), (c), (d);
if the switch does not fit the pass it is the next package and the PR says so (D3). (8) The PR's table with M1 to
M4; the design page: numbering outside the claim, the induction with A1 to A3, the end state. No sweep over the
whole corpus in the gate run; `outcome-diff` on named shards only.

**The review notes' attack list:**
1. Two units with equal rows and equal sequences and other IR. First: an attribute on one redeclaration only (every
   attribute that `set_decl_attrs` and `get_gvar` read per declaration), reached through a using-declaration, a
   block-scope `extern`, a friend declaration, a pragma region.
2. Move an eventless declaration that instantiates or completes (a `static_assert`, an alias, a default template
   argument, an unused inline function) across an eagerly emitted definition that uses the class by value, by
   reference, as `this`, in a thunk, as an extern variable's type, in an indirect call; and a third level of
   references: an emitter that makes code generation declare something whose class no row it names holds.
3. Every sort and every iteration over a map or set in `crates/kiln_codegen/src` that the PR's table does not name,
   with an instantiation among what it orders.
4. A unit that reads unknown against itself (each `lost` case of `sequence.rs`, on units with standard headers), and
   a split that reads unknown with identical IR on a block of inline functions, classes and declarations.
5. A sentence of the spec or the PR shown false by a program is a finding; a further form that is not named is not.

## 12. Decisions

- A differing sequence reads unknown, always (ruling 4). The model stays in the harness as an alarm and is neither
  widened nor narrowed in this unit.
- The redeclaration a use names (M1) is cured in this unit by an unknown (U2), after step 0 has measured it on a tree
  that holds the per-declaration visibility facts of the entry.
- The logs from code generation (T1) are the next package, the completeness log (T1b) first.
- The shared walk plan (section 6) is not designed before a client reorders declarations.
- Numbers in internal names are outside the claim of identical IR (M4); the design page says so.
- The harness compares the order of the `define`s, after the name map, for every pair that reads `unit equal`.
