# Marks for candidates that a completed selection did not choose

Status: design, revision 2. Nothing in this document is implemented. Lines
shown as "expected" are what the design specifies; lines shown as "observed"
are copied from runs recorded in `not-chosen-marks-programs.md`. "Read" means read in the source
or the specification and not run.

## 1. Purpose

A tooling client verifies a source edit by parsing a unit before and after the
edit and comparing the written-reference record of the two parses: rows,
substitution keys and their places (spec/ast.md §18.14). When the edit removes
or adds an overload candidate that was viable but not chosen, the chosen
function is the same on both sides, and one side has substitutions that were
formed only while the losing candidate was considered. Today the record does
not say that, so the verifier has to refuse.

§18.14.14 already marks keys formed only for candidates that were *not viable*
(`discarded-only=`). This design

- gives every mark, the existing ones included, one meaning: the trial it
  names left nothing behind that the rest of the unit can observe
  (closedness, D6, D11, D12). The existing marks do not have that property
  today (observed: `m1e`, `h2ad`, `h1i`), so this part comes first;
- extends the marks to candidates that were viable and lost (part A);
- carries them through variable template and static data member initializers
  (part B).

The answer that must never be given is a mark on something whose formation can
change the program. Every rule below is chosen so that the failure of any
precondition yields no mark.

## 2. Terms

- **Trial**: the consideration of one candidate by one candidate set (the
  existing notion, §18.14.14 rule T). A function considered in its plain,
  reversed and rewritten forms has one trial per form.
- **Region** of a trial: everything semantic analysis does between the
  trial's begin and its end.
- **Selection**: one run of best-viable-function selection on a candidate set.
  A selection is **complete** when it finds a unique best viable function,
  usable or deleted, and no comparison used a tolerance that accepts an
  ambiguity as an extension (D2). The outcome of the perfect-match exit of
  two-phase resolution counts as complete under the condition of D3.
- **Lost trial**: a trial that pushed at least one viable candidate, on a set
  whose last selection was complete and chose a candidate of another trial
  (and, in a set resolved in two phases, whose candidate is not a perfect
  match: D3).
- **Candidate root**: a trial that is discarded (no candidate viable) or
  lost.
- **Tracked node**: something formed once per unit and reused, that the use
  graph has a node for, with every later reuse passing a recording call: a
  class definition, a function specialization's signature, the result
  recorded under a substitution key, a cached satisfaction (D11), and, after
  part B, the initializer of a variable template specialization or static
  data member. The implicit declaration of a special member is one only
  when the treatment of D6 is switched on.
- **Write channel**: one of the listed places through which a region can
  change state that outlives it without forming a tracked node (D6).
- **Open / closed**: a candidate root is open when its region used a write
  channel or it has an escape; otherwise it is closed. A **root** is a closed
  candidate root whose context is live. An open candidate root is a conduit,
  as a viable trial is today; a closed one whose context is dead is dead
  with its context and is not a root, as today.
- **Escape** of a candidate root: a tracked node first formed in its region
  (in the region of a trial nested in it included) that is live when open
  candidate roots are conduits (D11).
- **Dead / live**: the existing liveness of the use graph, computed with open
  candidate roots as conduits. A node is dead when nothing live uses it.
- **Live projection** of a record: the record without its dead items (§3.4).

## 3. The contract

### 3.1 What a mark says

A key carries a mark, naming up to 16 roots and counting the rest, when at
the end of the unit

1. the key is dead: every use of it is reached only from roots, and
2. every candidate root that reaches it is closed. This is checked over all
   of them, not over the 16 that are named, which is why a count is enough
   for the others.

