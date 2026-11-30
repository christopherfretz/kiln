# Design: evaluating an expression node of a finished unit (WP-3700)

Status: design, decided (§10); package A done (WP-3795), package B approved. Builds on spec/eval-session.md
(the evaluation session, WP-1995) and spec/oven.md "Manifestly
constant-evaluated context" (WP-063). Everything marked *read* was
checked in the tree at the time of writing; everything marked *to
verify* is an assumption a package must prove first.

A tooling client holds a finished translation unit and asks, for
expression nodes of it, "what would this expression produce at run
time, if everything it touches is constant-foldable?". It asks many
times, on the thread that owns the unit, and reads the unit's tables
(entities, written references, specializations) afterwards. No
evaluation may change what it reads there.

## 1. Summary

- **One entry on the existing session.** `EvalSession::eval_expr`
  evaluates an `ExprId` of the session's unit. The session already
  retains the finished `Sema`, AST and Oven, so retained state needs no
  new object (§2.1).
- **A mode per request.** `EvalMode::NonManifest`:
  `std::is_constant_evaluated()` is false and `if consteval` takes its
  else branch, while every manifestly constant-evaluated context
  reached inside keeps its own answer. The Oven already has the flag
  (`RunState::const_context`, saved and restored per nested context,
  read at run time by one compiled body); `Oven::try_fold` is this mode
  without budgets, reasons or results. One gap was found (§3.4).
- **Isolation: refuse, do not undo.** Default policy `Refuse`: an
  evaluation that would need semantic work that creates or changes
  entities fails with `NeedsSemanticWork` *before* anything is
  written. Opt-in `Commit` does the work and keeps it, as a session run
  does. A client that wants an answer *and* an untouched unit runs
  `Commit` on a *shadow*, a second session on the same unit (§4.4). An
  undo journal and overlay tables are rejected (§4.3).
- **Failure is atomic by construction**, not by undo (§5).
- **Results**: `Bool`, `Int` with its type, `Str`, or a `ValueToken`
  interned from the canonical value tree the session already builds
  (§6).
- **A caveat** (§3.6, decision 1 of §10): for the motivating shape the
  new mode answers false, the value of the *expression at run time*.
  The variable `b` itself is constant-initialized in the real program
  and holds true (checked with clang 19). The API offers both readings.

## 2. API sketch

In `kiln_sema::session`, re-exported by `kiln_parse` as the rest of the
session API is. Budget and cancellation types are the existing ones.

```rust
// Derives omitted: the value types are Clone + Debug + PartialEq + Eq.
impl<'a, 'sm> EvalSession<'a, 'sm> {
    /// Evaluates `req.root`. The session and, under `Policy::Refuse`,
    /// the unit are as before on every outcome (§5).
    pub fn eval_expr(&mut self, req: &ExprRequest, cancel: &CancelToken) -> ExprReport;
    /// The value a token stands for (owned by the session's token table).
    pub fn token_value(&self, t: ValueToken) -> Option<&ValueTree>;
    /// Drops every token; older tokens no longer resolve or compare.
    pub fn clear_tokens(&mut self) -> usize;
    /// Counts of the unit's entity-level tables (§5.3); O(1).
    pub fn unit_stamp(&self) -> UnitStamp;
}

#[non_exhaustive]                 // WP-3705 adds a field; built with `ExprRequest::new(root)`
pub struct ExprRequest {
    pub root: ExprId,
    pub mode: EvalMode,           // default NonManifest
    pub policy: Policy,           // default Refuse
    pub read: ReadAs,             // default Value
    pub budget: RunBudget,        // default: the unit's constant-expression limits (§7.1)
    pub notes: bool,              // default false: a reason kind only, no note trail
}

#[non_exhaustive]
pub enum EvalMode {
    /// Not manifestly constant-evaluated: the run-time reading (§3).
    NonManifest,
    /// Manifestly constant-evaluated, as `static_assert(e)` evaluates `e`.
    Manifest,
    /// The constant initialization of `var` by its initializer `root`
    /// ([basic.start.static]/2): manifest, `var` the result object.
    ConstantInit(DeclId),
}

/// `Refuse`: semantic work that writes entity-level tables is refused
/// (§4.3). `Commit`: it is done and kept, as a session run does.
#[non_exhaustive]
pub enum Policy { Refuse, Commit }

/// A glvalue root is read (`Value`: lvalue-to-rvalue, or a class or
/// array object's value) or gives the entity it designates, as a
/// pointer token (`Address`).
pub enum ReadAs { Value, Address }

/// Closed set: a new variant is a breaking change by design, as `RunValue`.
pub enum ExprValue {
    Void,
    Bool(bool),
    /// Integral and enumeration types; `ty` is the root's canonical
    /// cv-unqualified type, which the unit already holds.
    Int { value: IntValue, ty: QualType, bits: u32 },
    /// An array of a character type, or a pointer to a NUL-terminated
    /// string inside a constant array (§6.1).
    Str { unit: CharUnit, data: Box<[u8]> },
    Opaque(ValueToken),
}

/// `Copy + Hash`, 8 bytes. Equality is defined within one session and
/// one token generation (§6.2).
pub struct ValueToken { index: u32, generation: u32 }

#[non_exhaustive]                 // WP-3705 adds `unevaluated`
pub struct ExprReport {
    pub result: Result<ExprValue, ExprError>,
    pub steps: u64, pub calls: u64, pub peak_bytes: u64,
    pub nested_steps: u64,        // Commit only (spec/eval-session.md §5.1)
    pub notes: Vec<kiln_diag::Diagnostic>,   // captured, never printed; empty unless `req.notes`
    pub unit_changed: bool,       // Commit only: the stamp moved
}

#[non_exhaustive]
pub enum ExprError {
    BadRoot(BadRoot),             // not an expression of this unit, dependent, has errors, ...
    NotConstant(Reason),          // something that does not fold (§7.2)
    NeedsSemanticWork(Need),      // Refuse only (§4.3)
    StepBudget, MemoryBudget, DepthLimit, ResultTooLarge, Cancelled, StackExhausted,
    Uncaught { ty: Entity },      // an exception left the expression
    Poisoned,                     // an earlier call panicked or tripped the stamp (§5.2, §5.3)
}
pub struct Need { pub kind: NeedKind, pub entity: Entity }
pub enum NeedKind { FunctionDefinition, ImplicitMember, DefaultedComparison,
                    ExceptionSpecification, VariableInitializer, ClassDefinition, Reflection }
```

