# Marks for candidates that a completed selection did not choose

Status: design. Nothing in this document is implemented. Lines shown as
"expected" are what the design specifies; lines shown as "observed" are copied
from runs recorded in `not-chosen-marks-programs.md`.

## 1. Purpose

A tooling client verifies a source edit by parsing a unit before and after the
edit and comparing the written-reference record of the two parses: rows,
substitution keys and their places (spec/ast.md §18.14). When the edit removes
or adds an overload candidate that was viable but not chosen, the chosen
function is the same on both sides, and one side has substitutions that were
formed only while the losing candidate was considered. Today the record does
not say that, so the verifier has to refuse.

§18.14.14 already marks keys formed only for candidates that were *not viable*
(`discarded-only=`). This design extends the marks to candidates that were
viable and lost (part A), carries them through variable template and static
data member initializers (part B), and states what a mark guarantees, because
the same use decides both: a consumer waives a difference that is marked.

The answer that must never be given is a mark on something whose formation can
change the program. Every rule below is chosen so that the failure of any
precondition yields no mark, which is today's behaviour.

## 2. Terms

- **Trial**: the consideration of one candidate by one candidate set (the
  existing notion, §18.14.14 rule T). A function considered in its plain,
  reversed and rewritten forms has one trial per form.
- **Selection**: one run of best-viable-function selection on a candidate set.
  A selection is **complete** when it finds a unique best viable function,
  usable or deleted.
- **Lost trial**: a trial that pushed at least one viable candidate, on a set
  whose last selection was complete and chose a candidate of another trial.
