# Design: evaluating an expression under given values (WP-3705)

Status: design, nothing implemented. Follow-up "F" of
docs/design/expr-eval.md (WP-3700, "the predecessor"), whose §7.4
leaves the hooks and whose §10 decisions are kept. Builds on
spec/eval-session.md and spec/oven.md ("Manifestly constant-evaluated
context", "Valued immediate invocations", "Memoization", "Trial
evaluation"). Everything marked *read* was checked in the tree on
`main` at the time of writing; everything marked *to verify* is an
assumption a package must prove first. No number here is a
measurement; estimates are labelled.

A tooling client holds a finished unit and asks, for a condition of
it: "what does this expression produce if these subexpressions take
these values, and which parts would then not run?". It uses the
answers to simplify conditions and find dead branches. The shape:

```cpp
bool r = flag() && (g(), h());
```

With `flag()` given as false the answer is false, and `(g(), h())` is
reported unevaluated. Nothing in the unit's tables may change.

## 1. Summary

- **Two additions to `eval_expr`.** `ExprRequest::given`, a list of
  `(ExprId, ExprValue)`; `ExprRequest::coverage`, which asks for
  `ExprReport::coverage`: the maximal subtrees of the root's own tree
  that were not evaluated, in source order (§2).
- **The model is literal substitution** (§3): a given node is replaced
  by a prvalue of its value at that point of the abstract machine. Its
  subtree does not run: no side effect, no temporary, no exception.
  The oracle is the same source with the literal written in (§8.1).
- **Values are data, not code** (§4): the root is compiled once per
  *set of given nodes* into a thunk of its own, each given node
  reading a request slot. Asking the same condition with another
  assignment compiles nothing. The plain thunk and the plain request
  are untouched.
- **Coverage is one mark per arm** of the builtin `&&`, `||` and `?:`
  of the root's own tree, emitted only in such a thunk. An overloaded
  operator is a call node and gets none, by node kind.
- **The memo stays shared and stays correct** (§4.5): given nodes are
  confined to the root's own tree, so every compiled function body is
  the one a plain request uses, and a memo entry is a fact about a
  real function and real arguments.
- **`NonManifest` and `Refuse` only** in the first packages (§3.5,
  §6). Isolation and failure atomicity are the predecessor's; the new
  state is a second thunk table and two transient vectors.
- **Typing is exact and fails closed** (§5): a value of the wrong
  type, a node outside the root's own tree, or a glvalue used as more
  than its value fails the request before anything is evaluated.
- **First package gives `Bool`, `Int` and `Void`**; `Str` and tokens
  as given values follow the predecessor's package C (§9).
- **Cost** (§7): no instruction is added to any code a plain request
  or a compilation runs; the Oven's compiler gains one test of an
  `Option` per compiled expression node (an estimate of "not
  measurable", gated by the existing bench counters).

## 2. API sketch

Added to the predecessor's types in `kiln_sema::session`. Both structs
are `#[non_exhaustive]` there, built by `ExprRequest::new(root)`.

```rust
pub struct ExprRequest {
    // ... the predecessor's fields ...
    /// Nodes of the root's own tree (§3.2) and the value each yields.
    /// Order is irrelevant; a node appears at most once. Default: empty.
    pub given: Vec<(ExprId, ExprValue)>,
    /// Report which subtrees were not evaluated. Default: false.
    /// Independent of `given`.
    pub coverage: bool,
}

pub struct ExprReport {
    // ... the predecessor's fields ...
    /// `Some` iff `req.coverage` and the evaluation succeeded (§3.4).
    pub coverage: Option<Coverage>,
}

pub struct Coverage {
    /// The maximal not-reached subtrees of the root's own tree, in
    /// pre-order (source order for these operators).
    pub unevaluated: Vec<Unevaluated>,
    /// Given nodes whose value was not read, in request order: inside
    /// an unevaluated subtree, or inside another given node.
    pub given_unused: Vec<ExprId>,
}

pub struct Unevaluated {
    pub node: ExprId,
    /// The builtin `&&`, `||` or `?:` whose outcome skipped `node`.
    pub by: ExprId,
}

// New variants of the predecessor's #[non_exhaustive] ExprError:
//   BadGiven { node: ExprId, why: BadGiven }
//   BadRequest(BadRequest)       // given with Manifest/ConstantInit/Commit
#[non_exhaustive]
pub enum BadGiven {
    NotInRoot,          // not a node of the root's own tree (§3.2)
    Duplicate,          // listed twice
    WrongType,          // §5
    OutOfRange,         // Int outside the node's type, enum or bit-field
    GlvalueUse,         // a given glvalue used other than for its value (§5.2)
    UnevaluatedOperand, // inside sizeof, decltype, noexcept, ... (§3.3)
    InManifestContext,  // inside an immediate invocation's operand (§3.5)
    Unsupported,        // a value kind or node kind a later package adds
}
```

**The report shape: alternatives.**

| shape | for | against |
|---|---|---|
| (a) list of maximal unevaluated subtrees, each with the operator that skipped it | small; exactly the "dead under this assumption" answer; `by` gives the client the condition to simplify | "was node N evaluated?" needs a containment test by the client |
| (b) per-node query `was_evaluated(node)` | direct | kiln keeps no parent links for an `ExprId` (*read* in the predecessor §3.3), so each query walks down from the root; the report would have to keep the plan alive |
| (c) raw coverage marks (a bit set) | cheapest | exposes the numbering of an internal plan |

Recommendation: **(a)**. A client that wants (b) builds it from (a)
with one walk of its own tree: a node is not evaluated iff it lies in
a listed subtree, in a given node's subtree, or in an unevaluated
operand. `given_unused` is the one derived fact kiln hands over
directly, because "this assumption did not matter" is asked every
time.

**Given value types.** `ExprValue` as the predecessor defines it:

| variant | as a given value | package |
|---|---|---|
| `Bool`, `Int` | a constant in a request slot | F1 |
| `Void` | "this `void` expression completes and does nothing" | F1 |
| `Str` | a pointer into, or an array copied from, a constant character array | F3, after C |
| `Opaque(token)` | any other value the session has produced before (a floating value, a pointer, a class object) | F3, after C |

A token can only name a value some earlier evaluation returned, so a
client cannot state "this `double` is 0.5" from nothing. That is a
real limit of the closed `ExprValue` set (open question 4).

## 3. Semantics

### 3.1 The model

> Evaluate the root `E` as `EvalMode::NonManifest` does, except that
> each given node `N` with value `v`, when the evaluation reaches it,
> is a prvalue of `N`'s type with value `v` and nothing else: the
> subexpressions of `N` are not evaluated.

Consequences, all intended:

- **Side effects of `N` are not performed.** A given call that would
  have written an object the rest of `E` reads leaves that object as
  it was. The answer is the answer for the substituted text, not for
  "the program where `N` happens to return `v`". The client owns that
  difference; kiln cannot know what a non-constant call would write.
- **Temporaries of `N` do not exist**, so their destructors do not
  run at the end of the full-expression.
- **`N` cannot throw, fault or exhaust a budget.** A given node that
  is not a constant expression at all (a call of a non-`constexpr`
  function, a read of a non-`const` global, a parameter of the
  enclosing function) is the main use: the predecessor's
  `Reason::NonConstexprCall`, `NonConstantRead` and `UnboundLocal`
  are exactly the nodes a client gives values for.
- **A class prvalue** (F3) initializes its target directly, as the
  guaranteed-elision initialization of a stored immediate invocation
  does today (*read*: spec/oven.md "Valued immediate invocations",
  `thaw_obj_init`): no constructor runs.
- **The value is not checked against the real subexpression.** A
  client may give `true` to a node that is always false; the answer
  is then about a state the program never reaches. This is the point
  of the request (dead-branch detection asks both ways).

What stays an error, unchanged from the predecessor: undefined
behaviour anywhere that is evaluated, any non-constant operation
outside the given nodes, an uncaught exception, every budget,
cancellation, `NeedsSemanticWork`. A given value can make a path
reachable that the real program never takes; a fault on that path is
reported as any other.

### 3.2 The root's own tree

`T(E)` is `E` and the closure under `ExprArena::children` (*read*:
"the expressions `e` owns"; it excludes the default argument of a
`CXXDefaultArgExpr`, the initializer of a `CXXDefaultInitExpr` and the
source of an `OpaqueValueExpr`). Not in `T(E)`:

- the body of any called function, a lambda written in `E` included
  (its body is statements of another function; that `children` does
  not enter it is *to verify*);
- the statements of a GNU statement expression (the `StmtExpr` node
  is in `T(E)`, what is inside is not);
- a default argument or default member initializer (shared by every
  use; the wrapper node is in `T(E)`).

Given nodes must be in `T(E)`, and coverage is reported for `T(E)`
only. This one restriction carries the memo argument of §4.5: no
function body ever contains a given node or a mark.

A statement expression and a lambda body are therefore *opaque*: they
count as evaluated when reached, whatever ran inside. A given node
inside one is `BadGiven::NotInRoot`. Alternative: track statements
too (`if`, loops, `switch`, `goto`). Rejected for now: the request
names the three operators, and statement-level coverage is a
different report (per statement, with loops "evaluated n times").

### 3.3 "Unevaluated", precisely

Each node of `T(E)` is in exactly one class after a successful
evaluation:

| class | definition | reported |
|---|---|---|
| evaluated | its evaluation began (and, the evaluation having succeeded, completed: §3.4) | no |
| not reached | it lies in an arm of a builtin `&&`, `||` or `?:` of `T(E)` that was not selected, the operator itself being evaluated | the maximal such subtree, in `unevaluated` |
| replaced | a given node that was reached, and everything below it | no (the client named it) |
| unevaluated operand | the operand of `sizeof`, `alignof`, `decltype`, `noexcept`, `typeid` of a non-polymorphic glvalue, a requires-expression, `__builtin_constant_p`, the non-selected operands of `_Generic` and `__builtin_choose_expr` ([expr.context]) | no: static, the same on every path, and visible in the tree |
| translation-time | the operand of an immediate invocation whose value sema stored | no: evaluated once, before the program runs |

"Maximal" means an entry's subtree contains no other entry: the walk
does not descend into a listed arm. A given node inside a listed arm
appears in `given_unused`; so does a given node below another reached
given node (the outer one wins, §5.3).

"Builtin" is by node kind: `BinaryOperator` with `LAnd`/`LOr`,
`ConditionalOperator`, and the GNU `BinaryConditionalOperator`
(`a ?: b`, whose second arm can be skipped). A `CXXOperatorCallExpr`
is a call: both operands are arguments and are evaluated. A vector
`?:`, `&&` or `||` (element-wise, both operands evaluated) is not a
short-circuit and gets no mark (*to verify* which node kinds sema
gives these).

### 3.4 Begun versus abandoned

One mark per arm, set when the arm begins. On success "begun" equals
"completed", by this argument: inside `T(E)` control moves forward
only, through the jumps of the three operators; every other way out
of an arm (an exception, a fault, a budget) leaves `E` and fails the
evaluation, because `T(E)` contains no handler (a `try` needs a
statement, and statement expressions and function bodies are outside
`T(E)`). The one place the Oven swallows a failure inside an
expression is the speculative operand of `__builtin_constant_p`
(`Op::Speculate`, *read*), classed above as an unevaluated operand:
no mark is emitted inside it and no given node is accepted there.

On failure `coverage` is `None`. Alternatives: report the marks set
so far (a "reached" set, valid but incomplete), or add the node of
`T(E)` that was being evaluated when the fault occurred, so the
client can give it a value and retry. The second is the more useful
and is open question 2; it needs a map from the faulting position of
the root frame to an `ExprId`, which the Oven's site tables may
already give (*to verify*).

### 3.5 Mode and contexts

- **`NonManifest` only.** `given` with `Manifest` or `ConstantInit`
  is `BadRequest`. The request says so, and decision 1 of the
  predecessor ("no reading the program would not have is ever
  wanted") argues it: whether a static-storage variable is
  constant-initialized depends on whether its real initializer is a
  constant expression, which a given value hides. `coverage` without
  `given` is allowed in every mode.
- **Manifest contexts inside `E`** keep their own answer (the
  predecessor's §3.2 table). An immediate invocation's value was
  fixed at translation; a given node *inside its operand* could not
  change it and is `BadGiven::InManifestContext`. The invocation node
  itself may be given, as any call.
- `std::is_constant_evaluated()` in `E` is a call node and may be
  given; ungiven it is false.

## 4. Compilation

### 4.1 What exists (*read*)

- `Oven::compile_thunk` compiles a root to a function of its own and
  caches it in `Oven::thunks` under `(ExprId, Option<DeclId>, bool)`.
  A thunk is never memoized (`Func.memo` false).
- The four compile entries for an expression are `rv_inner` (scalar
  prvalue), `lv` (glvalue), `init_inner` (object), `effect`
  (discarded value). A `ConstantExpr` with a stored value is already
  "a node that yields a constant instead of running its subtree" at
  three of them (`stored_value`, `valued_leaf`; scalars by `konst`,
  pointers by `bi::THAW_PTR`, class objects by `bi::THAW_OBJ` and a
  copy). A given node is the same idea with a request-supplied value.
- Builtin `&&`/`||` compile in `Compiler::logical`, which walks whole
  chains iteratively and emits one `jmp_if` before each right
  operand. `ConditionalOperator` compiles at four sites (`rv_inner`,
  `lv`, `init_inner`, `effect`), plus `cond_bits_place` for bit-field
  arms; `BinaryConditionalOperator` beside them.
- Steps are counted by `Step` words that carry a weight; other
  instructions carry none (`step!` in `vm.rs`).
- The Oven's code tables are append-only; only a thunk that is the
  last thing compiled can be cut back (`reclaim_failed`).

### 4.2 Keying: alternatives

| | key | for | against |
|---|---|---|---|
| (a) not cached | none; compile per request, cut back after | no retained state | the cut-back only works when nothing was compiled after the thunk; a request that compiles a callee leaves dead code behind. A client enumerating 2^k assignments compiles 2^k times |
| (b) keyed by the mapping | root, nodes and values | simple compile (values are literals) | 2^k thunks for 2^k assignments, never freed |
| (c) keyed by the node set | root, sorted given nodes, coverage flag | one thunk for every assignment to the same nodes; values are run-time data | given nodes read a slot, a small new mechanism |

Recommendation: **(c)**. The client's pattern is one condition under
many assignments. A new table
`Oven::given_thunks: (ExprId, ReadAs, NodeSetId, bool) -> u32`, where
`NodeSetId` interns the sorted node list. `Oven::thunks` is never
read or written by this path, so no plain request can be served a
thunk with marks or slots, and no later plain answer can change.

Growth is one thunk per distinct (root, node set), bounded by what
the client asks, reported by `kept()` as its own row. Code cannot be
freed (append-only tables); whether a cap is wanted, with requests
beyond it compiled as (a), is open question 6.

### 4.3 The plan

Before compiling, one walk of `T(E)` (sema side, read-only) builds a
`Plan`, stored with the thunk:

- `slot: FxHashMap<ExprId, u32>`: each given node's slot, with its
  canonical type and class (scalar bits, void, object);
- `arms: Vec<Arm { node, by, parent: Option<u32> }>` in pre-order:
  every arm of a builtin short-circuit operator of `T(E)` that is not
  below a given node, an unevaluated operand or a stored immediate
  invocation; `parent` is the nearest enclosing arm;
- the validation results of §5 that depend on nodes only (`NotInRoot`,
  `Duplicate`, `UnevaluatedOperand`, `InManifestContext`), so a bad
  node set is refused before any bytecode exists.

The walk is iterative (the tree can be a 65,536-element fold chain;
*read*: `logical` and `arith_spine` are iterative for that reason).

### 4.4 Emission

`Compiler` gains `plan: Option<&Plan>`, `None` for every existing
caller. With a plan:

- **A given node** is tested first at each of the four entries.
  `rv_inner`: move the slot's register to `dst`. `effect`: nothing.
  `init_inner` (F3): copy from the object the slot addresses, as
  `thaw_obj_init`. `lv`: the compile is abandoned and the request
  fails with `BadGiven::GlvalueUse`, except under an lvalue-to-rvalue
  conversion (§5.2), which `rv_inner` handles one level up. `rv` has
  a shortcut for register locals and calls before `rv_inner`
  (*read*); the test goes before it.
- **The slots.** Scalar values are preloaded into the thunk's first
  registers before `exec` (the thunk's `params`, as a call's
  arguments; that a root thunk can be entered with preloaded
  registers is *to verify*). Fallback: a `run.given: Vec<u128>` and a
  load instruction. Either way a request writes k words.
- **A mark** is one instruction, `Cover [index]`, that sets a bit in
  `run.cover` (a `Vec<u64>` sized by the plan, cleared at
  `begin_outermost` only when a plan is present). It is emitted at
  the start of each planned arm: before each `rv_into(rhs, ..)` in
  `logical` (three sites in its loops), and before each arm at the
  conditional sites. Whether it is a new opcode or a free `aux` value
  of an existing one (`Op::IsConstEval` already multiplexes several
  bookkeeping actions on `aux`, *read*) is the implementer's choice;
  it carries no step weight, so `steps` does not depend on
  `coverage`.
- **Fail closed.** After compiling, the number of marks emitted must
  equal `plan.arms.len()` and the number of given nodes compiled must
  equal the number the plan says are reachable. A mismatch means some
  path compiled an operator of `T(E)` without the hook (a library
  fast path in `compile/fast.rs`, a vector, complex or wide-integer
  path): the request fails with `BadGiven::Unsupported` (naming the
  root) and the thunk is not cached. Which fast paths can swallow a node of `T(E)` is *to
  verify*; with a plan present the simplest rule is to disable
  pattern fast paths whose pattern contains a planned node.
- `leaf_first` (the no-thunk path for literals and simple operators)
  is skipped when the request has `given` or `coverage`.

**The report** is built after a successful `exec` from `run.cover`
and the plan, with no tree walk: an arm is listed iff its bit is
clear and its `parent` is absent or set. `given_unused` is the given
nodes whose enclosing arm is clear, plus those the plan found below
another given node. Cost O(arms + k).

### 4.5 The memo and the other caches

Decision 2 of the predecessor: a derived-cache entry never changes a
later answer; results are independent of order.

- **Compiled functions.** Given nodes and marks are in `T(E)`, and
  `T(E)` contains no node of any function body (§3.2). Every function
  compiled during a given request is compiled from its own nodes with
  `plan` absent for them (the plan applies to the thunk's unit only;
  inlined callees, spec/oven.md "Inlining", are compiled from the
  callee's nodes, none of which is planned). So the function table
  after a given request is what a plain request reaching the same
  callees would have produced.
- **The memo** is keyed by `(function, argument bits)` with the mode
  in the function word, and holds completed calls of pure functions
  (*read*: memo.rs, spec/oven.md "Memoization"). A call made by a
  given thunk with an argument computed from a given value is still a
  real call of a real function with those argument bits. Its entry is
  true for every later request, plain or not, so the memo is read and
  filled as usual. No entry is keyed by, or contains, a request slot.
- **The thunk** is never memoized and is found only through
  `given_thunks`.
- **Literal and thawed objects** (F3): a given `Str` or token must
  not be interned under the given node's `ExprId` (`Oven::lit_exprs`
  is keyed by expression; a given node that is itself a string
  literal would poison the plain path). It is a content-keyed
  constant, a tier 2 entry by the predecessor's §4.2 (*to verify*
  that an entry point for a content-keyed character array exists;
  `bi::THAW_OBJ` is cached per `ConstValueId`).
- **Provisional global resolutions** are forgotten at
  `begin_outermost` as for any evaluation.

## 5. Typing

### 5.1 Rules

"The node's type" is the canonical, cv-unqualified type of the
expression node, which the unit already holds.

| given node | accepted value | otherwise |
|---|---|---|
| prvalue of type `bool` | `Bool` | `WrongType` (an `Int` with a `bool` type is not accepted: one spelling per value) |
| prvalue of integral type (character types, `_BitInt(N <= 128)`) | `Int` whose `ty` is the node's type and whose `value` is representable in it | `WrongType`; `OutOfRange` |
| prvalue of enumeration type | `Int` with the enumeration as `ty`; the value within the enumeration's range of values ([dcl.enum]/8), an enumerator or not | `OutOfRange` (a value outside the range cannot come from a defined program) |
| expression of type `void` | `Void` | `WrongType` |
| prvalue pointer to a character type; character array (F3) | `Str` with the matching `CharUnit`; for an array, the exact length | `WrongType` |
| any other object type (F3) | `Opaque(token)` whose interned type key equals the node's type key, token of this session and generation | `WrongType`; a stale token is `WrongType` too |
| glvalue of scalar type | the value its lvalue-to-rvalue conversion yields, typed as above (§5.2); a bit-field's value must fit its width | `GlvalueUse` when the node is used otherwise |
| glvalue of class or array type | not in F1/F2 | `Unsupported` |
| type `std::meta::info`, or a type containing one | never (decision 6 of the predecessor: no token exists for such a value) | `Unsupported` |
| type- or value-dependent node, node with an error | never | `BadRoot` already refuses the root (§5.4) |

Value category is not part of the value: an xvalue or lvalue node of
type `int` takes `Int`, by §5.2.

### 5.2 A glvalue given a value

Alternatives:

1. **Refuse**: only prvalue nodes may be given; the client gives the
   implicit lvalue-to-rvalue cast node. Simple, but the client thinks
   in written expressions (`x`, `p->flag`), not implicit casts.
2. **Value reading** (recommended): giving `v` to a glvalue `N` means
   "the lvalue-to-rvalue conversion applied to `N` yields `v`". It is
   honoured when `N`, through parentheses, is the operand of an
   `ImplicitCastExpr` of kind `LValueToRValue`, and for a discarded
   `N`. Any other use (assignment, `&N`, `++N`, binding a reference,
   member access on it) has no meaning under substitution and fails
   the request with `GlvalueUse`, detected when the thunk is compiled
   (the plan can decide it from the parent node; the compile-time
   check is the backstop).
3. **Object reading**: `N` designates an unnamed constant object
   holding `v`. Makes `&N` and reference binding work, but invents an
   address: two given occurrences of one variable would be two
   objects, and comparisons of their addresses would answer wrongly.
   Rejected.

### 5.3 Nesting and placement

| situation | rule | alternative considered |
|---|---|---|
| a given node below another given node | allowed; the outer one wins; the inner one is in `given_unused` | an error. Rejected: a client that gives every call a value gives `f(g())` both, naturally |
| a given node not in `T(E)` | `BadGiven::NotInRoot`, fail closed | ignore it, so one map can serve many roots. Open question 3 |
| a given node in an unevaluated operand | `BadGiven::UnevaluatedOperand` | ignore |
| the root itself given | allowed; the answer is the value, coverage is empty | |
| the same node twice | `Duplicate`, even with equal values | |

### 5.4 Templates

The map is keyed by exact `ExprId`. A node of a template's pattern
and the corresponding node of an instantiation are different nodes;
giving the pattern's node for a root in the instantiation is
`NotInRoot`.

A root inside a template *definition* is accepted by the predecessor
when it is not dependent. A value-dependent root is refused before
the given map is looked at. An extension is possible: accept a root
whose every value-dependent node lies under a given node that is not
type-dependent (`sizeof(T) > 4 && g()` with the comparison given).
It needs the dependent parents to be fully formed nodes with types
and conversions (*to verify*), and a root check that walks the tree
instead of reading one flag. Not proposed for the first packages
(open question 5).

## 6. Isolation and failure atomicity

**Policy.** `Refuse` only: `given` with `Commit` is `BadRequest`.
Under `Commit` the semantic work done would be chosen by values the
program may never have, and kept in the unit. On a shadow session
(the predecessor's §4.4) that is harmless, so `Commit` with `given`
can be allowed there later (open question 7). Every bridge gate of
the predecessor's §4.1 applies unchanged; a given node that removes a
call from the evaluation also removes its `NeedsSemanticWork`.

**State a request with `given` or `coverage` creates.**

| state | lifetime | after any outcome |
|---|---|---|
| the plan and thunk in `given_thunks`, the interned node set | session | kept on success and on a run-time failure: a function of (unit, root, node set, flag) only, tier 2. Not kept when the compile is abandoned (`GlvalueUse`, the fail-closed count) and cut back when it is the last thing compiled |
| the request's slot values | the evaluation | registers of the frame, reset by `end_outermost` |
| `run.cover` | the evaluation | cleared at the next `begin_outermost` that has a plan |
| F3: thawed objects for given `Str`/tokens | session | content-keyed constants, tier 2 |
| tier 1, the token table | | untouched by `given`; a successful opaque *result* interns a token as in the predecessor |

The predecessor's failure table (§5.1 there), the stamp before and
after, and the no-panic corpus apply as they are. Validation errors
(`BadGiven`, `BadRequest`) are decided before `begin_outermost`,
except `GlvalueUse` and the fail-closed count, which are decided
during the thunk's compile, still before any execution.

**"The same answer as a fresh session."** The answer is a function of
the unit and the request, the given list read as a map:

- the thunk is a function of (unit, root, node set, coverage flag);
  whether it was compiled now or a thousand requests ago, the code is
  the same;
- the values enter as data and the evaluation is deterministic;
- the caches it reads are the predecessor's deterministic tier 2,
  shown in §4.5 to gain only entries a plain request could have
  written;
- `steps` and `calls` are counted at run time and marks weigh
  nothing, so they are equal for a cached and a fresh thunk, and
  equal with `coverage` on or off.

Hence value, error kind, `steps`, `calls` and coverage are
independent of request order, of earlier failures, and of the order
of entries in `given`. Decision 2's two-order test is extended with
given requests interleaved among plain ones (§8.2 test 9).

## 7. Cost

- **Normal compilation.** No AST field, no sema write path, no VM
  instruction on any existing path. The Oven's *compiler* tests
  `plan.is_some()` at the four expression entries and the operator
  sites: one predictable branch per compiled expression node.
  Estimate: below measurement noise. Gate: bench/oven step and
  instruction counters identical (no instruction is emitted without a
  plan), and compile-side wall time within the bench's noise band. If
  the branch is measurable, the alternative is a second monomorphic
  copy of the four entries used only with a plan.
- **Plain `eval_expr` requests.** They use `Oven::thunks` and
  `leaf_first` as before; the only addition is two empty-field tests
  on the request.
- **A request with `given` or `coverage`, thunk cached:** validation
  O(k) for k given nodes (a hash lookup and a type compare each),
  the node-set lookup (sort k ids, hash), k slot writes, the
  evaluation with one extra instruction per arm entered, and the
  report O(arms + k). One allocation for the report's vectors when
  `coverage` is set; none on the `Bool`/`Int` path otherwise
  (*to verify* against the predecessor's no-allocation gate; the
  sorted key can use a reused scratch buffer).
- **First request for a (root, node set):** the plan walk O(|T(E)|)
  and one compile, comparable to the plain thunk's compile.
- **Memory:** one thunk and plan per distinct (root, node set); an
  estimate of the same order as the plain thunk plus 16 bytes per arm
  and per given node.

## 8. Test plan

### 8.1 The substitution oracle

The model is literal substitution, so it can be checked from outside.
A test helper takes a source, a root and a mapping, and produces a
second source where each given node's source range is replaced by a
parenthesized literal of the right type (`false`, `(short)7`,
`static_cast<E>(3)`, `(void)0`); nested given nodes are replaced
outermost first. It then compares:

- **the value:** `eval_expr` with `given` on the original against
  plain `eval_expr` on the substituted source. Value and error kind
  must agree. `steps` may differ (a cast node costs what it costs)
  and is not compared;
- **the coverage:** against a list computed by a reference walker
  written for the test: plain `eval_expr` on each condition operand
  of the substituted source decides each operator, top down. Entries
  are matched by source range, since node ids differ between the two
  units;
- **the run-time value**, where the substituted expression is
  self-contained: a program built with the oracle compiler prints it.

Limits of the oracle: glvalue nodes used as values only; values with
a literal spelling (`Bool`, `Int`, `Void`, `Str`); a macro-expanded
node cannot be replaced textually and is checked by hand-written
expectations instead.

The predecessor's isolation oracle (canonical bytes of tier 1 before
and after) runs in every test below.

### 8.2 Client tests (Rust, beside the predecessor's)

1. **The motivating shape.** `flag()` (not `constexpr`) given false:
   `Bool(false)`, `unevaluated == [(g(), h()) by &&]`. Given true:
   `NotConstant(NonConstexprCall)`. Given true with `g()` as `Void`
   and `h()` as true: `Bool(true)`, nothing unevaluated.
2. **Builtin only.** A class with `operator&&`: both operands
   evaluated whatever the left is given; no entry. The same for an
   overloaded `||` and comma.
3. **Each operator and each compile site:** `&&`, `||`, `?:`, GNU
   `a ?: b`; as a scalar prvalue, as an lvalue (`&(c ? x : y) == &x` with
   globals `x`, `y`), as a class object, discarded on the left of a comma, with
   bit-field arms; left-deep and right-deep chains of 10 and of
   65,536 operands (no native stack growth).
4. **Maximality and order.** Nested operators: only the outermost
   skipped arm is listed; entries in source order; `by` is the
   deciding operator.
5. **Every `BadGiven` row** of §5, each with the oracle clean and the
   session answering a plain request afterwards exactly as a fresh
   one.
6. **Glvalues.** A given parameter of the enclosing function read
   for its value (plain request: `UnboundLocal`); the same node under
   `&`, `++`, assignment, a reference binding: `GlvalueUse`.
7. **Dropped effects.** A given call that would have thrown, faulted
   or exceeded the step budget: the request succeeds. A given node
   whose temporary has a destructor with an observable effect: the
   effect is absent.
8. **Unevaluated operands and manifest contexts.** `sizeof`,
   `noexcept`, `__builtin_constant_p`: never listed; a given node
   inside is refused. An immediate invocation: its operand is
   refused, the invocation itself can be given.
9. **Order independence and the memo.** A fixed set of plain and
   given requests on one root family (the given ones call a memoized
   function with arguments computed from given values) in two orders
   on two sessions, and each alone on a fresh session: reports equal
   field by field. A plain request after 1,000 given requests on the
   same root equals a fresh session's.
10. **One thunk per node set.** 2^k assignments to k nodes: `kept()`
    grows once; the reverse node order in `given` hits the same thunk.
11. **Coverage alone.** `coverage` without `given` gives the same
    value, `steps` and `calls` as without it, in each mode.
12. **Failure.** Each `ExprError` kind with `given` present:
    `coverage` is `None`; then success equals fresh (the
    predecessor's test 6 with given requests).
13. **No panic.** The WP-3742 corpus with a random valid mapping per
    root (seeded): no panic, stamp unchanged, oracle of §8.1 agrees
    where it applies.

### 8.3 Conformance shapes (`tests/conformance/`)

One unit each, with expected value and coverage, cross-checked by the
substitution oracle: [expr.log.and]/1 and [expr.log.or]/1 (the second
operand is not evaluated); [expr.cond]/1 (only one of the second and
third); `?:` with a `throw` arm given away and reached; a comma whose
left operand is given `Void`; an enumeration given a value that is
not an enumerator but in range; a `bool` bit-field; a given node
inside a call argument, a braced initializer, a lambda's capture
initializer (in `T(E)`) and a lambda's body (not in `T(E)`).

## 9. Phasing

After the predecessor's B (`eval_expr` under `Refuse`) and C (`Str`
and tokens). Each package is one PR with its text in
spec/eval-session.md and, for the instruction, spec/oven.md.

| package | needs | content | exit criteria |
|---|---|---|---|
| **F1. Given scalars** | B | `given` with `Bool`/`Int`/`Void` on prvalue nodes; the plan (slots and validation); `given_thunks`; the compile hooks at `rv` and `effect`; `BadGiven`, `BadRequest`; the substitution oracle helper | tests 1 (values), 5, 7, 9, 10, 13; bench/oven counters unchanged; isolation oracle clean |
| **F2. Coverage and glvalues** | F1 | `coverage`, the mark, `Coverage`; the hooks in `logical` and at every conditional site; the fail-closed count; the glvalue value reading of §5.2 | tests 1-4, 6, 8, 11, 12; the conformance shapes; `steps` equal with and without `coverage` |
| **F3. `Str` and tokens as given values** | F2, C | object-class slots through `init_inner`; content-keyed constants for `Str`; token type-key check | the `Str` and token rows of test 5; the oracle on `Str` |
| **F4 (optional)** | F2 | whichever of open questions 2, 5, 6, 7 are taken | their own tests |

F1 and F2 are split so that the value semantics land under the
oracle before the report shape does; they can be one package if the
maintainers prefer a single review of the compile hooks.

## 10. Open questions

For the client:

1. **Dropped side effects** (§3.1). Is literal substitution the
   wanted model when a given call would have written state the rest
   of the expression reads? The alternative (refuse when a given
   node's subtree could write) cannot be decided for a call that is
   not `constexpr`, so it would refuse the main use.
2. **Failure reports** (§3.4). On `NotConstant`, is the node of the
   root's tree that was being evaluated wanted (`blocked_at`), so the
   client can give it a value and ask again? And is a partial
   "reached so far" set of any use?
3. **Nodes outside the root's tree** (§5.3): an error (proposed), or
   ignored so that one map serves many roots?
4. **Values with no earlier token** (§2): is giving a floating value,
   a null pointer or a class value from nothing needed? That would
   add constructors for `ExprValue` or a small literal syntax, a
   change to a set the predecessor closed on purpose.
5. **Dependent roots** (§5.4): is evaluating a value-dependent
   condition of a template definition, with its dependent parts
   given, wanted?
6. **Scale** (§4.2): how many distinct (root, node set) pairs per
   session are expected? Above some count a cap with uncached
   compiles is worth building; below it, it is not.
7. **`Commit` with `given` on a shadow** (§6): wanted?
8. **Statement expressions and lambda bodies** (§3.2) are opaque. Is
   coverage inside a lambda that the root both defines and calls
   needed?

For the maintainers:

9. **Mark encoding** (§4.4): a new opcode, or an `aux` value of an
   existing bookkeeping instruction. The verifier (`kbc/verify.rs`)
   and the inliner's classification (`kbc/inline.rs`) need a row
   either way.
10. **Slots** (§4.4): preloaded thunk registers, or a side vector
    and a load instruction. Depends on whether a root thunk can take
    parameters today (*to verify*).
11. **The compiler branch** (§7): accept one `Option` test per
    compiled node, or require the monomorphic copy from the start?
12. **Fast paths under a plan** (§4.4): disable every pattern fast
    path while a plan is present (simple, makes `steps` of a given
    request differ from the plain request's on the same root), or
    only those whose pattern holds a planned node?
13. **Unevaluated-operand and translation-time classes** (§3.3) are
    not reported. Should the report carry them, tagged, so the client
    need not classify them from the tree?