**Thread affinity.** Unchanged from spec/eval-session.md §9:
`EvalSession: Send`, not `Sync`; `eval_expr` takes `&mut self`, so the
borrow checker gives "on the thread that owns the unit" and "tables are
read between evaluations, never during one" (`session.sema()` is a
shared borrow). `Ast: Send + Sync` stays true for read-only sharing of
a finished tree. `ExprReport: Send`; a `ValueToken` is plain data but
means something only to its session. The stack guard follows the
calling thread (WP-2410) exactly as for `run`.

### 2.1 Retained state

Nothing new is retained except the token table. Across `eval_expr`
calls the session keeps what it keeps across runs: compiled bytecode,
the per-root thunk (the Oven's `thunks` table that `try_fold` already
fills; one per distinct root, shared by all modes because the mode is a
run-time flag), resolved globals and their static objects, interned
literal objects, and the memo. The memo key carries the mode (*read*:
`callee | const_context << 31 | plain << 30` in `vm.rs`), so a
`NonManifest` result is never served to a `Manifest` call. `kept()`
reports all of it, with a new row for the token table. Evaluation
memory is reclaimed during the evaluation as in any Oven evaluation,
and the spaces are released to the floor at its end.

`eval_expr` and `run` may be mixed on one session. The isolation
guarantee is per call: a `run` or a `Commit` evaluation changes the
unit by design; a `Refuse` evaluation never does, whatever came before.

## 3. Semantics of the non-manifest mode

### 3.1 Definition

The standard defines only which expressions are *manifestly
constant-evaluated* ([expr.const.defns]/1: a constant-expression, the
condition of a constexpr if statement, an immediate invocation, the
result of substitution into an atomic constraint, the initializer of a
variable that is usable in constant expressions or has constant
initialization). `std::is_constant_evaluated()` is true exactly within
the evaluation of such an expression ([meta.const.eval]/2), and a
consteval if statement executes its first substatement exactly then
([stmt.if]/5). Everything else is run-time evaluation, which an
implementation may perform during translation under the as-if rule.
`EvalMode::NonManifest` is that reading, applied to the root `E`:

> Evaluate `E` as the abstract machine would at run time, as a
> full-expression, with "manifestly constant-evaluated" false for `E`
> itself. The evaluation succeeds when it performs none of the
> operations [expr.const.core]/2 excludes from a core constant
> expression (the whole of `E` being the evaluation), its result does
> not depend on state that exists only at run time (§3.5), and its
> value is one a constant can hold (§6). Otherwise it fails with a
> reason.

A manifestly constant-evaluated expression reached inside `E` is a
separate evaluation with its own answer. That is not a design choice:
such an expression is evaluated during translation ([lex.phases]/1.7),
so its value is fixed before the program runs.

### 3.2 Contexts and their mode

"Ambient" means the mode of the nearest enclosing evaluation: false
when the root is evaluated `NonManifest`.

| context reached during the evaluation | mode | how kiln gets the value |
|---|---|---|
| the root `E`, its operands, its temporaries' destructors | non-manifest | executed |
| a `constexpr` (not immediate) function called from an ambient context | ambient | executed; one compiled body serves both modes |
| `if consteval` / `if !consteval` in executed code | reads the ambient flag | else branch / first branch |
| a default argument or default member initializer used by an executed call or initialization | ambient | executed as part of the caller's expression |
| an immediate invocation ([expr.const.imm]/1), in `E` or in any body reached | manifest | not executed: sema evaluated it where it was written or instantiated and the value is read (`early_immediate_value`, the recorded constant) |
| a call of a `consteval` function inside an immediate function context | manifest (it is only reachable from one) | executed as part of that manifest evaluation |
| the initializer of a block-scope `constexpr` variable in a called function | manifest | the value sema recorded is materialized (spec/oven.md "Constexpr locals"); the re-run cases need the fix of §3.4 |
| the initializer of a block-scope `const` integral or enumeration variable (or a reference) that is constant-initialized | manifest ([expr.const.defns]/1.6) | the recorded value; when the initializer is not constant (it reads a parameter), the variable is initialized by executing it in the ambient mode |
| a read of a namespace-scope or static member variable usable in constant expressions | manifest, the variable's own constant initialization | its recorded or lazily computed value (`eval_var_init`, `manifest` true) |
| a read of any other static-storage object | (none) | fails: its run-time value is not known (§3.5) |
| a template argument, array bound, `case` label, enumerator, bit-field width, `alignas`, `noexcept(e)`, `explicit(e)`, `static_assert`, `if constexpr` condition, atomic constraint, in code reached | manifest | not re-evaluated: fixed when the code was defined or instantiated |
| the same, inside a definition a `Commit` evaluation instantiates | manifest | a nested evaluation with its own entry flag (`Oven::eval_nested` sets and restores `const_context`) |
| the operand of `__builtin_constant_p` | ambient, speculative | existing `Op::Speculate` rule |
| a function contract assertion or `contract_assert` in a called function | ambient | evaluated with the unit's evaluation semantic; a violation that would terminate fails the evaluation |

### 3.3 The three cases the request names