- **Root**: a trial whose context is live and that is either discarded (no
  candidate viable; today's roots) or lost and closed (§4, D6).
- **Dead / live**: the existing liveness of the use graph. A node is dead when
  nothing live uses it.
- **Memoized result**: something formed once per unit and reused: a class
  definition, a function specialization's signature, the initializer of a
  variable template specialization or static data member, and the result
  recorded under a substitution key.
- **Escape**: a memoized result that is live at the end of the unit and whose
  first formation happened inside the region of a discarded or lost trial.
- **Live projection** of a record: the record without its dead items (§3.4).

## 3. The contract

### 3.1 What a mark says

A key carries a `not-chosen` mark, naming up to 16 roots, when at the end of
the unit all of the following hold:

1. the key is dead: every use of it is reached only from roots;
2. at least one of those roots is a lost trial (otherwise the key is
   `discarded-only`, exactly as today);
3. every root that reaches it is closed (D6).

A specialization carries a `dead-spec` mark under the same three conditions
applied to its node (D8). An attachment of a live key is dead when its holder
is dead (§3.4); nothing is stored for it.

Marks are decided at the end of the unit and at no earlier time. A key that
was formed for a losing candidate and is used by live code five thousand lines
later is live, and has no mark.

### 3.2 Guarantees

For a unit `U` and the set `R` of roots named by its marks, let `U\R` be the
compilation of the same source in which each trial in `R` is skipped (the
candidate is not considered at that place).

- **G1 (same selections).** Every selection in `U\R` that exists in `U`
  chooses the same function. This is the pairwise property of the
  better-function relation: a unique best viable function stays the unique
  best when a worse viable candidate is taken out, and a candidate that is
  not viable takes part in no comparison.
- **G2 (same live record).** The record of `U\R` is the live projection of
  the record of `U`: same rows, same keys with the same rows, flags and
  places, for everything not dead.
- **G3 (same program).** `U\R` and `U` define the same entities with the same
  definitions and the same constant values, and schedule the same definitions
  for emission. This is what closedness (D6) is for: no memoized result that
  live code reads was first formed in the region of a root, nothing was
  scheduled for emission from it, nothing was declared into an enclosing
  scope from it, and no diagnostic came from it.
- **G4 (no mark is the safe answer).** Every precondition that cannot be
  established yields a live node or a withheld mark, never a mark.
- **G5 (existing output).** With the feature on, every line that today's
  record prints is printed byte-identically, with one exception that is a
  correction and is named in D10. The new information is in new lines and new
  accessors.
- **G6 (no cost when off).** A unit that does not record keys, or records
  them with marks off, builds no graph and runs none of the new code.

G1 is argued from the standard. G2 and G3 are obligations on the
implementation and are tested by the two-pass check (§9.1): compile `U`, then
compile again skipping the logged roots, and compare the record and the
emitted IR.

### 3.3 What a mark does not say

- A mark speaks for the trial, not for the declaration. Removing a
  declaration can also change what name lookup finds elsewhere (a hidden
  name, a block-scope declaration that suppressed argument-dependent lookup,
  an `operator!=` that stops an `operator==` from being a rewrite target).
  Those effects are in the route lists of the rows concerned and stay the
  consumer's comparison.
- A mark says nothing about a unit that consumes a PCH snapshot or a module
  image for anything formed in the prefix or the image (D14).
- G3 holds for roots that carry `not-chosen` marks. For `discarded-only`
  marks it holds only when the root has no escape record (D11, D12); this is
  the caveat §18.14.14 already states in general terms, and probes `m1e`,
  `f1` and `em` show that it is not hypothetical.

### 3.4 How a verifier uses it

The verifier compares the live projections of the two records. The rule is the
same in both directions (a candidate lost by the edit, a candidate gained by
it), because each side's marks are decided from that side alone.

Dead items of one record:

- (W1) a key with a `discarded-only` or `not-chosen` mark;
- (W2) a specialization with a `dead-spec` mark, and every row keyed by it;
- (W3) a row keyed by a template (a row with `made=` lines) all of whose
  makers are dead keys and that has no unkeyed contribution;
- (W4) an attachment `(place, key)` whose place is `subst:K'` with `K'` dead,
  or `spec:` / `spec-entry:` in a specialization that is dead.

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
  by dead attachments only (W4).

**Rows of a template that differ between the sides** (the row set under
`spec=<template>`) are compared row by row over live makers: a row counts on a
side when at least one of its makers is live or it has an unkeyed
contribution. No mark per row is stored, because a row's liveness is a
function of its makers and every maker lists the row (observed, probe `mk`:
three keys, three `made=` lines for one row, the dead key among them). This
two-sided case is sound for the same reason as (a): by G2, a row all of whose
makers are dead does not exist in `U\R`.

A consumer that waives only what is dead, lists every waiver with its roots,
refuses on a withheld mark, and never waives a specialization whose definition
was emitted on one side only, is using the contract as intended.

## 4. Decisions

Each decision names the program that forces it. Probe names refer to
`not-chosen-marks-programs.md`.

### D1. A lost trial is a root

Forcing program: `base`. Observed today, before the edit only: the keys
`alias:llvm::enable_if_t@9:41<true, void>` (placed at `written:operator@22:6`)
and `partial:llvm::enable_if@8:27<true, void>`, and the row
`9:81-9:85 … spec=llvm::enable_if_t@9:41` made by the first; no mark.

Expected, before the edit:

```
keys  key=alias:llvm::enable_if_t@9:41<true, void> not-chosen=candidate:llvm::json::operator<<(llvm::raw_ostream &, const llvm::json::Value &)@15:21 for=written:operator@22:6@22:6
keys  key=partial:llvm::enable_if@8:27<true, void> not-chosen=candidate:llvm::json::operator<<(llvm::raw_ostream &, const llvm::json::Value &)@15:21 for=written:operator@22:6@22:6
```

and nothing after the edit. The row is dead by W3.

### D2. Only a complete selection makes a trial lost

Forcing program: `amb` (observed: exit status 0 before the edit, 1 after, with
clang 19 and 22). The call inside a requirement is ambiguous between two
viable candidates; removing one makes it succeed. Both keys formed for the
removed candidate must stay unmarked. Expected: no `not-chosen` line.

A selection that finds no viable function has no viable trial, so nothing
changes for it. A selection that finds a deleted best function is complete:
the deleted function is the unique best with or without the loser.

### D3. The decision is taken at the end of the set, from its last selection

A set can be selected more than once (a second run to gather notes, a run
after deferred template candidates are injected), and a selection can be
produced without the full comparison (the perfect-match shortcut of two-phase
resolution). So:

- every exit of resolution that yields a selection records its outcome on the
  set: the full best-viable run and the shortcut alike;
- viable trials stay pending on the set until the set is ended; then each is
  lost (last outcome complete, winner in another trial, trial ended before
  that selection) or a conduit of its parent;
- a trial that ends after the last selection, and a set that is never ended,
  give conduits.

Forcing programs: `base` under both dialect compatibility levels (observed:
the record is byte-identical under 19 and 22 today, and the marks must be
too); a test in which a deleted function is chosen and deferred candidates
are injected afterwards.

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

Level 0 is today's graph: every viable trial is a conduit. It yields the
`discarded-only` marks, unchanged. Level 1 removes the conduit edge of each
lost closed trial. A key that is dead at level 1 and live at level 0 gets the
`not-chosen` mark; a key marked at level 0 gets nothing more. Level 1 is
computed first; adding the withheld edges and propagating gives level 0, so
the cost is one more propagation.

### D6. A lost trial is a root only if it is closed

A lost trial is closed when all of the following hold. (c1) and (c3) to (c7)
are about the time between the trial's begin and its end; (c2) is decided at
the end of the unit.

- (c1) no frame of a kind the graph does not track as a memoized result was
  pushed (a function body, a default argument, an exception specification, a
  default member initializer; and a variable initializer, until D7 makes it a
  tracked kind);
- (c2) no memoized result first formed in its region is live at the end of
  the unit (no escape);
- (c3) no declaration was added to a scope that outlives the trial (a friend
  declared or defined by a class instantiated in the region);
- (c4) no diagnostic was emitted;
- (c5) no definition was scheduled for emission (no odr-use);
- (c6) the candidate is not a non-member, non-template operator function
  without a parameter of class type: such a candidate can suppress a built-in
  candidate with the same parameter list, so skipping its trial is not the
  same as its absence;
- (c7) the evaluator did not call back into semantic analysis for anything
  other than the formation of a tracked memoized result (D9).

A lost trial that is not closed is a conduit and its keys get a
`not-chosen-withheld=` line naming the reason, so that a refusal can be
explained.

Forcing programs, all observed with clang 19 and 22:

- `m1`, `m3` (c1, c2): the losing candidate is the first to instantiate
  `complete_v<Fwd>`, while `Fwd` is incomplete; a later function reads it.
  Exit status 0 before the edit, 1 after. In `m3` every key that differs is
  formed in the losing constructor's own deduction, so a rule without
  closedness would mark every one of them.
- `f1` (c3): exit status 12 before, 2 after.
- `em` (c5): exit status 21 before, 20 after.
- (c6) and the class case of (c2) (an enumerator or array bound that depends
  on completeness) are argued from the standard and were not run.

Expected for `m1` and `m3` after D1 alone: no mark and

```
keys  key=alias:llvm::enable_if_t@9:41<true, void> not-chosen-withheld=candidate:llvm::json::operator<<(…)@… for=written:operator@…@… reason=untracked-frame
```

and after D7: the same line with `reason=escape:llvm::complete_v<llvm::Fwd>@12:42`.

(c2) is decided at the end of the unit and can cascade: a root that is
withdrawn becomes a conduit, which can make a result formed under another
root live. The computation repeats until nothing changes; each round only
adds live nodes. After four rounds without convergence every `not-chosen`
mark of the unit is withheld (`reason=unconverged`).

Closedness applies to every root that holds a `not-chosen` key dead,
discarded roots included.

### D7. A variable initializer is a memoized result (part B)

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
  node, and the frame is no longer an untracked frame for (c1);
- every reference to the specialization is a use from the referencing
  context, at the time the reference is formed;
- a scope inside the bracket that closes without a key is a conduit of the
  entity, not live;
- scheduling its definition for emission is a use from the program (D9).

Expected for `c11c`, before the edit, with `ROOT` =
`candidate:llvm::json::operator<<(llvm::raw_ostream &, const llvm::json::Value &)@19:21 for=written:operator@26:6@26:6`:

```
keys  key=alias:llvm::enable_if_t@9:41<true, void> not-chosen=ROOT
keys  key=partial:llvm::enable_if@8:27<true, void> not-chosen=ROOT
keys  key=var-init:llvm::inner_v@13:42<unsigned char> not-chosen=ROOT
keys  key=base-clause:llvm::trait@12:27<unsigned char> not-chosen=ROOT
```

After D1 alone all four are withheld with `reason=untracked-frame`.

### D8. Dead specializations are recorded

Forcing programs: `c11`, `c11c`, `real`. Rows keyed by a specialization
(`spec=llvm::outer_v<unsigned char>@14:42`, and in `real` 21 rows over 14
specializations) are on one side only and have no key to carry a mark.

Every entity node that is dead at level 1 with closed roots is listed:

```
dead-spec  spec=llvm::outer_v<unsigned char>@14:42 part=initializer not-chosen=ROOT
dead-spec  spec=llvm::inner_v<unsigned char>@13:42 part=initializer not-chosen=ROOT
dead-spec  spec=llvm::trait<unsigned char>@12:27 part=definition not-chosen=ROOT
```

`part` is `definition`, `signature` or `initializer`. A dead specialization
under a closed root has no part that was formed for live code, so every row
keyed by it is dead (W2). Whether a consumer needs this table is an open
question (§10); without it W2 is not available and such rows stay findings.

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
- memoized values: `m1`, `m3`. The value is read later by live code, and the
  broad variant has no notion of an escape;
- callbacks with state: the evaluator's callbacks include completing a class
  on request, defining a defaulted comparison, and reflection operations
  that define an aggregate or substitute. Charged to a dead requester, a
  class completed that way would be dead while the program has it. This was
  read from the callback list, not run.

The rule adopted is narrow:

- under an evaluation, uses stay live (nothing used from inside an
  evaluation is ever marked for that use);
- the *formation* of a memoized result under an evaluation is charged, for
  escape accounting only, to the context that requested the evaluation; so a
  result formed there for a losing candidate is an escape and withholds the
  root;
- any other callback under an open trial sets (c7).

This is sound and may be too strict for initializers that the evaluator
instantiates on demand: such a root is always withheld. Package 4 (§9)
relaxes exactly that case, under a stated invariant, and only if measurement
shows it is needed. `real` gives no sign that it is: none of its 3488 keys is
unplaced for a constant-evaluation reason, and the initializer keys are
placed at references inside specializations (observed).

### D10. A declaration made by a dead class is a use of the class

Forcing program: `f1` (observed: exit status 12 before the edit, 2 after).
`Writer<0, 7>` is instantiated only for the discarded candidate and defines
the friend `flag(Flag<0>)`; a later call depends on that definition. Observed
today: `base-clause:llvm::Writer@12:32<0, 7>` and
`partial:llvm::enable_if@8:27<true, char[7]>` carry `discarded-only=` marks,
although the class's instantiation is used by live code.

Rule: a declaration created by the instantiation of an entity is owned by
that entity, and a reference to the function or variable it declares (through
any of its declarations) is a use of every owner. Until that is tracked, (c3)
withholds the root.

This is the one change to an existing mark: after it, the two keys above are
live and lose their `discarded-only=` lines. They are wrong today under the
existing definition of dead.

### D11. An escape is recorded as evidence

Forcing program: `m2` (observed: exit status 0 before the edit, 1 after, and
the two records differ only by the name of the moved function). No key is
formed for the losing candidate, so no rule about marks can help: the record
has nothing that says where `complete_v<Fwd>` was first instantiated.

Every escape is listed:

```
escape  spec=llvm::complete_v<llvm::Fwd>@12:42 part=initializer first-formed-for=candidate:llvm::json::operator<<(…)@… kind=not-chosen for=written:operator@…@…
```

Expected for `m2`: this line before the edit, no such line after. An escape
line is never dead and never waivable, so the two records differ.

Escape lines are computed with every lost trial taken as dead, closed or not,
so that withholding a root does not hide the escape that caused it.

Keys take part: a key first formed in a root's region and later used live is
an escape too. Kiln keeps the first result of an alias template
specialization, a concept's satisfaction, a variable template and a class
(observed, probe `memo`). For kinds whose whole result is in the record (a
satisfaction's `unsatisfied` flag, observed in `amb`) an exemption can be
argued kind by kind later; none is assumed here.

### D12. Existing `discarded-only` marks under an escaped root

Forcing program: `m1e` (observed: exit status 0 before the edit, 1 after;
every record line that differs carries a `discarded-only=` mark or is a row
made by a marked key). A consumer that waives marked keys and has no other
evidence accepts a program whose result changed.

Recommended: withhold `discarded-only` marks of a root that is not closed,
exactly as for `not-chosen` marks. It is a change to existing marks, so it is
a separate package and a separate decision (§9 package 3, §10). Until it is
taken, the escape line of D11 is what tells a consumer not to waive.

### D13. Work done by the selection itself is live

Forcing program: `t1` (observed). A candidate that loses by partial ordering
and a reversed operator candidate leave no key. A candidate that loses by
constraint subsumption leaves the key `sat:lib::g@7:21<lib::X>`, formed in
its own trial while its constraints were checked; expected:
`not-chosen=candidate:lib::g@7:21 for=written:expr@11:56@11:56`.

Anything formed while candidates are compared (partial ordering,
subsumption) is formed in the selection's context, not in a trial, and has
that context's liveness. A root records the candidate's form (plain,
reversed, rewritten, rewritten and reversed), because one function can win in
one form and lose in another at the same place.

### D14. Snapshots and module images carry nothing

A PCH snapshot and a module image carry no graph, no marks, no dead-spec and
no escape lines; that is today's rule and it does not change. In a unit that
consumes one:

- keys and specializations that come from the prefix or the image are live
  and are never an escape (their formation is not in this unit);
- a trial in the consuming unit is handled as in any unit;
- a lost trial inside the prefix or image leaves unmarked keys, so the
  consumer sees an unexplained difference and refuses.

Formats: no change to the snapshot `FORMAT_VERSION` or the module
`IMAGE_VERSION`. A test asserts that the bytes of a snapshot and of an image
are identical with the feature on and off.

## 5. What is recorded

### 5.1 In the record (`kiln_ast::written_refs`)

| item | shape | bytes | package |
|---|---|---|---|
| root kind and candidate form | two `u8` in `DiscardTrial` (kind: discarded, not-chosen; form: plain, reversed, rewritten, rewritten-reversed) | 2 per named root (fits existing padding where there is any) | 1 |
| `not_chosen` | `Vec<(SubstKeyId, DiscardTrialId)>`, up to 16 per key, and `not_chosen_more: Vec<(SubstKeyId, u32)>` | 8 per named root of a marked key | 1 |
| `withheld` | `Vec<(SubstKeyId, DiscardTrialId, reason: u8, entity: DeclId)>`, first root only | 16 per withheld key | 1 |
| `dead_specs` | `Vec<(DeclId, part: u8, DiscardTrialId)>`, first root only | 12 per dead specialization | 2 |
| `escapes` | `Vec<(DeclId or SubstKeyId, part: u8, DiscardTrialId)>` | 12 per escape | 3 |

The existing `trials`, `marks`, `more` and `unplaced` fields, and the result
of the existing accessor for a key's discarded-only marks, are unchanged. New
accessors return the new tables. Key bytes, key ids, row bytes, roles and
membership are untouched.

### 5.2 In the use graph (`kiln_sema::discard_marks`), freed at end of unit

- trial: one `u8` of flags (lost; one bit per closedness reason c1, c3, c4,
  c5, c6, c7; ended-after-selection) and one `u8` form;
- candidate set: the pending viable trials (a `u32` each, in a vector that is
  pooled with the set) and the last selection's outcome;
- node: `former: u32`, the context in which the entity or key was first
  formed;
- owner map for D10: declaration to owning entity nodes, entries only for
  declarations made by an instantiation into an enclosing scope.

### 5.3 Dump

New line kinds, printed under the existing keys dump:

```
keys  key=<key> not-chosen=candidate:<designator>@<pos>[ form=<form>] for=<place>@<pos>[ more=<n>]
keys  key=<key> not-chosen-withheld=candidate:<designator>@<pos> for=<place>@<pos> reason=<reason>
dead-spec  spec=<specialization>@<pos> part=<part> discarded-only|not-chosen=candidate:… for=…
escape  spec=<specialization>@<pos>|key=<key> part=<part> first-formed-for=candidate:… kind=<kind> for=…
census-not-chosen-keys / -roots / -withheld-keys / -withheld-roots:<reason> / census-dead-specs / census-escapes
```

Existing lines are byte-identical once the new line kinds are stripped (G5).

### 5.4 Cost

- Off: nothing. Every hook is behind the test that guards today's hooks.
- Per trial: constant. Per set: one pass over its viable trials when it ends.
- Per variable initializer: one node at first formation, one edge per
  reference (today these references already pass a recording call).
- End of unit: one more propagation over the graph for level 1, one more per
  cascade round of (c2), a pass over the nodes for escapes.
- Record: for `real` (3488 keys, 16 of them on one side) the new tables hold
  about 11 key marks and about 14 dead specializations, under 1 KiB. Not
  measured; computed from the dump.

Time was not measured, since nothing is built. The existing figure of about
19 us per committed key (§18.14.7) is the budget to hold; package 1 reports
the measured change on the existing benchmark units.

## 6. Hazards

"Observed" columns are runs recorded in `not-chosen-marks-programs.md`. Program result is the
exit status of the linked program before and after the edit, the same with
clang 19 and clang 22 in every row. Kiln parses every probe without error.

| hazard | program | result | kiln's record today | under this design |
|---|---|---|---|---|
| viable loser, no other effect | `base` | 2 / 2 | 2 keys before only, unmarked | both `not-chosen` (D1) |
| loser reads variable templates | `c11`, `c11c` | 2 / 2 | 4 keys before only, unmarked | all marked after D7; withheld before |
| specialization first formed for the loser, later needed live; memoized value | `m1`, `m3` | 0 / 1 | 2 keys before only, unmarked; no line for the variable | withheld (c1, then c2); escape line (D11) |
| the same, no key formed for the loser | `m2` | 0 / 1 | records equal up to the moved name | escape line makes them differ (D11) |
| the same, discarded candidate | `m1e` | 0 / 1 | every differing line marked | escape line (D11); mark withheld if D12 is taken |
| point of instantiation moves, partial specialization | `m9c` | 0 / 1 | unmarked differing rows of a two-sided key | stays a finding (§3.4 b) |
| friend defined by a class instantiated only for the loser | `f1` | 12 / 2 | class's keys marked `discarded-only` | class live (D10); root withheld |
| object registered by a static initializer; definition emitted | `em` | 21 / 20 | initializer keys unmarked | stay unmarked (D9); root withheld (c5) |
| selection that does not complete | `amb` | 0 / 1 | 2 keys before only, unmarked | no mark (D2) |
| loser by subsumption, by partial ordering, reversed operator | `t1` | not linked | 1 key for the subsumption loser, none for the others | `not-chosen` (D13) |
| nested selections | `real` | not linked | inner discarded roots marked | lines unchanged (D4, D5) |
| which results are memoized | `memo` | n/a | first result kept for alias, concept, variable, class | all four are escape kinds (D11) |

Hazards settled by reading, not by a run:

- **When a mark is final**: at the end of the unit only (§3.1).
- **Implicit definitions emitted** (a special member defined because the
  loser's conversion needed it): the defining frame is untracked (c1) and the
  emission is (c5); the root is withheld. A definition present on one side
  only is never dead under any rule here.
- **Explicit or partial specialization chosen differently after the edit**:
  the key or the row target differs on a live key; a finding (`m9c`).
- **Default arguments and exception specifications instantiated for the
  loser**: untracked frames (c1). They are normally instantiated only for the
  chosen function.
- **Deleted function chosen**: complete (D2). **Ambiguity**: not complete.
  **Selection in a substitution-failure context**: complete or not by the
  same test; its trials have the liveness of that context.
- **Rewritten candidates**: one trial per form, form recorded (D13). The rule
  that an `operator!=` declaration stops `operator==` from being rewritten is
  a lookup effect of a declaration (§3.3).
- **Stateful constant evaluation**: (c7) and D9.
- **Rollback**: the graph already forgets by going live; pending trials of a
  rolled-back set become conduits.

## 7. Coverage of the reported differences

The reported unit has 14 one-sided differences (13 substitutions whose
membership is "in the outcome" and one row of a template) and 2 templates
whose rows differ between the sides. The replica `real` has the same shape:
16 keys before the edit only, 5 of them marked today, 7 two-sided keys with a
place before the edit only, and 21 specialization-keyed rows.

- The 13 substitutions are keys formed inside class definitions and variable
  initializers that only the losing candidate instantiates
  (`base-clause:std::is_unsigned<unsigned char>`,
  `var-init:std::is_unsigned_v<unsigned char>`, …). They are dead when the
  outer candidate's trial is a root (D1) and the initializers are entities
  (D7). With D1 alone they are withheld, because the trial instantiates
  variable initializers (c1).
- The one-sided template row is dead by W3 once its makers are.
- The two templates whose rows differ (`std::enable_if_t`,
  `std::__enable_if_t`) are the two-sided row case of §3.4: the extra rows or
  makers on one side are dead keys.
- All of it holds only if the root is closed. In `real` the one variable
  initializer that both sides have and that the loser also reads
  (`std::is_integral_v<unsigned char>`) has a written place in a header that
  precedes the call, so its first formation is live. Whether every result
  the loser reads in the reported unit was either first formed earlier or is
  never used later was not measured; the census lines of package 1 answer it.

So no part of the 16 is beyond the rule, and none is covered by part A alone.

## 8. Alternatives

| | what kiln records | soundness | cost | verdict |
|---|---|---|---|---|
| (i) marks decided by the use graph, with closedness | marks on dead keys and specializations, roots, escapes | G1 to G3; fails closed | bytes proportional to what is dead; one extra end-of-unit pass | recommended |
| (ii) the full candidate set of every selection, with viability and reason | every candidate of every selection | says who lost, not which keys were formed only for the loser: shared and memoized results need the graph anyway, so the consumer would have to re-derive it without the information | 12 to 16 bytes per candidate per selection; an operator call in a library-heavy unit has tens of candidates | not alone; the root table is the useful part of it |
| (iii) a set of "formed for" contexts per key, closed at end of unit | per key, every context that used it | the same information as reachability in the graph, and needs the same closedness to be sound | keys times contexts in the worst case; the 16-root cap is the bounded form of it | no gain over (i) |
| (iv) nothing recorded; the consumer parses again with the candidate hidden | a switch to skip a trial | proves G2 for that unit by construction; says nothing about G3 (`m2`: the hidden parse and the plain parse have equal records and different programs) | one more parse per side per edit (about 1.1 s for `real`) | kept as the test oracle (§9), not as the mechanism |

## 9. Tests and packages

### 9.1 Tests required

Positive, with the expected lines of §4 as goldens: `base`, `c11`, `c11c`,
the gained direction of each (the same pair read in reverse), `t1`, a
reversed-form root, nested lost under lost, lost under discarded.

Adversarial, each expecting no mark and the stated `withheld` reason or
finding: `amb`, `m1`, `m2`, `m3`, `m9c`, `m1e`, `f1` and its viable twin,
`em` and its viable twin, a class whose enumerator depends on completeness,
an enumeration operator that hides a built-in candidate, a set selected
twice, deferred candidates injected after a deleted winner, a trial with a
warning, a rolled-back set, a PCH consumer and a module importer with the
losing candidate in the prefix or image and with it in the consuming unit.

The two-pass check, extended: pass 1 logs every root; pass 2 skips them; the
check requires the record of pass 2 to equal the live projection of pass 1
and the emitted IR of both passes to be equal. It runs over the conformance
and corpus units that the existing check runs over.

One mutant per recorded bit and per rule, each of which must make a named
test fail: root kind forced to discarded; form forced to plain; an ambiguous
outcome treated as complete; the shortcut exit not recorded; a late trial
treated as lost; each of c1, c3, c4, c5, c6, c7 switched off in turn; the
cascade of (c2) cut after one round; the reference use of a variable
initializer dropped; the keyless close inside an initializer made live; the
owner use of D10 dropped; `former` taken from the live context under an
evaluation; level 0 computed after level 1 edges are removed (existing lines
must then differ).

Must not change, asserted by tests: every existing key's bytes and id; every
existing `discarded-only=` line and census line (except the two keys of D10
in package 3, and the marks D12 withholds if it is taken); every diagnostic;
the record of a unit with marks off; snapshot and image bytes.

### 9.2 Packages, in landing order

1. **Lost roots with closedness** (part A). Selection outcome on the set at
   both exits, pending trials, end-of-set decision, flags c1 and c3 to c7,
   `former` on nodes and (c2) with its cascade for the entity kinds that
   exist, two levels, root kind and form, `not_chosen` and `withheld` tables,
   dump lines and census, two-pass check extended to lost roots. Files:
   `kiln_sema` `discard_marks.rs`, `overload/best.rs`, `overload/defer.rs`,
   `overload/mod.rs`; `kiln_ast` `written_refs.rs`; the dump; driver tests;
   spec/ast.md §18.14.14. No format change. Medium, about 800 lines with
   tests.
2. **Variable initializers as entities, dead specializations** (part B).
   Entity bracket at the initializer's instantiation, use at reference
   formation, keyless close as conduit inside it, emission as a live use,
   formation under an evaluation charged to the requester for escapes,
   `dead_specs`. Files: `kiln_sema` `templ/var.rs`, `written_keys.rs`,
   `discard_marks.rs`, the site that schedules a variable's definition for
   emission, `oven_bridge.rs`; `kiln_ast`; tests; spec. An audit of every
   reader of an instantiated initializer is part of the package. No format
   change. Medium to large, about 900 lines.
3. **Escapes as evidence, owner uses, existing marks.** `escapes` table and
   lines (D11), owner map and use at reference (D10, replacing the blanket
   c3), and, if decided, withholding of `discarded-only` marks under roots
   that are not closed (D12). Changes existing marks in the ways named.
   Medium, about 600 lines.
4. **On-demand initializers under an evaluation**, only if the census of
   package 2 shows roots withheld for that reason on real units. Charges such
   a formation to its references instead of to the evaluation. Its soundness
   rests on one invariant, to be established by audit and held by a mutant
   test: every read of a variable's value by the evaluator is preceded by a
   reference formed by semantic analysis in a context that registered the
   use. Small code, real analysis.
5. **Further frame kinds as tracked results** (default arguments, exception
   specifications), only if the census shows (c1) withholding real roots for
   them.

Part A ships first and is not reshaped by part B: the root table has its
kind and form from package 1, closedness is defined over "untracked frame",
and package 2 only moves one frame kind from untracked to tracked. What
package 1 alone marks is the `base` shape; a loser that reads a variable
template is withheld until package 2.

## 10. Open questions for the consumer

1. Does the verifier compare rows keyed by a specialization that exists on
   one side only, and what does it need to waive them: the `dead-spec` table
   (D8), or nothing?
2. Does it compare the places or the membership of a key that is live on
   both sides? If so, is W4 (derived from the holder) enough, or is a stored
   mark for an attachment made at the selection's own written place needed?
3. Does it require both parses to be free of diagnostics? (c4) assumes a
   trial with a diagnostic is never waived.
4. What refuses `m2`, `m3` and `m1e` today? If nothing, the escape line (D11)
   is the fix and is needed regardless of marks.
5. Is it acceptable that one escape withholds every mark of its root, and may
   existing `discarded-only` marks be withheld the same way (D12)?
6. Does it need the candidate's form, and more than 16 named roots per key?
7. Does it compare route lists, so that lookup effects of a removed
   declaration (§3.3) are caught on its side?
8. Is refusing every edit that touches a candidate inside a PCH prefix or a
   module image acceptable (D14)?

## 11. Not verified

- No mark of this design has been produced: every "expected" line is
  specified, not observed.
- G1 is argued from the standard's pairwise definition; kiln's comparison was
  read (it is pairwise, over a precomputed template order), not tested for
  it.
- The behaviour of the broader constant-evaluation variant (D9) on `em`, `m1`
  and `m3` was derived by reading, since nothing was built.
- (c6), the class case of (c2), the callbacks-with-state argument, and the
  PCH and module statements were read from the specification and the source,
  not run.
- Whether the reported unit's roots are closed, and whether any of its
  initializers is instantiated on demand under an evaluation, is unmeasured.
- Record sizes are counted from dumps; time is not measured.