The mark is `discarded-only=` when the key is also dead with every lost trial
taken as a conduit (today's rule), and `not-chosen=` otherwise. A
specialization carries a `dead-spec` line under the same two conditions
applied to its node (D8). An attachment of a live key is dead when its holder
is dead (§3.4); nothing is stored for it.

A key that would be marked if every candidate root were closed, and is not
because one is open, carries one `…-withheld=` line per open candidate root
that reaches it (D12, §5.3). A consumer treats a key with a withheld line as
a key with no mark.

Marks are decided at the end of the unit and at no earlier time. A key that
was formed for a losing candidate and is used by live code five thousand lines
later is live, and has no mark.

### 3.2 Guarantees

For a unit `U` and the set `R` of all its roots, let
`U\R` be the compilation of the same source in which each trial in `R` is
skipped (the candidate is not considered at that place).

- **G1 (same selections).** Every selection in `U\R` that exists in `U`
  chooses the same function. This is the pairwise property of the
  better-function relation: a unique best viable function stays the unique
  best when a worse viable candidate is taken out, and a candidate that is
  not viable takes part in no comparison. A selection accepted through a
  tolerance is outside that argument and is not complete (D2). A selection
  made by the perfect-match exit is outside it too and has its own argument
  (D3).
- **G2 (same live record).** The record of `U\R` is the live projection of
  the record of `U`: same rows, same keys with the same rows, flags and
  places, for everything not dead. One exception is stated at W5: the
  account of a live key that delegates to a dead key.
- **G3 (same program).** `U\R` and `U` have the same diagnostics, define the
  same entities with the same definitions and the same constant values, and
  emit the same definitions with the same linkage. This is what closedness
  is for: the region of a root wrote nothing through a write channel, and no
  tracked node first formed in it is used by anything that remains.
- **G4 (no mark is the safe answer).** Every precondition that cannot be
  established yields a live node, an open candidate root or a withheld mark,
  never a mark. A frame kind, a declaration or a queue that this design does
  not name falls on the open side by construction (D6).
- **G5 (existing output).** With the feature on, every line that today's
  record prints is printed byte-identically, except the `discarded-only=`
  lines of keys that an open candidate root reaches, which are replaced by
  withheld lines (D12). That exception is a correction: those marks do not
  hold today.
- **G6 (no cost when off).** A unit that does not record keys, or records
  them with marks off, builds no graph and runs none of the new code.

G1 is argued from the standard. G2 and G3 are obligations on the
implementation and are tested by the two-pass check (§9.1): compile `U`, then
compile again skipping the logged roots, and compare the record, the
diagnostics and the emitted object. The check can be run today for one trial
with a hand-written skip list: observed for `real`, `base` (objects equal)
and for `h1`, `h1d`, `h2a`, `h2b`, `m2`, `vconcept`, `vclass`, `vdmi`
(objects differ), which is the outcome G3 requires of each.

G3 is stated for the whole of `R`. A consumer that compares the live
projections of two units relies on it once per side; it does not need the two
sides to have the same roots.

### 3.3 What a mark does not say

- A mark speaks for the trial, not for the declaration. Removing a
  declaration can also change what name lookup finds elsewhere (a hidden
  name, a block-scope declaration that suppressed argument-dependent lookup,
  an `operator!=` that stops an `operator==` from being a rewrite target, a
  template candidate whose presence decides whether a set is resolved in two
  phases, D3). Those effects are in the rows concerned and stay the
  consumer's comparison.
- Marks, withheld lines, the root table, `dead-spec` and escape lines exist
  only in the parse that formed them. They are absent after a PCH snapshot
  is restored and in a module image; a consumer that needs them needs a
  fresh parse, or a fact carried by other means, which this design does not
  provide (D14).
- The escape rule does not ask whether the result could differ, or whether
  the program is well-formed. It protects the whole class of results whose
  first formation fixes them: programs that are ill-formed with no diagnostic
  required, and well-formed programs alike (a class specialization has one
  point of instantiation, and an enumerator initialized with
  `requires { sizeof(T); }` is an ordinary expression: observed, `h2a`,
  `vclass`; a lookup at the point of instantiation that finds a later
  internal-linkage declaration: observed, `h2b`, `vadl`).
- No mark is a statement about equality of two units. A consumer still
  compares outcomes.

### 3.4 How a verifier uses it

The verifier compares the live projections of the two records. The rule is the
same in both directions (a candidate lost by the edit, a candidate gained by
it), because each side's marks are decided from that side alone.

Dead items of one record:

- (W1) a key with a `discarded-only=` or `not-chosen=` mark;
- (W2) a specialization with a `dead-spec` line, and every row keyed by it;
- (W3) a row keyed by a template (a row with `made=` lines) all of whose
  makers are dead keys and that has no `unkeyed` mark. That mark is already
  in the record (§18.14.12: a row recorded by a scope that closed without a
  key, or with no key scope open, gets it; read as independent of whether
  the row also has makers, which a test of package 1 pins), so nothing is
  added for it;
- (W4) an attachment `(place, key)` whose place is `subst:K'` with `K'` dead,
  or `spec:` / `spec-entry:` in a specialization that is dead;
- (W5) a `delegation=` line of a live key that names a dead key (forcing
  program: `match`, §7.2). The counts of the live key are compared as they
  are: if the dead key's account had contributed to them they would differ
  between the sides, and that difference is not waivable.

**(a) A key present on one side only** is waivable exactly when it is dead on
that side (W1). Its rows go with it.

**(b) A key present on both sides.** Three cases:

- dead on both sides: it is in neither live projection; its rows and places
  may differ freely (each side's trial is independent of the other side);
- dead on one side, live on the other: it is in one live projection only, so
  it is a difference and is reported. Live code on one side uses what only a
  losing candidate used on the other, and that is a real change;
- live on both sides: the key's own rows and flags are compared in full and a
  difference is never waivable. Probe `m9c` forces this: the same key has
  different rows because its first formation moved. Its *places* may differ
  by dead attachments only (W4), and its delegations by W5. No mark is stored
  per place.

**Rows of a template that differ between the sides** (the row set under
`spec=<template>`) are compared row by row over live makers: a row counts on a
side when at least one of its makers is live or it has an `unkeyed` mark.
(Observed, probe `mk`: three keys, three `made=` lines for one row, the dead
key among them. No row of `real` has an `unkeyed` mark: observed.)

**A withheld line, an `escape` line and an open root are never waivable**, and
neither is a specialization whose definition was emitted on one side only. A
consumer that waives only what is dead and lists every waiver with its roots
is using the contract as intended.

## 4. Decisions

Each decision names the program that forces it. Probe names refer to
`not-chosen-marks-programs.md`.

### D1. A lost trial is a candidate root

Forcing program: `base`. Observed today, before the edit only: the keys
`alias:llvm::enable_if_t@9:41<true, void>` (placed at `written:operator@22:6`)
and `partial:llvm::enable_if@8:27<true, void>`, and the row
`9:81-9:85 … spec=llvm::enable_if_t@9:41` made by the first; no mark.
Observed: the object emitted with that trial skipped is byte-identical.

Expected, before the edit:

```
keys  key=alias:llvm::enable_if_t@9:41<true, void> not-chosen=candidate:llvm::json::operator<<(llvm::raw_ostream &, const llvm::json::Value &)@15:21 for=written:operator@22:6@22:6
keys  key=partial:llvm::enable_if@8:27<true, void> not-chosen=candidate:llvm::json::operator<<(llvm::raw_ostream &, const llvm::json::Value &)@15:21 for=written:operator@22:6@22:6
```

and nothing after the edit. The row is dead by W3.

These lines are expected when the root is closed. For `base` exactly as
written that depends on one rule of D6: `Value` declares no copy or move
constructor, and kiln declares the implicit ones when the constructors of a
class are first collected as candidates, which here is inside the losing
trial (read; D6, "special members declared on first need"). Under the default
rule the two keys carry `not-chosen-withheld=… reasons=untracked-decl`
instead; with implicit special members as tracked nodes they carry the lines
above. The reported class declares its own copy and move constructors and
destructor (read), so the reported case does not depend on this.

### D2. Only a complete selection makes a trial lost

Forcing program: `amb` (observed: exit status 0 before the edit, 1 after, with
clang 19 and 22). The call inside a requirement is ambiguous between two
viable candidates; removing one makes it succeed. Both keys formed for the
removed candidate must stay unmarked. Expected: no `not-chosen` line.

A selection that finds no viable function has no viable trial, so nothing
changes for it. A selection that finds a deleted best function is complete:
the deleted function is the unique best with or without the loser.

A selection that is accepted only by an extension is **not** complete.
Forcing program: `rev` (observed with clang 19, clang 22, g++ and kiln: the
call `a == b` on a class whose `operator==` is not `const` compiles with the
warning that the standard considers it ambiguous, and chooses the plain
form). The winner there is not better than its own reversed form; G1's
argument does not apply. Rule: the pairwise comparison records on the set
that it took a tolerance arm, and such a set has no lost trial. The arms that
exist today are the reversed-operator tolerance and the ranking of an
ill-formed string-literal conversion, both in `overload/best.rs` (`better`);
the diagnostic of the first is issued after the selection, outside every
trial, in `overload/oper.rs` (read).

### D3. The decision is taken at the end of the set, from its last selection

A set can be selected more than once (a second run to gather notes, a run
after deferred template candidates are injected). So:

- every exit of resolution that yields a selection records its outcome on the
  set;
- viable trials stay pending on the set until the set is ended; then each is
  lost (last outcome complete, winner in another trial, trial ended before
  that selection) or a conduit of its parent;
- a trial that ends after the last selection, and a set that is never ended,
  give conduits.

**The perfect-match exit of two-phase resolution is not the full comparison,
and does not choose what the full comparison would.** Forcing programs `sc1`,
`sc2` (observed): with `void f(int); void f(const int &);` and a function
template `f` in the set, the call `f(1)` is accepted by kiln at its default
compatibility level and at level 22, and is rejected as ambiguous by kiln at
level 19, by clang 19, clang 22 and g++. The exit returns the only candidate
whose conversions are all perfect, although another viable candidate is as
good by the standard's relation. G1's pairwise argument therefore does not
cover an outcome of this exit.

What covers it is another argument. Which exit a set takes, and what the
perfect-match exit returns, are decided from three things only: the
candidates that are perfect matches, the list of deferred templates, and a
flag set when certain templates are added (read: `resolve_set` and
`perfect_viable` in `overload/defer.rs`; the flag is set in
`overload/ics.rs` and `class/ctor_select.rs` before the template's trial). A
skipped trial leaves a candidate that is not viable, which is not a perfect
match, and changes neither the list nor the flag. So when a candidate that is
not a perfect match is skipped, the set takes the same exit; at the
perfect-match exit it returns the same candidate, and at the full exit G1
applies. Rule:

- in a set resolved in two phases, a viable trial whose candidate is a
  perfect match is never lost (it is a conduit);
- every other viable trial is lost when the last outcome is complete,
  whichever exit produced it.

The alternative, to give the perfect-match exit no lost trials at all, was
weighed and is the fallback if the argument above is not accepted. Its cost
is the reported case: at the default compatibility level the reported call
takes this exit (observed on `real`: at level 19 the call statement forms one
more key, the deduction of a template `operator<<` that the exit never
deduces at the default level). `sc4` is a small program of that shape
(observed: same record and same result at both levels).

Whether kiln's exit should accept `sc1` at all is a question about kiln's
agreement with clang 22 and is reported, not decided, here. It has one
consequence for a consumer, stated in §3.3: a template declaration that is
never deduced has no trial, and its presence alone can decide the exit.

Deferring the conduit edge from the end of the trial to the end of the set
does not change today's marks: liveness only grows, and is read only at the
end of the unit.

### D4. A lost trial that is not a root is a conduit, not live

Forcing program: `real`. Before the edit, four keys
`deduce:llvm::json::Value::Value(…)#default1/e0` are marked today with the
*inner* constructor candidates as roots, and the context of those roots is the
outer candidate's trial, which is viable. If a pending or undecided outer
trial were made live unconditionally, nothing would change here; if it were
made dead unconditionally, the inner trials would stop being roots. A conduit
keeps both the existing marks and the nesting rule: an inner lost or discarded
trial under a dead outer trial is dead with it and is not a root.

### D5. Two levels, so that existing lines do not move

Forcing program: `real`, the same four keys: they must keep their lines,

```
keys  key=deduce:llvm::json::Value::Value(…)#default1/e0 discarded-only=candidate:llvm::json::Value::Value(…)@JSON.h:340:3 for=written:operator@7:6@?
```

although, once the outer candidate's trial is a root, the outer candidate is
the outermost reason they are dead.

Level 0 takes every lost trial as a conduit, as today. It yields the
`discarded-only` marks. Level 1 removes the conduit edge of each closed lost
trial. A key that is dead at level 1 and live at level 0 gets the
`not-chosen` mark; a key marked at level 0 gets nothing more.

### D6. A candidate root is a root only if it is closed; the default is open

The rule is not a list of frames and events that open a root. It is the
other way round: a region may form tracked nodes, and anything else it does
through a write channel opens the root. Every channel is one function, or one
set of functions that a lint already holds together, so "anything else" has a
place where it is enforced.

| channel | rule | where it is enforced | reason |
|---|---|---|---|
| instantiation frames | a frame pushed in the region opens the root unless its kind is tracked (below). The test is the default arm of a match on the kind, so a kind added later is untracked | `push_inst_frame` (`templ/stack.rs`), which is the only way a frame is pushed, into `dm_frame_pushed_in_trial` (`discard_marks.rs`), whose default arm already makes the frame's content live | `untracked-frame:<kind>` |
| declarations | a declaration created in the region opens the root unless it is created inside the bracket of a tracked node that owns it, or is the specialization declaration that a tracked node stands for | the length of the declaration arena (`ast.decls`) read at trial begin and end and at each tracked bracket; the difference that no bracket accounts for is untracked | `untracked-decl` |
| scopes that outlive the region | a declaration bound into a namespace or into a class that was complete before the region, or linked into a redeclaration chain that has a declaration outside the owning node, opens the root (D10) | the binding of an instantiated friend (`class/friend.rs`: `instantiate_friend_spec`, `write_friend_binding`) and the redeclaration index (`overload/redecl_index.rs`, `overload/redecl.rs`) | `scope-decl` |
| deferred work | anything queued in the region for later (a pending instantiation, an explicit instantiation, a delayed diagnostic) opens the root, so nothing the region started runs after it | `queue_instantiation`, `queue_explicit_instantiation` (`templ/pending.rs`) and the one direct push in `templ/class.rs`; to become one function | `queued` |
| use marking | setting the used flag of any declaration, or noting an odr-use of a variable, opens the root: not only what is scheduled for emission | `mark_used_on` (`odr_uses.rs`), which a lint keeps the only writer of the flag | `odr-use` |
| diagnostics | any diagnostic that reaches the engine in the region opens the root: errors and warnings, counted before warning options are applied so that marks do not depend on them. A diagnostic that substitution failure absorbs is the mechanism of non-viability and does not count | a counter read at trial begin and end; the engine has error and warning counts today (`DiagEngine::error_count`, `warning_count`), the count before mapping is to be added | `diagnostic` |
| constant evaluation | an evaluation in the region whose callbacks into semantic analysis do anything but form a tracked node opens the root (D9) | `Sema::with_oven` (`oven_bridge.rs`), the only door to the evaluator | `evaluator-callback` |
| pragma state | any change opens the root | the epoch that `Sema::ambient_mut` already advances | `ambient` |
| built-in candidates | a non-member, non-template operator function without a parameter of class type can suppress a built-in candidate with the same parameter list, so skipping its trial is not its absence | at the trial | `hides-builtin` |

Tracked frame kinds, each with its reason:

- class definitions and member classes: an entity node (existing);
- deduced, explicit and prior argument substitution, default template
  arguments, partial specialization deduction, alias templates: they form
  specialization declarations and keys, which are nodes, or nothing;
- constraint checks, concept checks, constraint substitution and requirement
  instantiation: only together with the satisfaction node of D11. Without it
  they are untracked: a cached satisfaction that has no key is invisible to
  the graph (observed, `vconcept`: exit status 0 before the edit, 1 after;
  the two records have no key at all and no differing line);
- after part B, variable template and static data member initializers.

Everything else is untracked, including: function bodies and member function
bodies (also when instantiated for a deduced return type or for constant
evaluation), exception specifications, default arguments and their checking,
default member initializers, member enumerations, deduction guide building,
lambda substitution, structured binding initializers, partial ordering of
template template parameters, annotations, and every kind this list does not
name.

What the named gaps come to under these rules (read; nothing is built):

- special members declared on first need: kiln declares the implicit default,
  copy and move constructors of a class when its constructors are first
  collected as candidates (`add_ctor_candidates_ex`, `overload/ics.rs`, which
  calls `ensure_implicit`, `class/special/implicit.rs`), the assignment
  operators and the destructor at the first lookup that could find them.
  For a class that declares none of its own, the first such collection is
  often inside a trial: a candidate with a parameter of that class type is
  enough. So this is not a rare event, and there is no unstated exemption:
  under the default rule it is `untracked-decl` and the root is open. One
  case is owned and does not open it: a member implicitly declared for a
  class whose definition was first formed in the same region belongs to
  that class's node, and is dead or an escape with it.
  The treatment that closes such roots is to make the implicit declaration
  of one special member of one class a tracked node: formed where it is
  declared (`declare_implicit`), used at every request for it
  (`ensure_implicit` and the lookups by name that call it), with the escape
  rule as for any node. Two things carry it: the members whose form depends
  on overload resolution are declared when the class is completed and never
  on first need (read: the `eager` conditions where a class is finished;
  observed, `lz`: exit status 1 on both sides with clang 19, clang 22, g++
  and kiln), and every reader of a class's special members goes through a
  request. The second is an audit, and one effect is known to need it: the
  order in which members were declared is visible to anything that
  enumerates the members of a class. The treatment is specified here and is
  switched on only after the report of package 1 (§9.2);
- implicit deduction guides: an untracked frame (`BuildingDeductionGuides`,
  `templ/ctad.rs`). Probe `dg` shows why the rule is needed in general: a
  losing candidate that performs class template argument deduction on a
  class template that is declared and not yet defined makes clang 19, clang
  22 and g++ reject a later use of the defined template (observed: compile
  error before the edit, exit status 3 after). Kiln accepts both sides
  (observed), so the effect is not kiln's today; the frame stays untracked;
- member enumerations: an untracked frame. Nested member classes: entity
  nodes, with the escape rule;
- closure types: `untracked-decl` when the lambda is in the region itself,
  owned by the node when it is inside a tracked bracket. Call operators of
  generic lambdas: untracked frames;
- work queued for the end of the unit and diagnostics that appear later:
  nothing can be queued from a closed region (`queued`), so a later
  diagnostic caused by a region has to come through a declaration it bound
  (`scope-decl`; observed, `h1b`: an error at a later definition, before the
  edit only) or through a tracked node it formed, which is then an escape;
- a selection's own diagnostics are outside every region; D2 covers them.

**What "any write" can and cannot mean.** Kiln has no write barrier over the
state of semantic analysis: the analysis object has 347 fields, of which
about 140 are hash tables in two files alone, and most have no single writer.
The table above is therefore a closed inventory, not a mechanical guarantee.
It is strong where a channel is one function (frames, the used flag, the
evaluator door, the satisfaction cache, the pragma epoch) or a counter that
cannot be bypassed (the declaration arena, the diagnostic count), and it is
an audit where it is not: a memo table that is written in a region, is not
under a tracked node and is not behind one of these channels would be
missed. Three things stand against that, and all three are part of the first
package: (1) a classification of every table of the analysis object as never
written in a region, written only under a tracked node, a pure function of
its inputs (with the argument), or behind a channel, held by a lint that
fails on a field that is not classified; (2) the two-pass check, which
compares records, diagnostics and emitted objects and has no knowledge of the
inventory; (3) one mutant per channel.

One memo is exempt by argument: the layout of a complete class is computed on
first need, from the definition alone, forms no declaration and emits
nothing; a condition such as `sizeof(T) == 1` in a losing candidate computes
it in almost every region. Its diagnostics, if any, are caught by the
diagnostic channel.

Closedness applies to every candidate root, discarded ones included (D12).

### D7. A variable initializer is a tracked node (part B)

Forcing program: `c11c`. Observed today, before the edit only: four keys, two
of them (`var-init:llvm::inner_v@13:42<unsigned char>`,
`base-clause:llvm::trait@12:27<unsigned char>`) placed inside specializations
that only the losing candidate instantiates
(`place=spec-entry:expr@14:52 in=llvm::outer_v<unsigned char>@14:42`). The
discarded twin `c11d` shows the limit as it stands: two keys marked, the two
formed inside the initializer unmarked.

The initializer of a variable template specialization, and of a static data
member of a class template specialization, becomes an entity of the graph
(third kind beside the class definition and the function specialization's
signature):

- its instantiation is an entity bracket: the context inside is the entity's
  node, and the frame is no longer an untracked frame;
- every reference to the specialization is a use from the referencing
  context, at the time the reference is formed;
- a scope inside the bracket that closes without a key is a conduit of the
  entity, not live;
- scheduling its definition for emission is `odr-use` (D6).

Expected for `c11c`, before the edit, with `ROOT` =
`candidate:llvm::json::operator<<(llvm::raw_ostream &, const llvm::json::Value &)@19:21 for=written:operator@26:6@26:6`:

```
keys  key=alias:llvm::enable_if_t@9:41<true, void> not-chosen=ROOT
keys  key=partial:llvm::enable_if@8:27<true, void> not-chosen=ROOT
keys  key=var-init:llvm::inner_v@13:42<unsigned char> not-chosen=ROOT
keys  key=base-clause:llvm::trait@12:27<unsigned char> not-chosen=ROOT
```

Before part B all four are withheld with
`reasons=untracked-frame:VarTemplateInit`.

### D8. Dead specializations are recorded

Forcing programs: `c11`, `c11c`, `real`. Rows keyed by a specialization
(`spec=llvm::outer_v<unsigned char>@14:42`, and in `real` 21 rows keyed by 13
specializations and one template, observed) are on one side only and have no
key to carry a mark.

Every entity node that is dead under closed roots is listed:

```
dead-spec  spec=llvm::outer_v<unsigned char>@14:42 part=initializer not-chosen=ROOT
dead-spec  spec=llvm::inner_v<unsigned char>@13:42 part=initializer not-chosen=ROOT
dead-spec  spec=llvm::trait<unsigned char>@12:27 part=definition not-chosen=ROOT
```

`part` is `definition`, `signature` or `initializer`. A dead specialization
under a closed root has no part that was formed for live code, so every row
keyed by it is dead (W2). A consumer that does not treat a one-sided
specialization as a finding does not need the table to waive; it is recorded
all the same, as an independent list against which waivers can be checked.

### D9. Constant evaluation stays a live boundary

Today the context is live whenever the evaluator has re-entered semantic
analysis. A broader variant was considered: charge everything done under an
evaluation to the context that requested it. It is not adopted, for three
reasons, the first two with programs:

- emission: in `em` the discarded candidate's condition odr-uses a variable
  template specialization whose initializer has a side effect at program
  start (observed: exit status 21 before the edit, 20 after). Observed today:
  the keys formed in that initializer are unmarked. Under the broad variant
  together with D7 they are reached only from the trial and would be marked;
- memoized values: `m1`, `m3`. The value is read later by live code;
- callbacks with state: the evaluator's callbacks include completing a class
  on request, defining a defaulted comparison, and reflection operations
  that define an aggregate or substitute. Charged to a dead requester, a
  class completed that way would be dead while the program has it. This was
  read from the callback list, not run.

The rule adopted is narrow:

- under an evaluation, uses stay live (nothing used from inside an
  evaluation is ever marked for that use);
- the *formation* of a tracked node under an evaluation is charged, for
  escape accounting only, to the context that requested the evaluation; so a
  node formed there for a losing candidate and used later is an escape and
  opens the root;
- any other callback under a trial opens the root (`evaluator-callback`).

This is sound and may be too strict for initializers that the evaluator
instantiates on demand: such a root is always open. Package 5 (§9) relaxes
exactly that case, under a stated invariant, and only if measurement shows it
is needed.

### D10. A declaration bound outside its owner opens the root

Forcing programs, all observed with clang 19, clang 22 and g++, and with the
object kiln itself emits where stated:

| probe | what the class instantiated only for the candidate declares | before the edit | after |
|---|---|---|---|
| `f1` | a friend definition that a later call finds | exit 12 | exit 2 |
| `h1`, `f1inl` | `friend inline int g(X);`, and `g` is defined later without `inline` | no symbol for `g` (kiln too) | `T llvm::g(llvm::X)` |
| `h1d` | the same friend with `__attribute__((weak))` | `W llvm::g(llvm::X)` (kiln too) | `T` |
| `h1b` | `friend int g(X);`, and `g` is defined later as `constexpr` | compile error at the definition (kiln too) | exit 2 |
| `h1h` | `friend int g(X);` as the only declaration before `int llvm::g(llvm::X) { … }` | exit 2 | compile error (kiln too) |
| `h1i` | `h1` with a candidate that is not viable | no symbol | `T`; today both differing keys carry `discarded-only=` |
| `h1c` | a friend definition with a default argument that no lookup reaches | exit 27 | exit 27 |
| `h1e` | a friend definition with `__attribute__((used))` | no symbol | no symbol |
| `h1g` | `friend struct Inj;`, and `Inj` is defined later | exit 6, same symbols | the same |
| `h1j` | `h1` with `g` declared before the class template | clang: `T`; g++, kiln: no symbol | clang, g++: `T`; kiln: no symbol |

In `h1`, `h1d`, `h1b`, `h1h` and `h1i` nothing refers to the friend: the
later definition merges with it. So a rule that counts only a reference to
what a dead class declared as a use of the class is not enough.

Two rules were considered:

- (i) a redeclaration or definition that merges with a declaration made by a
  dead class, and any lookup result set that contains such a declaration, is
  a use of the owner. It is sound for every variant above, by reading: in the
  five that differ, a later declaration merges; in `f1` a lookup set contains
  the friend; in `h1c`, `h1e`, `h1g` nothing does and nothing differs. It
  needs a hook in every lookup that can return a hidden friend and in every
  redeclaration merge, and its soundness is the completeness of that set of
  hooks;
- (ii) the blanket: binding the declaration opens the root (`scope-decl`,
  D6). It is sound for every variant with one hook at the binding, and it
  also opens the roots of `h1c`, `h1e` and `h1g`, where nothing differs.

**Adopted: (ii).** Its cost is the roots whose region instantiates a class
template with a friend declaration and whose friend nobody touches later. For
`real` that is none: the 13 specializations first formed for the losing
candidate are two function specializations, eight type-trait classes and
three variable templates, and the library header that defines the classes
contains no friend declaration (observed). For
losers that instantiate containers, iterators or smart pointers it will be
most roots; the census line `census-open-roots:scope-decl` measures it, and
(i) is kept as a later relaxation (package 4) to be taken only on that
evidence. A narrower exemption inside (ii), for a friend class declaration
that names a class declared before the region, is plausible (observed: `h1g`
shows no effect) and is not assumed.

Since the root is open, the keys of `f1` and `h1i` that carry
`discarded-only=` today lose it (D12).

A separate observation, outside this design, which also explains kiln's
column for `h1j`: for
`int g(X); template <int M> struct W { friend inline int g(X); }; int g(X) { return 5; }`
with `W` never instantiated, kiln emits no definition of `g`, where clang 19,
clang 22 and g++ emit `T g(X)` (observed, probe `fr_inline`).

### D11. Escapes: what they are, and that they are recorded

Forcing programs (all observed, exit status 0 before the edit and 1 after
with clang 19 and 22, and for a program built by kiln itself):

- `m2`, and the ten shapes of the same program in which the result fixed at
  first formation is a concept's satisfaction, a class's enumerator, a static
  data member, a function body, an exception specification, a default
  argument, a default member initializer, a deduced return type, a lambda,
  and a lookup at the point of instantiation (`vconcept`, `vclass`, `vsmem`,
  `vfn`, `vnoex`, `vdefarg`, `vdmi`, `vauto`, `vlambda`, `vadl`; g++ agrees
  on nine and gives 1 on both sides for `vdefarg`);
- `h2a`, `h2b`: the class and lookup shapes with a key formed for the
  candidate, and `h2ad`, `h2bd`: their twins with a candidate that is not
  viable.

In none of them does the record of the losing side say where the result was
first formed. In `m2` and `vconcept` the two records have no differing line
at all; in eight of the other shapes the only difference is one or two rows
keyed by the losing constructor's specialization; in `vadl`, `h2b`, `h2bd` a
row of a specialization that both sides have also differs in its target (a
finding by itself, like `m9c`).

Definition. A tracked node records the innermost trial that was open when it
was first formed; it was then first formed in the region of that trial and of
every trial that encloses it. At the end of the unit:

1. every candidate root whose region used a write channel is open;
2. liveness is propagated with open candidate roots as conduits;
3. a node that is live and was first formed in the region of a candidate root
   that is not open is an escape of that root, and opens it; propagation
   continues from there;
4. this ends when nothing changes. Each candidate root opens at most once and
   each node becomes live at most once, so it is one worklist pass and needs
   no bound on rounds.

Step 3 uses "live with open roots as conduits", not "used by live code": a
node first formed for one candidate and used again by another candidate that
stays in the compilation would be formed at another time once the first is
skipped, and that other candidate's trial could then go differently.

A candidate at several calls is the ordinary case and is not hurt by this: the
first call's trial forms the shared results, the later calls' trials reuse
them, and while all of them are closed all of them are roots and the shared
results are dead.

The satisfaction cache gets a node: formed where the cache is filled, used
where it is hit. Both are in one function (`query_sat_cached`,
`templ/concepts/sat_cache.rs`), which is the only site that reads or fills
the cache. This is a new node kind without a key; it exists so that
`vconcept` is an escape.

Which rule opens the root in each of the ten shapes (read from the frame
kinds; not observed, since nothing is built): `vconcept` the satisfaction
node; `vclass`, `vadl` the class definition; `vsmem` and `vlambda` the static
data member's initializer (an untracked frame until part B, an escape after);
`vfn`, `vauto` the function body; `vnoex` the exception specification;
`vdefarg` the default argument; `vdmi` the default member initializer.

Every escape of every open candidate root is listed, also when the root was
already open for another reason (D15):

```
escape  first-formed-for=candidate:llvm::json::operator<<(…)@… for=written:operator@…@… spec=llvm::Probe<llvm::Fwd>@12:27 part=definition used-by=live
```

Expected for `m2`, `vclass` and `h2a`: such a line before the edit, none
after. An escape line is never dead and never waivable.

### D12. Existing `discarded-only` marks follow the same rule

The marks that kiln emits today are not sound for a consumer that waives on
them alone. Observed:

- `m1e`: exit status 0 before the edit, 1 after; every record line that
  differs carries a `discarded-only=` mark or is a row made by a marked key;
- `h2ad`: the same with a class enumerator; every differing key line belongs
  to a marked key, and nothing in the record differs for `Probe<Fwd>`;
- `h1i`: no symbol for `g` before the edit, `T llvm::g(llvm::X)` after; both
  differing keys are marked;
- `f1`: exit status 12 before, 2 after; four marked keys.

Rule: a discarded trial is a candidate root like a lost one. When it is open
it is a conduit, its keys are live, and each key that today's rule would mark
gets, instead of its `discarded-only=` line for that root,

```
keys  key=<key> discarded-only-withheld=candidate:…@… for=…@… reasons=escape
```

This changes existing output for exactly the roots that are open. It is the
first package (§9.2), because it corrects a record that exists, and part A
adds a second kind of mark that must mean the same thing from its first day.

### D13. Work done by the selection itself is live; forms

Forcing program: `t1` (observed). A candidate that loses by partial ordering
and a reversed operator candidate leave no key. A candidate that loses by
constraint subsumption leaves the key `sat:lib::g@7:21<lib::X>`, formed in
its own trial while its constraints were checked; expected:
`not-chosen=candidate:lib::g@7:21 for=written:expr@11:56@11:56`.

Anything formed while candidates are compared (partial ordering,
subsumption) is formed in the selection's context, not in a trial, and has
that context's liveness.

A root records the candidate's form (plain, reversed, rewritten, rewritten
and reversed), because one function can win in one form and lose in another
at the same place. The identity that the two-pass check logs for a trial
gains the form as well: today the plain and the reversed trial of one
function have the same identity (observed, `rev`: one line for two forms).

The *chosen* candidate's form is already on its row: an operator row prints
`rewritten` and `reversed`, and a built-in winner prints `-> (builtin)` and
`how=builtin` (observed, `rw`). Nothing is added for it.

### D14. Snapshots and module images carry nothing

A PCH snapshot and a module image carry no graph, no marks, no root table, no
`dead-spec` and no escape lines; that is today's rule and it does not change.
In a unit that consumes one:

- keys, specializations and cache entries that come from the prefix or the
  image have no node; a use of one is a use of something formed before the
  unit, live, and never an escape;
- a trial in the consuming unit is handled as in any unit;
- a trial that ran in the prefix or in the image has no record at all, so
  every root there is withheld in the strongest sense: its keys are
  unmarked, and a consumer sees an unexplained difference and refuses;
- after a snapshot is restored the marks of the parse that wrote it are
  gone (§3.3).

Formats: no change to the snapshot `FORMAT_VERSION` or the module
`IMAGE_VERSION` (§5.5). A test asserts that the bytes of a snapshot and of an
image are identical with the feature on and off.

### D15. Every reason and every escape is recorded

A root's state is not one reason. For each candidate root that reaches a key
or a specialization, or has an escape, the record holds

- its state, closed or open;
- the set of all reasons that apply (one bit per channel of D6, plus
  `escape`), and for each reason the first declaration it concerned;
- every escape, with the node, the part, and whether it is used by live code
  or through another open root. Escapes are listed up to 64 per root; beyond
  that a count is recorded, and the cap is printed as a cap
  (`escapes-more=<n>`), so a reader can tell a complete list from a cut one.

The purpose is that a consumer can later decide to accept an open root whose
only reason is escapes that both sides have with equal content. That decision
is not part of this design, and two limits on it are stated here: it applies
only when the reason set is exactly `escape`, and an escape of the
satisfaction kind has no content in the record to compare.

## 5. What is recorded

### 5.1 In the record (`kiln_ast::written_refs`), not carried

| item | shape | bytes | package |
|---|---|---|---|
| root kind, form, state, reasons | `kind: u8` (discarded, not-chosen), `form: u8`, `state: u8`, `reasons: u16` in `DiscardTrial` | 5 per listed root | 1 (state, reasons), 2 (kind, form) |
| `withheld` | `Vec<(SubstKeyId, DiscardTrialId)>`, up to 16 open roots per key, and `withheld_more: Vec<(SubstKeyId, u32)>` | 8 per named open root of a key | 1 |
| `reason_detail` | `Vec<(DiscardTrialId, reason: u8, DeclId)>`, first occurrence of each reason | 12 per reason of an open root, at most 10 per root | 1 |
| `escapes` | `Vec<(DiscardTrialId, node, part: u8, via: Option<DiscardTrialId>)>`, node a declaration, a key or a cache entry; up to 64 per root, and `escapes_more: Vec<(DiscardTrialId, u32)>` | 20 per escape | 1 |
| `not_chosen` | `Vec<(SubstKeyId, DiscardTrialId)>`, up to 16 per key, and `not_chosen_more: Vec<(SubstKeyId, u32)>` | 8 per named root of a marked key | 2 |
| `dead_specs` | `Vec<(DeclId, part: u8, DiscardTrialId)>`, first root only | 12 per dead specialization | 3 |

The existing `trials`, `marks`, `more` and `unplaced` fields keep their
meaning; `marks` no longer holds the pairs of open roots. New accessors return
the new tables. Key bytes, key ids, row bytes, roles and membership are
untouched. The `unkeyed` mark of a template-keyed row and the `rewritten`,
`reversed` and built-in flags of a row exist already (§3.4, D13).

Bound on the state: the escapes of a unit are at most its tracked nodes
formed in regions, each listed once per open root on its formation chain; the
cap of 64 bounds a root, and the count beyond it is recorded.

### 5.2 In the use graph (`kiln_sema::discard_marks`), freed at end of unit

- trial: `reasons: u16`, `form: u8`, flags (lost, ended-after-selection), and
  two counters read at begin (declarations, diagnostics): 16 bytes;
- candidate set: the pending viable trials (a `u32` each, in a vector that is
  pooled with the set), the last selection's outcome and whether a tolerance
  arm was taken;
- node: `former: u32`, the innermost trial open when the node was first
  formed (none when no trial was open);
- one node per satisfaction cache entry filled while a graph exists, and,
  with the treatment of D6 on, one per implicitly declared special member.

### 5.3 Dump

New line kinds, printed under the existing keys dump:

```
keys  key=<key> not-chosen=candidate:<designator>@<pos>[ form=<form>] for=<place>@<pos>[ more=<n>]
keys  key=<key> discarded-only-withheld=candidate:<designator>@<pos> for=<place>@<pos> reasons=<r,…>[ more=<n>]
keys  key=<key> not-chosen-withheld=candidate:<designator>@<pos>[ form=<form>] for=<place>@<pos> reasons=<r,…>[ more=<n>]
root  candidate:<designator>@<pos>[ form=<form>] for=<place>@<pos> kind=discarded|not-chosen state=closed|open[ reasons=<r,…>][ escapes=<n>][ escapes-more=<n>]
escape  first-formed-for=candidate:<designator>@<pos> for=<place>@<pos> spec=<specialization>@<pos> part=<part>|key=<key>|sat=<declaration><arguments> used-by=live|root:candidate:<designator>@<pos>
dead-spec  spec=<specialization>@<pos> part=<part> discarded-only|not-chosen=candidate:… for=…
census-roots:closed / census-open-roots:<reason> / census-not-chosen-keys / census-withheld-keys / census-dead-specs / census-escapes
```

Withheld lines, defined:

- a key gets withheld lines when it is live at the end of the unit and would
  be dead if every candidate root were closed;
- it gets one line per open candidate root that reaches it in that second
  sense, up to 16, then `more=<n>`;
- the word is the kind of the root named: `discarded-only-withheld=` for a
  trial that was not viable, `not-chosen-withheld=` for a lost trial;
- `reasons=` is the full reason set of that root;
- a key reached by one closed root and one open root is live: it has no mark,
  and its withheld line names the open root only. The closed root is in the
  root table.

`root` lines are printed for the roots that a mark, a withheld line, a
`dead-spec` line or an escape line names. Existing lines are byte-identical
once the new line kinds are stripped, except as stated in G5.

### 5.4 Cost

- Off: nothing. Every hook is behind the test that guards today's hooks.
- Per trial: constant (two counter reads at begin and end, one flag word).
  Per set: one pass over its viable trials when it ends, with the
  perfect-match test (a read of conversion sequences the set holds) for the
  viable trials of a two-phase set.
- Per channel event: one test of whether a trial is open, then an `or` into
  the flag words of the open trials (the trial stack is as deep as the
  nesting of selections).
- Per satisfaction cache miss and hit: one node, one edge.
- Per variable initializer (part B): one node at first formation, one edge
  per reference (today these references already pass a recording call).
- End of unit: three propagations over the graph (as if all candidate roots
  were closed, for the withheld lines; the fixpoint of D11, which is level
  1; level 0), each linear in nodes and edges, and one pass over the nodes
  for escapes.
- Record: for `real` (3488 keys, 16 of them on one side) the new tables hold
  about 11 key marks, 13 dead specializations and one root, under 1 KiB. Not
  measured; computed from the dump.

Time was not measured, since nothing is built. The existing figure of about
19 us per committed key (§18.14.7) is the budget to hold; each package
reports the measured change on the existing benchmark units.

### 5.5 Formats

No format changes. The record's mark tables are not part of a snapshot or an
image today (`DiscardMarks` is not carried), and every table added here is of
that kind. Nothing is added to a row or a key. The log that the two-pass
check writes gains the candidate's form in the identity (D13); it is a test
file, not a carried format.

## 6. Hazards

"Observed" entries are runs recorded in `not-chosen-marks-programs.md`. Program result is the
exit status of the linked program before and after the edit, the same with
clang 19 and clang 22 in every row unless stated. Kiln parses every probe
whose two sides compile.

| hazard | program | result | kiln's record today | under this design |
|---|---|---|---|---|
| viable loser, no other effect | `base` | 2 / 2 | 2 keys before only, unmarked | both `not-chosen` when the root is closed (D1) |
| loser reads variable templates | `c11`, `c11c` | 2 / 2 | 4 keys before only, unmarked | all marked after D7; withheld before |
| specialization first formed for the loser, later needed live | `m1`, `m3` | 0 / 1 | 2 keys before only, unmarked; no line for the variable | open root: untracked frame, then escape |
| the same, no key formed for the loser | `m2` and ten shapes | 0 / 1 | records equal up to the moved name, or one specialization-keyed row | open root; escape line (D11) |
| the same, well-formed, class enumerator and lookup at the point of instantiation | `h2a`, `h2b` | 0 / 1 | 2 keys before only, unmarked | open root; escape line |
| the same, discarded candidate | `m1e`, `h2ad`, `h2bd` | 0 / 1 | every differing key marked | marks withheld (D12); escape line |
| point of instantiation moves, partial specialization | `m9c` | 0 / 1 | unmarked differing rows of a two-sided key | stays a finding (§3.4 b) |
| friend defined by a class instantiated only for the loser | `f1` | 12 / 2 | class's keys marked `discarded-only` | open root: `scope-decl` (D10) |
| friend declaration changes a later definition | `h1`, `h1d`, `h1i` | symbols differ | 2 keys before only; marked in `h1i` | open root: `scope-decl` |
| friend declaration makes a later definition an error, or valid | `h1b`, `h1h` | one side does not compile | kiln agrees on both | open root: `scope-decl` |
| object registered by a static initializer; definition emitted | `em` | 21 / 20 | initializer keys unmarked | open root: `odr-use`, `queued` |
| selection that does not complete | `amb` | 0 / 1 | 2 keys before only, unmarked | no lost trial (D2) |
| selection accepted by an extension | `rev` | 2, with a warning | one trial identity for two forms | no lost trial (D2) |
| exit that skips the full comparison | `sc1`, `sc2` | kiln accepts, clang 22 and g++ reject | n/a | a perfect-match candidate is never lost (D3) |
| deduction guides formed for a template not yet defined | `dg` | clang, g++: error / 3; kiln: 3 / 3 | n/a | open root: untracked frame |
| special member declared on first need | `lz` | 1 / 1 | n/a | open root: `untracked-decl`, or a tracked node (D6); no effect observed |
| loser by subsumption, by partial ordering, reversed operator | `t1` | not linked | 1 key for the subsumption loser, none for the others | `not-chosen` (D13) |
| nested selections | `real` | not linked | inner discarded roots marked | lines unchanged (D4, D5) |
| which results are memoized | `memo` | n/a | first result kept for alias, concept, variable, class | all are tracked nodes or untracked frames |
| never-viable candidate inside a partial specialization match | `match` | 7 / 7 | key marked; a delegation line differs | W5 (§7.2) |

Hazards settled by reading, not by a run:

- **When a mark is final**: at the end of the unit only (§3.1).
- **Implicit definitions emitted** (a special member defined because the
  loser's conversion needed it): an untracked frame and `odr-use`; the root
  is open. A definition present on one side only is never dead under any
  rule here.
- **Explicit or partial specialization chosen differently after the edit**:
  the key or the row target differs on a live key; a finding (`m9c`).
- **Deleted function chosen**: complete (D2). **Ambiguity**: not complete.
  **Selection in a substitution-failure context**: complete or not by the
  same test; its trials have the liveness of that context.
- **Rewritten candidates**: one trial per form, form recorded (D13).
- **Rollback**: the graph already forgets by going live; pending trials of a
  rolled-back set become conduits.

## 7. Coverage

### 7.1 The reported differences

The reported unit has 14 one-sided differences (13 substitutions whose
membership is "in the outcome" and one row of a template) and 2 templates
whose rows differ between the sides. The replica `real` has the same shape.
Measured on it with today's binary, by skipping the one lost trial with a
hand-written skip list and by cutting the unit with a fatal error before and
after the call statement (observed; commands in `not-chosen-marks-programs.md`):

- with the trial skipped, the unit has 3472 keys, exactly the keys of the
  unit after the edit; 16 keys and 33 row lines exist only with the trial
  (21 keyed by a specialization or a template, 12 by a key); no line exists
  only without it; the emitted object is byte-identical, and
  neither compilation has a diagnostic;
- the call statement forms 16 keys and 13 specializations that have rows. All
  16 keys are the one-sided ones. With the trial skipped the statement forms
  none, and none of the 16 keys or 13 specializations appears anywhere in the
  rest of the unit: nothing first formed for the loser is used later;
- seven keys that both sides have gain places from the loser. All seven exist
  before the call statement, so the loser only reuses them:

  | key | places before the statement | added by the loser |
  |---|---|---|
  | `alias:std::__bool_constant<false>` | 206 | 1 |
  | `alias:std::__bool_constant<true>` | 276 | 1 |
  | `alias:std::__enable_if_t<false, void>` | 121 | 1 |
  | `alias:std::__enable_if_t<true, void>` | 279 | 1 |
  | `alias:std::enable_if_t<false, void>` | 44 | 3 |
  | `alias:std::enable_if_t<true, void>` | 52 | 1 |
  | `var-init:std::is_integral_v<unsigned char>` | 1 | 2 |

So the reported root has no escape among keys and specializations that have
rows, and what it leaves behind is not observable in the record, the
diagnostics or the object. What the measurement cannot see: tracked nodes
with neither a key nor a row, and which write channels the region used.

Under this design:

- the 13 substitutions are keys formed inside class definitions and variable
  initializers that only the losing candidate instantiates. They are dead
  when the outer candidate's trial is a root (D1) and the initializers are
  entities (D7). Three of the 13 specializations are variable template
  initializers (`llvm::json::is_uint_64_bit_v<unsigned char>`,
  `std::is_floating_point_v<unsigned char>`, `std::is_unsigned_v<unsigned
  char>`), so before part B the root is open for an untracked frame;
- the one-sided template row is dead by W3 once its makers are;
- the two templates whose rows differ are the two-sided row case of §3.4;
- whether any other channel of D6 opens the root (a declaration outside a
  bracket, a use marking by the evaluation of an initializer) cannot be read
  from a dump. It is the first thing the census of packages 1 and 2 reports.

No part of the 16 is beyond the rule, and none is covered by part A alone.

### 7.2 A never-viable candidate inside a partial specialization match

Program `match`, reduced from real code. A class template partial
specialization `Find<T, decltype(P::print(…)), P, Q...>` is matched; the
match deduces a function template `print`, whose return type contains
`*os << printable(v)`. Before the edit argument-dependent lookup also finds a
template `operator<<` whose deduction fails; after the edit it is not found.
The same friend `operator<<` is chosen on both sides and both programs return
7 (observed: clang 19, clang 22, g++, and built by kiln).

Observed in kiln's record today:

- before the edit only: the failed key
  `deduce:llvm::operator<<(…)<testing::Os &, testing::Proxy<llvm::Cost>>#signature/e0`
  with its one row; it carries two `discarded-only=` marks, one per selection
  that tried the candidate, each naming the selection's place
  (`for=spec:operator@dep.h:17:83 in=testing::ByStream::print<llvm::Cost>`,
  and `17:116` for the body);
- the row at that place, `17:83 operator '<<' -> testing::operator<<@dep.h:13:58
  spec=testing::ByStream::print<llvm::Cost>`, is on both sides with the same
  target;
- the key of the match, `partial:testing::Find<llvm::Cost, void, …>`, is on
  both sides and differs in one line: `delegation=<the failed key>`, before
  the edit only;
- on both sides the match key reads `unaccounted=1 cert=0`,
  `unaccounted-misses=1` and `place=unplaced reason=unrecorded-selection`;
- with the discarded trials skipped (the existing two-pass check), exactly
  those eight lines disappear (the failed key's seven lines and the
  delegation line), and the keys of the result are the keys of the unit after
  the edit.

Two controls (observed): with the class in a namespace where no such
candidate exists on either side, the match key has the same three
incomplete readings; with the `<<` expression taken out of `print`'s return
type, it reads `unaccounted=0 cert=1` and has no delegation. So the miss is
the operator selection made while `print` is deduced inside the match, it is
there with or without the losing candidate, and
`unrecorded-selection` is there because the specialization is used through a
type name.

What the record says about the selections inside the match (observed): both
have rows that name the chosen function, equal on the two sides. The
selection of `print` is the row
`22:28 expr 'print' -> testing::ByStream::print<llvm::Cost> key=<the match key>`,
and the operator selection in `print`'s return type is the row at `17:83`
above, keyed by the specialization `print<llvm::Cost>`. Neither is missing.
The two incomplete readings have other causes (read, §18.14.12 and
§18.9.3): `unrecorded-selection` is derived for a key whose only places are
rows that record no selected function, and the match's only place is the
type name through which the specialization is used; the miss is counted
because the deduction of `print` succeeded, committed no key of its own, and
reached a lookup.

What follows:

- the candidate was never viable. This is not part A or part B: it is a
  discarded root, and the mark exists today. After package 1 it is kept if
  the root is closed, which by reading it is (the region instantiates one
  class, `enable_if<false, testing::Os &>`, and fails);
- the mark already ties the failed deduction to a selection: its `for=` is
  the selection's place, and the row at that place records the chosen
  function, the same on both sides. No further record is needed for that;
- what is missing is a rule for the delegation line, a difference on a live
  key that points at a dead key. That is W5. It is justified by the two-pass
  run above: skipping the trial removes the line and nothing else of the
  match key;
- the incomplete readings of the match key are equal on both sides and are
  not about the candidate. A consumer that will not waive anything under a
  key that is not fully accounted needs a third record, and it is a record
  of the accounting of keys (§18.14.11, §18.14.12), not a mark:
  1. a key for a function template deduction that *succeeds* inside an open
     key scope and whose signature substitution reached a lookup. The
     deduction's rows become rows of that key and the enclosing key
     delegates to it instead of counting a miss. Then the match key reads
     `unaccounted=0`, as it does in the second control;
  2. for `unrecorded-selection`, a place for a partial specialization match
     that is used through a type name. Today that reason is the stated
     reading for every such match (§18.14.12), with or without a candidate
     in it.

  Size, estimated from the description of the existing attempt keys and not
  from their code: (1) is a small to medium package, some hundreds of lines
  with tests, and changes keys and counts of existing records, so it needs
  the census ratchet; (2) is a question of what a place is and was not
  sized. Neither touches the use graph. They do not order against the
  packages of §9.2: the waiver of the candidate needs package 1 and W5
  only, and (1) can run beside it.

## 8. Alternatives

| | what kiln records | soundness | cost | verdict |
|---|---|---|---|---|
| (i) marks decided by the use graph, with closedness | marks on dead keys and specializations, roots with their state, escapes | G1 to G3; fails closed | bytes proportional to what is dead; three end-of-unit passes | recommended |
| (ii) the full candidate set of every selection, with viability and reason | every candidate of every selection | says who lost, not which keys were formed only for the loser: shared and memoized results need the graph anyway | 12 to 16 bytes per candidate per selection; an operator call in a library-heavy unit has tens of candidates | not alone; the root table is the useful part of it |
| (iii) a set of "formed for" contexts per key, closed at end of unit | per key, every context that used it | the same information as reachability in the graph, and needs the same closedness to be sound | keys times contexts in the worst case | no gain over (i) |
| (iv) nothing recorded; the consumer parses again with the candidate hidden | a switch to skip a trial | proves G2 for that unit by construction, and G3 when the emitted objects are compared too (observed on ten programs, §3.2) | one more parse and one more code generation per side per edit (about 1.1 s to parse `real`) | kept as the test oracle (§9), not as the mechanism |

## 9. Tests and packages

### 9.1 Tests required

Positive, with the expected lines of §4 as goldens: `base`, `c11`, `c11c`,
the gained direction of each (the same pair read in reverse), `t1`, a
reversed-form root, nested lost under lost, lost under discarded, a candidate
that loses at two calls and shares results between them, `match` with the
mark kept, `base` with a class that declares its own copy and move
constructors.

Adversarial, each expecting no mark and the stated reason or finding: `amb`,
`rev`, `sc1` and `sc2` (no lost trial), `m1`, `m2` and the ten shapes, `m3`,
`m9c`, `m1e`, `h2a`, `h2ad`, `h2b`, `h2bd`, `f1` and its viable twin, `h1`,
`h1b`, `h1d`, `h1h`, `h1i`, `em` and its viable twin, `dg`, `lz`, a class
whose implicit constructors are first declared in a trial and used by live
code later, a lambda in
the candidate's default template argument, a member enumeration, an
enumeration operator that hides a built-in candidate, a set selected twice,
deferred candidates injected after a deleted winner, a trial with a warning
that the command line disables, a root opened only through another open root,
a rolled-back set, a PCH consumer and a module importer with the losing
candidate in the prefix or image and with it in the consuming unit.

The two-pass check, extended: pass 1 logs every root with its form; pass 2
skips them; the check requires the record of pass 2 to equal the live
projection of pass 1, the diagnostics of both passes to be equal, and the
emitted objects to be equal. It runs over the conformance and corpus units
that the existing check runs over. A second mode skips every *open*
candidate root as well and requires a difference in at least one of the
three for the adversarial tests above that have one, so that a root wrongly
left closed is caught by the same tool.

One mutant per recorded bit and per rule, each of which must make a named
test fail: each channel of D6 switched off in turn; the default arm of the
frame test made tracked; the satisfaction node dropped; an escape tested
against live code only (step 3 of D11); the fixpoint cut after one step; open
discarded roots left dead; root kind forced to discarded; form forced to
plain; an ambiguous outcome treated as complete; the tolerance arm not
recorded; a perfect-match candidate of a two-phase set treated as lost; a
late trial treated as lost; the reference use of a variable initializer dropped; the keyless close inside an
initializer made live; `former` taken from the live context under an
evaluation; level 0 computed after level 1 edges are removed (existing lines
must then differ).

Must not change, asserted by tests: every existing key's bytes and id; every
existing `discarded-only=` line of a closed root and every existing census
line; every diagnostic; the record of a unit with marks off; snapshot and
image bytes.

### 9.2 Packages, in landing order

The order is: correct what exists, then extend.

1. **Closedness for the roots that exist** (D6, D10 blanket, D11, D12, D15).
   Reason flags at every channel, counters at trial begin and end, `former`
   on nodes, the satisfaction node, the fixpoint, withheld lines, the root
   table with all reasons, the escape table, census lines, the two-pass check
   extended to diagnostics and objects and to its second mode, the
   classification lint over the analysis object's tables. Changes existing
   output for open roots (G5). Files: `kiln_sema` `discard_marks.rs`,
   `templ/stack.rs`, `templ/pending.rs`, `templ/class.rs`,
   `templ/concepts/sat_cache.rs`, `odr_uses.rs`, `class/friend.rs`,
   `overload/redecl_index.rs`, `oven_bridge.rs`; `kiln_diag` `engine.rs`; `kiln_ast`
   `written_refs.rs`; the dump; `xtask`; spec/ast.md §18.14.14. No format
   change. Large, about 1200 lines with tests.

   Step 1, a report before any mark changes: build the flags and the fixpoint
   behind the census lines only, and report, over the units of the existing
   two-pass check, the corpus and `real`: the number of today's roots, how
   many would be open, per reason; for `untracked-decl`, the creation sites
   by count; for `untracked-frame`, the kinds by count. Decision rule: a
   reason that opens more than a quarter of the roots that hold a marked key
   is looked at before landing, and is either given a tracked kind with a
   written argument and a test, or accepted and stated. A reason that opens
   nothing ships as it is. Implicit special members declared on first need
   are expected to be the first such reason; their treatment as tracked
   nodes (D6) is part of this package and is switched on by that rule.
2. **Lost roots** (part A: D1 to D5, D13). Selection outcome on the set at
   every exit, the tolerance record, the perfect-match test for trials of a
   two-phase set,
   pending trials, end-of-set decision, two levels, root kind and form, the
   form in the two-pass identity, `not_chosen` table and lines. Files:
   `kiln_sema` `discard_marks.rs`, `overload/best.rs`, `overload/defer.rs`,
   `overload/mod.rs`; `kiln_ast`; the dump; tests; spec. No format change.
   Medium, about 600 lines. What it alone marks is the `base` shape; a loser
   that reads a variable template is withheld until package 3.
3. **Variable initializers as entities, dead specializations** (part B: D7,
   D8). Entity bracket at the initializer's instantiation, use at reference
   formation, keyless close as conduit inside it, formation under an
   evaluation charged to the requester for escapes, `dead_specs`. Files:
   `kiln_sema` `templ/var.rs`, `written_keys.rs`, `discard_marks.rs`,
   `oven_bridge.rs`; `kiln_ast`; tests; spec. An audit of every reader of an
   instantiated initializer is part of the package. No format change. Medium
   to large, about 900 lines.

   Step 1, a report before code: the census of packages 1 and 2 on `real`
   and the corpus. Part B is worth building when lost roots are open for
   `untracked-frame:VarTemplateInit` or `StaticDataMember` and for nothing
   else. The measurement of §7.1 says that the reported root has no escape
   that a dump can show and that three initializers are in its region, so it
   is expected to be such a root; if the census shows it open for another
   reason as well (`odr-use` or `evaluator-callback` from evaluating an
   initializer are the likely ones), part B alone does not close it and that
   is reported before anything is built.
4. **Owner uses instead of the blanket** (D10 rule (i)), only if
   `census-open-roots:scope-decl` shows real roots opened by friends that
   nothing touches. Small code, a hook set whose completeness is the risk.
5. **On-demand initializers under an evaluation**, only if the census shows
   roots open for that reason. Its soundness rests on one invariant, to be
   established by audit and held by a mutant test: every read of a variable's
   value by the evaluator is preceded by a reference formed by semantic
   analysis in a context that registered the use.
6. **Further frame kinds as tracked nodes** (default arguments, exception
   specifications, member enumerations),
   each only on census evidence and each with its own argument.

Not in this order, and not a mark: a key for a successful deduction made
inside a partial specialization match, so that the match is fully accounted
(§7.2). Small to medium by estimate; it can run beside package 1.

## 10. Open questions

Settled: the `dead-spec` table is recorded; no mark per
place; diagnostics are a kiln-side condition and warnings count; one escape
opens the root and existing marks follow the same rule; the form is recorded
and a count stands for roots beyond 16; lookup effects of a removed
declaration stay with the consumer's comparison of outcomes; every root in a
prefix or image is withheld.

Still open:

1. Kiln's perfect-match exit accepts `sc1` and `sc2`, which clang 22 and g++
   reject. D3's rule does not depend on how that is settled; if the argument
   of D3 is not accepted, the fallback named there applies and the reported
   case is not marked at the default compatibility level.
2. The exemption for the layout of a complete class (D6) is an argument, not
   a test. If it is not accepted, a condition such as `sizeof(T) == 1` opens
   the root and the design marks almost nothing.
3. Whether a consumer needs the match of §7.2 to be fully accounted before
   it applies W5.
4. The cost of the blanket of D10 and of `untracked-decl` on real units is
   unknown until step 1 of package 1.
5. Implicit special members declared on first need (D6): open the root
   always, or tracked nodes with the audit named there. The default is the
   first; `base` as written is marked only under the second.

## 11. Not verified

- No mark of this design has been produced: every "expected" line is
  specified, not observed. Which channel opens which root, including the ten
  shapes of D11, is read from the frame kinds and the source, not run.
- G1 is argued from the standard's pairwise definition; kiln's comparison was
  read (it is pairwise, over a precomputed template order), not tested for
  it. The argument of D3 is from reading the two functions named there; it
  was not tested by skipping perfect and non-perfect candidates of a
  two-phase set.
- The inventory of write channels is a reading of the source. The analysis
  object's other tables were counted, not classified; the classification is
  the first step of package 1 and can find a channel this document does not
  name.
- That the declaration counter can separate declarations owned by a tracked
  bracket from the others at acceptable cost was not tried.
- Special members declared on first need: no program shows an effect (`lz`
  shows none). That the first collection of constructor candidates of
  `Value` in `base` is inside the losing trial is read from the source, not
  observed. Whether the order of declaration is observable through member
  enumeration in kiln was not tried.
- The behaviour of the broader constant-evaluation variant (D9) on `em`, `m1`
  and `m3` was derived by reading.
- `hides-builtin`, the callbacks-with-state argument, and the PCH and module
  statements were read from the specification and the source, not run.
- The measurement of §7.1 covers keys and specializations that have rows. It
  does not show nodes with neither, and it does not show which channels the
  reported root's region used.
- The `unkeyed` mark of a row is read from §18.14.12; no row of a probe has
  one.
- Record sizes are counted from dumps; time is not measured.