**A consteval function reached in non-manifest mode.** Yes, an
immediate invocation is still manifest: a call of an immediate function
outside an immediate function context is an immediate invocation, a
constant expression of its own ([expr.const.imm]/1,
[expr.const.defns]/1.4), whatever surrounds it. With
`consteval int im() { return std::is_constant_evaluated() ? 5 : 6; }`
the run-time value of `im()` is 5. kiln never executes such a call in
the ambient mode: sema computed its value where the call was written or
instantiated, and the evaluation reads it. The same holds for a
function escalated to immediate ([expr.const.imm]/4.2). A `consteval`
body can only be executed directly by a non-manifest evaluation when
the client picks a root *inside* an immediate function context (a
`consteval` function's body, the first substatement of `if consteval`).
That code never runs at run time, so the question has no answer:
`BadRoot(ImmediateContext)` where sema can tell (it keeps no parent
links for an arbitrary `ExprId`; how a call in an immediate function
context is told from an immediate invocation in the tree is *to
verify*), and the client uses `Manifest` there.

**`std::is_constant_evaluated()` inside a constexpr function called
from a manifest context nested in a non-manifest evaluation.** True.
The flag is the nearest enclosing evaluation's:

```cpp
constexpr bool f() { return std::is_constant_evaluated(); }
constexpr int w() { constexpr bool c = f(); return c ? 10 : 20; }
int r = w() + (f() ? 1 : 2);      // non-manifest root: 10 + 2
```

`c`'s initializer is manifest, so the `f()` inside it is true and `w()`
is 10; the `f()` called by the root is false. On leaving the nested
context the ambient value is back. (clang 19 at `-O0` prints 12 for a
block-scope `r`.)

**A nested constexpr variable initializer** is covered by the table.
The standard's own example ([meta.const.eval]) has
`const int n = std::is_constant_evaluated() ? 13 : 17;` in a function
body giving 13 on every path, and `int m = ...` giving 17 at run time;
clang 19 agrees at run time (1302 for `n * 100 + m` with the second
pair 1 : 2).

### 3.4 What exists, what is missing

*Read* in the tree:

- `RunState::const_context` is set by the entry point
  (`begin_outermost`), saved, set and restored by `eval_nested` and
  `eval_var_init`, and read by `Op::IsConstEval` (aux 0 for the
  builtin, aux 16 for `if consteval`).
- `Oven::try_fold` (`eval_ctx` with `silent` true and `const_context`
  false) is the non-manifest evaluation of a tree node, with the
  WP-3741 floating-point refusal and the WP-3742 no-panic guarantee;
  `fold_manifest` and `fold_constant_init` are the manifest forms.
- Immediate invocations and recorded `constexpr` locals are values, not
  code, and need no flag.

Missing, to be done by the first package:

1. **Re-run `constexpr` locals do not raise the flag.** A block-scope
   `constexpr` variable without a recorded value (a reference, a
   structured binding, a class with a `mutable` member or a vtable
   pointer, a member pointer; `Compiler::recorded_local` lists them) is
   compiled inline between `Op::IsConstEval` aux 4 and aux 8, which
   save and clear `run.plain` and the injection window but leave
   `const_context` alone. Under a manifest outer evaluation that is
   correct by accident; under a non-manifest one, with
   `struct M { mutable int k; bool v; };`, the local
   `constexpr M m{0, std::is_constant_evaluated()};` gets `v` false
   (run time: true, clang 19). The bracket must also save
   `const_context`, set it true and restore it (the saved word has
   free bits). This is a defect of today's `try_fold` too; the
   conformance test comes first.
2. **Constant-initialized `const` locals** (third table row from the
   block-scope group): *to verify* that a block-scope `const int` with
   a recorded value is materialized like a `constexpr` one, and that
   one without is executed in the ambient mode. Test: the `n`/`m`
   example above.
3. **A session entry.** `try_fold` has no budget of its own, no
   cancellation, no reason and no result reader. The new Oven entry
   (`session_eval`) is `session_run` with a root thunk in place of the
   entry stub and the mode as a parameter:
   `begin_outermost(silent = !req.notes, enum_check = false,
   const_context = mode != NonManifest)`. Non-silent with
   `const_context` false is a new combination; `run.fold` (`silent &&
   !const_context`) only relaxes checks for codegen's folds and stays
   false here, which is what a client wants (no leak tolerance, no
   NaN-keeping).

### 3.5 Where run time and constant evaluation differ

The mode's promise is "the value at run time". Each difference is
either handled or refused; the residue is listed so the client does
not over-trust an answer.

| difference | treatment |
|---|---|
| `is_constant_evaluated`, `if consteval` | the mode itself |
| floating-point results that depend on the dynamic rounding mode or exception state | refused outside a manifest context (WP-3741; clang `checkFloatingPointResult`): `NotConstant(FpEnvironment)` |
| undefined behaviour | refused, with the reason; never a value |
| a read of a non-`const` static object, any `volatile` access, a write to an object outside the evaluation | refused ([expr.const.core]/2.10, 2.18): the run-time value is unknown |
| pointer comparisons with unspecified results, pointer-to-integer conversion | refused |
| an exception leaving the expression | `Uncaught` (run time would terminate) |
| a host call (spec/host-calls.md) | refused as in any trial fold (`HostMode::Silent`): the handler is not the run-time function |
| heap allocation | modelled as succeeding with the default allocation function; a result that still points to the heap is not a constant value (`NotConstant(Leak)`) |
| copy elision | not permitted where a constant expression is required ([class.copy.elision]/1), optional at run time. A result that observes the address of a returned object can differ from the program's. Not detected. |
| replaced global `operator new`/`delete`; evaluation order where unspecified | assumed the default functions and the Oven's order. Not detected. |

A `lax` reading (a `const double` or other `const` object whose
initializer folds but which is not usable in constant expressions,
`Oven::fold_rvalue`) is closer to run time than the strict one and is
proposed as an opt-in request flag (not taken: decision 4 of §10).

### 3.6 Static-storage initializers: which question is asked

For the motivating shape

```cpp
constexpr bool f() { return std::is_constant_evaluated(); }
template<class T> constexpr bool g() { return true; }
bool b = f() && g<int>();
```

`NonManifest` on the initializer gives **false**, as requested. But `b`
has static storage duration, so its initializer is first tried as a
constant initializer, manifestly constant-evaluated
([expr.const.defns]/1.6, [basic.start.static]/2): `f()` is true,
`g<int>()` is true, the initialization is constant, and the program's
`b` is **true** (clang 19: `b=1`; the same expression initializing a
block-scope automatic variable gives 0). Both answers are correct
answers to different questions:

- `NonManifest`: the value of the expression wherever it is evaluated
  at run time (after a refactoring moves it into a function, say);
- `ConstantInit(b)`: the value the variable gets. When that fails
  (`ExprError::NotConstant`), the variable is dynamically initialized
  and `NonManifest` then gives its run-time initial value.
  spec/ast.md §25 (static-initialization facts) already records which
  of the two the compiler chose.

The API has both modes; which one the client's use needs is open
question 1.

### 3.7 Comparison with clang

*Read* in clang's `ExprConstant.cpp` and `Expr.cpp`.

| clang entry | `Info.InConstantContext` | kiln counterpart |
|---|---|---|
| `Expr::EvaluateAsRValue(Result, Ctx, InConstantContext = false)` | false: `__builtin_is_constant_evaluated` returns false, a consteval `if` takes the other branch | `NonManifest`; today `try_fold` (strict) and `fold_rvalue` (lax) |
| `Expr::EvaluateAsConstantExpr` | true | `Manifest`; `Oven::evaluate` |
| `Expr::EvaluateAsInitializer(.., IsConstantInitialization)` | `= IsConstantInitialization`; `EM_ConstantExpression` when true (C++), else `EM_ConstantFold` | `ConstantInit(var)` (`fold_constant_init`); the false case is `fold_static_fallback` |
| `Expr::isConstantInitializer` | no evaluation of its own: a syntactic walk that mirrors `ConstExprEmitter` and falls back to `isEvaluatable`, i.e. `EvaluateAsRValue` without side effects, flag false | none; kiln has no syntactic checker and this entry does not add one |

Where kiln differs, and why:

1. **Side effects.** `EvaluateAsRValue` runs in `EM_IgnoreSideEffects`:
   it keeps going past effects it cannot model and reports
   `HasSideEffects`. `eval_expr` fails instead. A value computed by
   skipping an effect is not "what the expression produces".
2. **Block-scope `constexpr` variables.** clang's `EvaluateVarDecl`
   evaluates a local's initializer in place with the ambient
   `EvalInfo`, so inside an `InConstantContext = false` evaluation a
   `constexpr` local's initializer sees false, while clang's generated
   code for the same function uses the constant (§3.3's example prints
   12). kiln materializes the recorded value, which is the run-time
   behaviour; after the §3.4 fix that holds for the re-run cases too.
3. **Immediate invocations and globals.** Same in both: clang's
   `VisitConstantExpr` returns the stored `APValue`, and
   `evaluateVarDeclInit` goes through `VarDecl::evaluateValue`,
   manifest when the variable has constant initialization, as kiln's
   `eval_var_init` (with the non-manifest lax re-fold of a failed one,
   WP-407).
4. **Instantiation.** clang's evaluator never instantiates; a function
   whose definition is not there yet is "undefined function" unless
   sema instantiated it beforehand. kiln's manifest evaluations
   instantiate on demand through `SemaBridge::ensure_body`; trial folds
   do not (§4.1). `Refuse` is clang's behaviour with a precise reason;
   `Commit` is kiln's manifest behaviour.

## 4. Isolation

### 4.1 What instantiation on demand looks like today

*Read* in `kiln_sema/src/oven_bridge.rs`, `session.rs`, spec/ast.md
§2.4 and §18.

The Oven asks sema through `SemaBridge`. The calls that can write:

| bridge call | sema work | gated today? |
|---|---|---|
| `ensure_body(f)` → `instantiate_for_oven` | `instantiate_function_definition` at the evaluation's point | **yes**: returns `None` when `inst.eval_loc` is `None`, which is how `with_oven(None, ..)` makes every trial fold non-instantiating ("a speculative fold never instantiates") |
| `ensure_body(f)` → `define_virtual_dtor`, `define_defaulted_comparison`, `meta_intrinsic_thunk` | defines an implicit or defaulted member, builds a thunk body | no |
| `is_nothrow(f)` → `resolve_nothrow` | instantiates or computes an exception specification | no |
| the Oven's first read of a global → sema's `note_var_reference` paths | instantiates a variable's initializer (`instantiate_var_spec_init`) | by `eval_loc` in part |
| `meta(op, ..)` | reflection queries; some complete classes or substitute | several ops already refuse when `ctx.trial` or `eval_loc.is_none()` |
| `ensure_layout`, `subobjects`, `final_overrider` | fill `Ast::layouts` / `Ast::virtuals` (insert-only caches) | no |
| `lvalue_ref_to`, `consts()` | intern a type, a constant | no |
| `set_temporary_value` | `LetData.value`, write-once | no |

An instantiation writes, at least: new declarations, expressions and
statements at the arena tails; `FunctionData.body` (once);
`DeclFlags::USED/REFERENCED` on everything it odr-uses; implicit
members appended to `RecordData.members`; specialization maps and
lookup tables; redeclaration groups; `completed_records`; the
written-reference table's per-specialization rows (`SpecRef`, §18.9),
substitution keys (§18.14) and token-less selections (§18.15);
declaration extents; and a long list of `Sema`'s own indexes and memos
(the satisfaction and atom caches, alias caches, the instantiation
queue and stack, "already warned" sets). `Sema` is about 1,300 lines of
fields. It can also report diagnostics and run nested evaluations whose
results select overloads and `if constexpr` branches.

spec/eval-session.md §5.1 states the consequence the session was built
on: "semantic work cannot be rolled back ... kiln has no transaction
over semantic work", so a run keeps what it instantiates and makes the
kept work deterministic instead.

**How often is semantic work needed in a finished unit?** Rarely, for
potentially-evaluated code: the end of the unit drained the pending
instantiations, and odr-used implicit members were defined at their
use (spec/sema-class.md §4.5). What is left is real, though: a
non-dependent expression inside a template *definition* ("a use in a
template definition odr-uses nothing"); an expression in an unevaluated
operand (`decltype`, `sizeof`, `noexcept`, a requires-expression); a
member of a class template specialization reached only through a
virtual call or a pointer; a defaulted virtual destructor or
comparison nothing used; an exception specification nothing needed;
reflection (`substitute`, a query that completes a class). In the
motivating shape `g<int>` is named in a potentially-evaluated
initializer, so the finished unit should already hold its definition
(client test 3 checks it), and the `&&` short-circuits before the call
anyway.

### 4.2 Two tiers of state

"The unit's tables" needs a line drawn through the AST:

- **Tier 1, entity-level** (what the client reads; must be unchanged):
  the declaration, expression, statement, attribute and list arenas;
  lookup tables; redeclaration groups; template tables and
  specialization maps; `completed_records`; declaration flags and every
  once-written slot of §2.4; the written-reference table with all its
  sections; declaration, expression, statement and clause extents;
  static-initialization facts; the reflection table; `VarData.eval`;
  the diagnostics engine's counts; `Sema`'s work lists and memos.
- **Tier 2, derived caches** (pure functions of tier 1, insert-only,
  filled on first need by whoever asks): record layouts, class
  virtuals and vtable layouts, interned types and argument lists,
  content-interned constants and string-literal objects, `LetData.value`,
  and all of the Oven (bytecode, thunks, globals, statics, memo).

The guarantee proposed for `Refuse` is: **tier 1 is bit-for-bit
unchanged; tier 2 may gain entries and never changes one.** A tier 2
entry is the same whoever computed it, so no later answer depends on
whether an evaluation ran. Making tier 2 immutable too would mean
refusing any evaluation that needs a layout nobody asked for yet, which
buys nothing a listing of entities or references can show. (Open
question 2 if the client lists layouts.)

### 4.3 The alternatives

**(a) Overlay tables.** Evaluation-time writes go to a layer over each
table; reads consult the layer first; the layer is dropped at the end.

- *Correctness.* Every read and write path of every tier 1 table must
  be overlay-aware: dense-id arenas, hash maps, and the in-place slots
  (flags, `body`, `members.last`, group heads), which need
  copy-on-write. One missed path leaks silently.
- *Speed.* A branch or indirection on arena access, the hottest
  operation in the compiler, in every compilation: this fails "zero
  cost to normal compilation" unless the front end is made generic over
  its storage.
- *Memory.* Good: only the delta.
- *Carriage.* The written-reference, snapshot and module-image writers
  would each have to learn to ignore the layer.
- Verdict: rejected. Highest complexity, and the only option with a
  cost outside sessions.

**(b) Mark and truncate, with an undo journal.** Take marks, let the
work happen in place, then cut the arenas back and replay an undo log
for everything that is not an append.

- *What exists.* `ConstStore::mark/truncate` (the session's result
  reader), `WrittenRefs::mark/truncate` (written for a rollback never
  needed), the diagnostics capture, the Oven's memory trials and
  `reclaim_failed` (one thunk).
- *What is missing.* Truncation for every other arena and the type
  context's intern tables; an undo record at every in-place write of
  §2.4 and every insert into a tier 1 map; the same for `Sema`'s
  indexes; and for the Oven, whose compiled code, sites, globals, memo
  and type table name ids above the mark.
- *Correctness.* After a truncation ids are reused. A cache anywhere
  that still holds an id from above the mark does not dangle (it is an
  index): it silently names a *different* entity once that id is
  allocated again. Every existing and future mutation site must be
  journalled, and a miss shows up as a wrong answer much later. The
  snapshot's exhaustive field classification (`sema_fields!`) shows the
  discipline that takes for one quiescent point; a journal needs it at
  every write.
- *Speed.* Each evaluation pays for the work and for undoing it, and
  nothing is cached: a hundred nodes that need the same member
  instantiate it a hundred times. Journal hooks sit on sema's write
  paths in normal compilation (a predictable branch each).
- *Memory.* Best: nothing is kept.
- *Written references.* Truncatable by its own mark.
- *PCH, modules.* A session writes neither (spec/eval-session.md §11);
  state restored from a snapshot or imported (eagerly, spec/modules.md)
  lies below the mark and is untouched.
- Verdict: rejected for now. The only shape with isolation, an answer
  and no memory cost at once, but it makes every sema write a
  correctness obligation, and the project already decided once
  (WP-1995) not to build a transaction over sema.

**(c) Refuse, with an opt-in `Commit`.** The bridge refuses, before it
writes, any request for tier 1 work; the evaluation fails with
`NeedsSemanticWork(Need)`. `Commit` is the session's existing behaviour.

- *Correctness.* By construction: nothing is written, so nothing needs
  undoing. The surface is the bridge calls of §4.1, about eight gates,
  each one flag test beside the `eval_loc` test that already guards the
  largest. A run-time check (§5.3) and an exact test oracle (§8.1)
  catch a missed gate.
- *Speed.* The fastest: no marks, no journal. Zero cost outside
  sessions: the gates are in bridge code that runs only when the Oven
  asks for semantic work.
- *Memory.* Nothing beyond tier 2.
- *Completeness.* The weak point: an expression that needs semantic
  work gets no answer. §4.1 argues this is rare in potentially-evaluated
  code; the refusal names the entity, so the client can skip the node
  or use a shadow.
- *`Commit`.* Kept work is deterministic (point of instantiation at the
  end of the unit, [temp.point]/8; nested work atomic under the unit's
  limits, spec/eval-session.md §5.1 rule 1) and *does* appear in the
  tables, written-reference rows included, exactly as if the unit had
  used the specialization. `unit_changed` tells the client to re-read.
- *PCH, modules.* As (b).

**(d) Shadow unit.** Evaluate somewhere else: a second, private copy
of the finished front end, on which evaluations run with `Commit`.

- *Correctness.* By construction for the primary: it is never given to
  an evaluation that writes. It relies on the two units numbering
  their nodes identically, so that an `ExprId` of one names the same
  node in the other. Parsing is single-threaded and deterministic, so
  two front ends built from one command line and the same file contents
  should agree id for id; *to verify*, and to check at shadow open
  (`unit_stamp()` plus a content hash; `kiln_snap::to_bytes_canonical`
  over the AST is the available tool).
- *Speed.* The work happens once and is cached for every later
  evaluation, better than (b). Creating the shadow costs one more
  front-end run (spec/eval-session.md §10: 49 ms for a small unit,
  1.16 s for one that includes the whole standard library), paid only
  if an evaluation is refused.
- *Memory.* The second front end (35 KiB to about 60 MiB kept, same
  measurements): the worst of the four, but optional and bounded.
- *Results.* A value naming an entity only the shadow has carries no
  `DeclId`; the session's result tree already has that rule
  (`Entity::decl` is `None` for anything created after open,
  `Entity::key` identifies it).
- *Complexity.* It is (c) used twice, plus a driver helper that opens
  the pair and compares stamps. Restoring a snapshot of the finished
  `Sema` instead of parsing again is a possible later optimization (the
  snapshot point today is the end of a prefix, not a finished unit).
- Verdict: the way to get "an answer and an untouched unit" without a
  journal.

Also rejected: *pre-instantiating everything at open*. It changes the
tables before the first evaluation, is unbounded on real headers, and
instantiates definitions that are ill-formed when instantiated.

### 4.4 Recommendation

1. Implement **(c)**: `Policy::Refuse` as the default with the tier 1
   guarantee, `Policy::Commit` as the opt-in.
2. Offer **(d)** as a driver helper on top, once (c) is in and the id
   agreement is verified. The client pattern is: evaluate on the
   primary with `Refuse`; on `NeedsSemanticWork`, open the shadow if it
   is not open yet and evaluate the same root there with `Commit`.
3. Do not build (a). Revisit (b) only if measurements on the client's
   corpus show both that refusals are frequent and that a shadow's
   memory or creation time is not acceptable; the test oracle of §8.1
   is the precondition for attempting it safely.

Reasons, in order: `Refuse` cannot leak because it does not write; it
costs nothing outside sessions and almost nothing inside; the largest
of its gates already exists; and the hard part of the request (an
answer that needed an instantiation, with nothing left behind) is
solved by duplication, which is simple and bounded, not by undo.

The motivating shape then behaves as asked. `f() && g<int>()` in
`NonManifest` evaluates `f()` to false and never reaches `g<int>`:
nothing is instantiated or listed. `g<int>() && f()` calls `g<int>`:
where the unit defined it (the usual case, §4.1) the answer is false
with no write; where it did not, `Refuse` reports
`NeedsSemanticWork(FunctionDefinition, g<int>)`, and the shadow gives
false while the primary still lists no definition of `g<int>`.

## 5. Failure atomicity

### 5.1 The state and who restores it

| state | written by an evaluation | after any outcome |
|---|---|---|
| Oven frame and heap spaces, call stack, cleanups, exceptions in flight, counters, impurity marks, trial depth, provisional global resolutions, host mode | yes | reset by `end_outermost` / the next `begin_outermost`, on success and failure alike (the path every run and every trial fold already takes) |
| budgets and the cancellation arm (`Oven::budget`, `mem.limit`, `sess.arm`) | set for the evaluation | restored to the unit's, as `session_run` does |
| constant store above the result mark | the frozen result or thrown value | truncated after the read, whatever the outcome (`session_result`, `session_thrown`) |
| diagnostics engine (counts, fatal flag, deduplication) | captured | `capture_end` restores them; the records go to the report or are dropped |
| `Sema` transients: `inst.eval_loc`, `inst.fatal`, the stack guard and its tripped flag, `inst.meta_calls`, `eval_replay` | set for the evaluation | restored as `run` restores them |
| Oven caches: bytecode, root thunks, resolved globals and statics, memo, literal objects, type table | may grow | kept; deterministic (tier 2). A failed evaluation that compiled only its own fresh thunk has it reclaimed (`reclaim_failed`) |
| AST tier 2 | may grow | kept; deterministic |
| AST tier 1, `Sema` work lists and memos | **never under `Refuse`**; under `Commit` as a run | `Refuse`: unchanged. `Commit`: kept work is whole units only (rule 1), identical to what a fresh session reaching them would hold |
| token table | one entry, on success only | failure adds nothing |

### 5.2 Each failure path

- **Not constant, undefined behaviour, uncaught exception.** A fault
  from `exec`; the outermost context ends normally. Only the first row
  was touched.
- **Budgets, cancellation.** Detected at a step check; same path.
  Under `Commit`, nested semantic work is never stopped part-way (rule
  1): the limit takes effect at the next step check and the unit of
  work stays whole. Under `Refuse` there is none, so a budget is exact.
- **Refusal.** The gate returns before sema writes and records the
  first `Need`; the Oven sees what a trial fold sees today at an
  undefined function. Not sticky: the Oven keeps no "has no body"
  verdict (`ensure_body` is asked again by the next evaluation that
  compiles the call) and the memo holds completed pure calls only. The
  same root under `Commit`, or after other work defined the entity,
  succeeds.
- **Result too large, or not a constant value.** Found by the freezer
  or decoder above the mark; the store is truncated.
- **Native stack exhaustion.** As spec/eval-session.md §9.
- **A panic.** `try_fold` is panic-free by test (WP-3742) and the new
  entry inherits that suite, but a panic inside sema work cannot be
  made atomic. `eval_expr` does not catch panics; a caller that
  catches one must drop the session (decision 9 of §10: not caught; the alternative was that kiln catches
  and every later call returns `Poisoned`).

### 5.3 The stamp

`unit_stamp()` is a struct of counts: the lengths of the declaration,
expression, statement, attribute and list arenas, of the lookup,
redeclaration and specialization tables, of each section of the
written-reference table, of `completed_records`, and the error count.
It is O(1) (the arenas already expose their dimensions without
allocating, for the instantiation meter). `eval_expr` takes it before
and after every `Refuse` evaluation, in every build; a difference is a
kiln bug (a missed gate), reported as `Poisoned` on this and later
calls rather than silently accepted. Counts do not see in-place writes
(a flag, a `body` slot); the exact oracle for those is in the tests
(§8.1). The stamp is public so a client can assert on it too.

### 5.4 "The same answer as a fresh session"

Under `Refuse` the answer to a request is a function of the unit and
the request: tier 1 is constant, tier 2 and the Oven's caches are
deterministic, the memo charges a hit exactly what the call cost
(spec/eval-session.md §5), and budgets are decided on the evaluation's
own count. So the value, the error kind, and `steps`/`calls` are the
same on the first and the thousandth evaluation, after any failures,
in any order. Under `Commit` the session's existing argument applies
unchanged (§5.1 of that spec), including its listed residuals.

## 6. Results

### 6.1 The first-class shapes

- **`Bool`**: a root of type `bool`.
- **`Int`**: integral types (character types included), `_BitInt(N <=
  128)` and enumerations (by the underlying type's signedness). `ty` is
  the root's own type, canonical and cv-unqualified: it existed before
  the evaluation, so the `QualType` reveals nothing new. `bits` is its
  width.
- **`Str`**: (1) a root whose value is an array of a character type:
  every code unit, NULs kept, as `RunValue::Text`; (2) a root of type
  pointer to a character type that points into a constant array with a
  NUL at or after it: the code units before the NUL. A pointer with no
  NUL in range is `Opaque`, and so is a class that behaves like a
  string (`std::string_view`); reading one through `size()`/`data()`,
  as `static_assert` messages are read (`Oven::evaluate_chars`), is a
  possible second entry (later, decision 5 of §10).
- **`Void`**: a root of type `void` that evaluated; added to the
  requested four so that "it folds and has no value" is not an error.
- Everything else, floating point included, is **`Opaque`**.

`Bool`, `Int` and `Void` are read from the thunk's result register with
no freezing, as an integral run result is today.

### 6.2 The token

A token is an index into a table the session owns, plus the table's
generation. The table interns **the canonical value tree with the
root's type key**: `(type_key(root type), ValueTree)`, where
`ValueTree` is what `session_value::decode` builds for run results
(spec/eval-session.md §4.1) and the type key is the key printer's
(spec/types.md §12.1). The tree was designed for exactly this
property: it contains no id whose numbering depends on history, so
"equal values give equal trees" holds across evaluations, and in fact
across sessions on the same unit.

- **Guarantee.** Within one session and generation, two successful
  evaluations return equal tokens *if and only if* their keyed trees
  are equal. No hashing is exposed, so there are no collisions to
  reason about. `token_value` gives the tree for a client that wants
  to compare across sessions or look inside.
- **Cost.** A decode per opaque result, bounded by
  `budget.result_bytes`; one table entry per distinct value, reported
  by `kept()`. `clear_tokens` empties the table and bumps the
  generation, after which old tokens compare unequal to everything
  new and resolve to `None`.

What equality of trees means, by kind:

| value | identity |
|---|---|
| scalar | its type and its exact representation. Floating point by bits: `-0.0` and `+0.0` differ, two NaNs with the same payload are equal. This is identity of value, not `operator==` |
| pointer to a named entity (a static variable, a function, a lifetime-extended temporary, a `type_info`) | the entity's key and the designator path from it (bases, members, indices, one-past-the-end). Two pointers are equal when they designate the same subobject, whatever is stored there |
| pointer to an unnamed constant object (a string literal, a template parameter object, a `define_static_*` object) | the designator path and the *content* of the object. Two distinct but equal string literals give equal tokens. This matches run time, where whether they are one object is unspecified ([lex.string]/9); a client must not read "equal tokens" as "same address" for these |
| pointer to an object of the evaluation (heap, frame, a temporary that dies) | none: not a constant value, the evaluation fails |
| null pointer, null member pointer, `nullptr` | `Null` (the root type key separates the types) |
| pointer to member | the member's key and its conversion path |
| class | the class's key, then bases and members in declaration order, structurally; no user `operator==` is called; a union by its active member; `mutable` members included; a reference member as the pointer to what it binds; padding is not part of a value |
| array | element by element; the length is part of the type key |
| `std::meta::info` | its kind, display text and declaration, as `InfoValue`. This is coarser than reflection equality: two different reflections that print alike get equal tokens (WITHDRAWN by decision 6 of §10: such results are refused) |

Two roots of different types never share a token, even with the same
bits, because the root type key is part of the interned value.

## 7. Limits, diagnostics, cost

### 7.1 Limits

`RunBudget { steps, bytes, depth, result_bytes }` and `CancelToken`,
as for runs. The default for `ExprRequest` is not the program profile
but the unit's constant-expression limits (`-fconstexpr-steps=`,
`-fconstexpr-depth=`, the Oven's byte budget) with the default
`result_bytes`: an expression of a unit is expected to fold within
what the unit's own constant expressions are allowed. A client raises
it per request. Cancellation is checked on the step check, at most
every 65,536 steps, as for runs. Under `Commit`, nested semantic work
runs under the unit's limits and is charged by the rules of
spec/eval-session.md §5.1; under `Refuse` `nested_steps` is 0.

### 7.2 Reasons instead of diagnostics

Nothing is printed. The report carries:

- an **error kind** (`ExprError`), always;
- for `NotConstant`, a **`Reason`**: a small `#[non_exhaustive]` enum
  mapped from the Oven's fault (`UndefinedBehaviour`,
  `NonConstexprCall`, `UndefinedFunction`, `NonConstantRead`,
  `UnboundLocal`, `ExternalWrite`, `FpEnvironment`, `Leak`, `HostCall`,
  `ContractViolation`, `ReinterpretCast`, `Unspecified`, `Other`),
  produced on the silent path at no cost to a success. `UnboundLocal`
  (the root reads a parameter or local of its enclosing function) is
  the case the follow-up request addresses;
- for `NeedsSemanticWork`, the **`Need`** recorded by the refusing gate;
- with `req.notes`, the **note trail**: the evaluation runs non-silent
  and its notes (the call stack, the failing subexpression) are
  captured by `DiagEngine::capture_begin` as `kiln_diag::Diagnostic`
  records, renderable with `SessionFrontEnd::render`. Off, no note is
  built.

`BadRoot` is decided before any evaluation: not an expression of this
unit; type- or value-dependent; contains an error-recovery node;
`ConstantInit(var)` whose `var` does not have that initializer; a root
in an immediate function context under `NonManifest` where detectable.

### 7.3 Cost

- **Normal compilation: zero.** No new field on any AST node and no
  new branch on any arena access or sema write path. The gates are in
  the bridge, which runs only when the Oven asks sema for work; the
  §3.4 fix adds one saved bit to an existing bracket instruction. The
  existing gate applies: bench/oven counters identical with no session.
- **Per evaluation:** a compiled root is a thunk lookup, one `exec`
  and a register read, plus the stamp (two dozen integer compares,
  twice). The reference is `Sema::try_fold` on the same node;
  `leaf_first` (the fast path for literals and simple operators) stays
  in front, since none of its nodes depends on the mode. Gate: no
  allocation per evaluation on the `Bool`/`Int` path, and the ratio to
  `try_fold` recorded by an ignored measuring test, as the session's
  `measure`.
- **Memory:** the Oven's caches grow with the distinct roots and
  callees evaluated, bounded by the unit; the token table with the
  distinct opaque values.

### 7.4 Room for the follow-up (WP-3705)

Not designed here. The hooks left: `ExprRequest` and `ExprReport` are
`#[non_exhaustive]` with constructors, so a `given` map and an
`unevaluated` list can be added. The root thunk is the place for both:
a given node compiles to its constant instead of its subtree, and the
arms of the builtin `&&`, `||` and `?:` of the root's tree can carry a
coverage mark (an overloaded one is a call node, so "builtin only"
falls out of compiling by node kind). Such a thunk is keyed by its
mapping or not cached; plain requests are untouched and pay nothing.
`Reason::UnboundLocal` already says why a node needed a value.

## 8. Test plan

### 8.1 The isolation oracle

One helper used by every isolation test: serialize tier 1 of the unit
canonically before and after (the AST root and the written-reference
section through `kiln_snap::to_bytes_canonical`, with the tier 2 tables
left out by an explicit list, plus the engine's counts) and compare
bytes. Canonical mode sorts map entries, so equal states give equal
bytes whatever their history. This sees what the stamp cannot (a flag,
a `body` slot). It is test-only: it costs a full encode.

### 8.2 Client tests (Rust, beside `crates/kiln_parse/tests/eval_session*.rs`)

1. **Retained state.** Many roots on one session; re-evaluating a root
   compiles nothing and gives the same report; `kept()` is flat over
   1000 evaluations of a fixed set of roots.
2. **The motivating shape.** `NonManifest` on `b`'s initializer:
   `Bool(false)`, oracle clean, no declaration, specialization row or
   written-reference row added. `ConstantInit(b)` and `Manifest`:
   `Bool(true)`.
3. **Swapped operands**, `g<int>() && f()`, where the unit defines
   `g<int>`: false, oracle clean.
4. **A needed instantiation, each policy.** The same call as a
   non-dependent expression inside a template definition (nothing
   instantiated `g<int>`). `Refuse`: `NeedsSemanticWork(FunctionDefinition,
   g<int>)`, oracle clean. `Commit`: the value, `unit_changed`, the
   definition is listed; then `Refuse` on that session gives the value.
   Shadow: the shadow answers and the primary's oracle stays clean.
5. **Each gate.** One unit per `NeedKind` (a defaulted virtual
   destructor nothing used, a defaulted comparison, an exception
   specification, a static data member initializer of a specialization,
   a class completed through reflection): `Refuse` names the entity
   with the oracle clean; `Commit` succeeds.
6. **Failure, then success, equals fresh.** For every `ExprError` kind
   (each `Reason`, each budget at N-1 and N, cancellation from another
   thread, uncaught exception, result too large, refusal): the failing
   evaluation then a succeeding one on a used session, the second
   report compared field by field with a fresh session's; then the
   reverse order. Oracle clean throughout under `Refuse`.
7. **Tokens.** Equal values from different roots share a token;
   equal bits of different types do not; pointers to one subobject
   share, to siblings do not; equal string literals written apart
   share; `+0.0`/`-0.0` differ; tokens survive failures;
   `clear_tokens` invalidates; `token_value` equals the tree of a
   `constexpr` variable with that value (`variable_value`).
8. **Results.** Each row of §6.1 (a `char8_t` array, a pointer without
   a NUL, an enumeration, `_BitInt(128)`, `void`).
9. **Mixing.** A `run` that instantiates, then `Refuse` evaluations:
   answers equal a fresh session's wherever both succeed.
10. **Threads.** A session moved to a worker with its own stack guard;
    a compile-time check that `EvalSession` is `Send` and not `Sync`.
11. **No panic.** The WP-3742 corpus through `eval_expr`, every mode
    and policy.

### 8.3 Conformance shapes (`tests/conformance/`)

One unit each, with the expected value per mode, checked through the
session and, where a run-time value exists, against a program built
with the oracle compiler:

- `is_constant_evaluated` directly, through one and two `constexpr`
  callers, and as `std::is_constant_evaluated`;
- `if consteval` and `if !consteval`, also in a called function;
- a `consteval` call in the root, in a called function's body, and an
  escalated function template specialization;
- a block-scope `constexpr` variable whose initializer reads the flag:
  scalar (materialized) and each re-run kind of §3.4;
- the `const int n` / `int m` example of [meta.const.eval];
- manifest nested in non-manifest nested in manifest (§3.3's example,
  all three modes): the flag is restored at each exit;
- a template argument and an array bound inside a called function;
- reads of a `constexpr` global whose initializer reads the flag, of a
  `const int` global whose constant initialization fails, of a
  non-`const` global (refused);
- floating point under a non-default environment (refused in
  `NonManifest`, a value in `Manifest`);
- a static-storage initializer as `NonManifest` and as `ConstantInit`,
  compared with spec/ast.md §25's recorded fact;
- every detectable refusal row of §3.5.

## 9. Phasing

Each package is one PR with its spec text (a new section of
spec/eval-session.md, and the normative paragraph of spec/oven.md for
package A).

| package | content | exit criteria |
|---|---|---|
| **A. Mode correctness in the Oven** *(done, WP-3795)* | the §3.4 fix (the constexpr-local bracket saves, sets and restores `const_context`); constant-initialized block-scope `const`/reference locals (`bi::CONST_LOCAL` + recorded materialization); the conformance shapes of §8.3 that need no session, driven through `try_fold`/`fold_manifest`/`fold_constant_init` in unit tests and corpus run tests | done: all shapes pass in both modes (`crates/kiln_driver/tests/oven_eval_mode.rs`, `tests/conformance/meta.const.eval/eval-mode-*.cpp`); clang 19/22 and GCC 16 run-time values agree; bench/oven counters unchanged |
| **B. `eval_expr`, `Refuse` only** | `ExprRequest`/`ExprReport`/`ExprError`, `Oven::session_eval`, root validation, budgets and cancellation, `Bool`/`Int`/`Void` results, `Reason`, the bridge gates and `Need`, `unit_stamp`, the oracle helper | client tests 1-3, 5 (`Refuse` half), 6, 10, 11; oracle clean in every test; no allocation on the small-result path |
| **C. `Str` and tokens** | the freeze-decode-truncate read for other results, `Str` rules, the token table, `token_value`, `clear_tokens`, `kept()` row | client tests 7, 8; token table memory reported |
| **D. `Commit`** | the policy, nested-work charging as for runs, `unit_changed`, notes on request | client tests 4 (primary), 5 (`Commit` half), 9; the session's determinism tests extended to `eval_expr` |
| **E. Shadow helper** | verify id agreement of two front ends on one command line (stamp and canonical hash, over the session test corpus and one large-header unit); `kiln_driver` helper that opens the pair; documented client pattern | agreement holds on the corpus, or the package reports why not and stops; client test 4 (shadow); memory and open time measured and written into the spec's cost section |
| **F. (after WP-3705 is designed)** | the request's `given` map and the report's `unevaluated` list | its own note |

Package A is WP-3795 and package B is WP-3796.

A and B are independent of each other until B's conformance tests; C
and D both depend on B and are independent of each other; E depends
on D.

## 10. Decisions (2026-11-29)

The client's and the maintainers' answers to the open questions of the
first draft. Where a decision changes a section above, this section
wins.

1. **Static-storage initializers.** Both readings are offered; the
   client chooses per root. It uses `ConstantInit(var)` for a
   static-storage initializer (the value the program holds) and
   `NonManifest` for every other expression. No reading the program
   would not have is ever wanted.
2. **Derived caches.** No table gets a gate beyond tier 1. The
   requirement instead: a derived-cache entry never changes a later
   answer. Results are independent of evaluation order within a
   session. Package B adds a test that evaluates the same roots in two
   orders on two sessions and compares the reports field by field
   (value, error kind, `steps`, `calls`).
3. **Shadow sessions** are acceptable, on two conditions. (a) Package
   E's id-agreement check fails closed: on any mismatch of node
   numbering the helper returns an error, never an answer. (b) At most
   one shadow per worker (per primary session); memory is budgeted per
   worker.
4. **Lax reads**: off, and no request flag for now.
5. **String-like classes**: `Str` (arrays and NUL-terminated pointers)
   only. Reading `string_view`-like classes through `size()`/`data()`
   may be a later opt-in package.
6. **Reflections**: a result of type `std::meta::info`, or a value
   that contains one (a member, an element), is refused with a named
   reason (`NotConstant(Reason::Reflection)` or a dedicated error
   kind), never returned as a token. Two tokens must never compare
   equal when the reflections differ. The `std::meta::info` row of
   the table in §6.2 is withdrawn.
7. **Default budget**: the unit's constant-expression limits, as
   proposed in §7.1.
8. **Roots in immediate contexts**: refuse wherever kiln can tell
   (fail closed); the mode the client passes is trusted only where
   kiln cannot tell.
9. **Panics**: `eval_expr` does not catch panics; they propagate as
   for `run` (§5.2). A caller that catches one drops the session.
