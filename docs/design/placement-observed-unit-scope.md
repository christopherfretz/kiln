# Placement scope per unit: observed-unit scope (A8) and instance-identified records

Design for WP-5412. It builds on the step-7 diagnosis in `placement-observed-config-diagnosis.md`
(WP-5409) as corrected by its review: the corrected per-row table is restated in section 3. The API
consumer is a refactoring tool that runs one kiln query per compile command of a closed build; this
text calls it "the client".

## 0. Summary

Today an admitted cut is a claim about every configuration of the asking translation unit. The
client does not need that claim: its compile database is its whole configuration set, and it asks
every unit that reads the file. For such a caller the cross-configuration proof of step 7 can be
replaced by observation. Each unit says what it saw at the cut, and the caller checks that all
units saw the same thing. The design has two parts.

- **A8, observed-unit scope (opt-in).** The verdict is steps 1 to 6 on the unit's own preprocessing.
  The answer carries a *scope witness* (the enclosing openings as physical tokens) and kiln-computed
  liveness of the position in every instance of the file. Step-7 findings come back as records, not
  as a refusal. The caller's one proof obligation is the *agreement rule* (1.3). This admits row 0
  and every reproduced arm of the diagnosis with one mechanism.
- **Instance-identified, position-bounded records.** Every arm or include site kiln reports is named
  with the instance it was observed in and its order relative to the cut. The same vocabulary serves
  the A8 records and an opt-in receipt form for fleet-scope A6, which removes the file-and-arm live
  conflict behind rows 1, 2 to 6 and 7.

Nothing changes with the options off.

## 1. Soundness model

### 1.1 What an admitted cut promises today

A *unit* `u` is one compile command: one main file and one argument list. `Conf(u)` is the set of
configurations of that translation unit that A1 to A4 allow: the same source files and include
search path (A3'), external definitions only for names the command line names or read user text
tests (A3'), the platform of A2', guards as in A4.

An admitted answer for `(u, at)` promises the **fleet claim** `F(u, at)`:

> For every `C'` in `Conf(u)` in which `at` is live, the open braces at `at` are the same tokens,
> each with the same namespace opening and linkage or export wrapping, and the include stack at `at`
> is this run's path (Rule E).

The opt-in assumptions shrink `Conf(u)` and name the shrinkage in a receipt the caller must
discharge: A5 (external definitions of the listed names are head-neutral), A6 (the configurations
that take none of the listed arms and sites, the others being the caller's), A7 (the listed paste
products are not macros).

Two limits matter here. `F(u, at)` says nothing about another translation unit: a unit `v` with a
different main file is not in `Conf(u)`, so every unit that reads the file needs its own answer and
no receipt of `u` can stand in for it. And it says nothing about configurations in which `at` is
dead.

### 1.2 The observed-unit claim

Under A8 an admitted answer promises the **observed claim** `O(u, at)`:

> In the preprocessing kiln recorded for `u`: (o1) `at` is live in exactly one entered instance of
> the file, the one kiln names; (o2) steps 2 to 6 hold there: not inside a macro invocation,
> directive or comment, at a member boundary of the innermost namespace opening, outside linkage and
> export blocks, in a guarded position if the file is included more than once; (o3) the enclosing
> openings are the witness `W(u, at)`.

There is no quantifier over configurations and no assumption A1 to A7. The premises are those of
every kiln answer: the record is complete, the command preprocessed without error, and kiln's
preprocessing of the command is the build's. `F(u, at)` implies `O(u, at)`. The converse is false,
and A8 answers must never be read as fleet claims.

### 1.3 The closed-set theorem and the agreement rule

Let `U` be a set of units that read the same file bytes.

> **Theorem.** If for every `u` in `U` either kiln reports `at` live in no instance of `u`, or kiln
> admits `O(u, at)` and all admitted witnesses are equal, then in every unit of `U` that reads the
> pasted text, the text is read exactly once, at a member boundary of the same opening tokens,
> outside any macro invocation, directive or comment.

This is the conclusion of step 7 with "every configuration `C'`" instantiated to `U`. The proof is
by observation in each unit. Nothing is transferred from one unit to another, so no receipt, no
hazard list and no assumption about unread text takes part in it.

**Agreement rule (AG).** The caller accepts a cut for `U` only if:

- **C1, closure.** `U` is the caller's whole configuration set. Kiln cannot check this. It is the
  caller's run assumption, and the A8 records (1.6) say concretely what it excludes.
- **C2, coverage.** Every unit of `U` returned an answer for the cut. A unit with no answer (it did
  not compile, its record is incomplete, the query was not run) blocks the cut. A missing answer is
  never "not live".
- **C3, liveness from kiln.** Whether the position is live in a unit, and in which instance, is read
  from kiln's answer for that unit. The caller never derives it.
- **C4, agreement.** Every unit in which the position is live admits the cut, and all witnesses are
  equal, including the file's content identity.
- **C5, whole edits.** Every unit that reads a position of the edit admits every position it
  reads, and a unit that reads one member of a pair reads its partner, or the edit is refused. The
  pairs are kiln's, never the caller's: each observed position of a session carries its pairing
  record (WP-5439, `ObservedPlacement::pairing`), the groups of positions a unit must read
  together. A unit that reads the opening half of a wrap and skips the closing half refuses the
  edit, as does a unit that reads an opening's body start but not a cut inside it (the cut sits in
  an arm that unit skips, so the tail after the cut would move in one unit and not in the other).
  A unit that reads none of a group needs nothing from it: a command that includes only one of two
  cut headers is admitted when each header's cuts pair only with its own opening. A written
  reference whose meaning relies on a cut (it names a declaration inside the cut opening, such as a
  qualifier in a .cpp respelled because a header's cut moves its target) is a dependent of that
  opening's group, so a unit that reads the reference but not the cut (it skips the header, or the
  cut's arm) refuses the edit, while a unit that reads only the header needs nothing from the .cpp.
  A reference that a directive of the session (added, a guard, or a written one whose nominee the
  edit changes) can serve is
  a dependent of that directive's group, so a unit that reads the reference but skips the header
  that holds an added `using namespace ::moved;` refuses the edit. The link is by name, not by the
  lookup that found the declaration: a directive serves a reference when its nominee's closure
  declares a name the reference looks up (only its first name for a directive outside every
  namespace). This over-approximates: a reference that either of two such directives serves
  depends on both, and a unit that reads only one refuses the edit although it would compile. A
  query that certifies a respelling whose lookups a directive could serve that the record does
  not link to the reference refuses with `ObservedPairing`.
  Before WP-5439,
  C5 read "every unit in which *any* position is live admits *all* of them", which refuses that
  command and misses the dead-arm cut.

**Who discharges what.** Kiln keeps everything that needs a reader of the source: liveness, instance
identity, steps 1 to 6, the witness, the list of findings. The caller keeps what only it can know:
which commands exist (C1, C2) and the aggregation (C3 to C5), which is equality and "for all" over
kiln answers. The caller never interprets source text.

**What is given up.** Any statement about a configuration outside `U`: another platform's arms, an
external definition no command passes. Under fleet scope kiln refuses or issues a receipt for these.
Under A8 they become records the caller lists beside C1. As today, what the pasted text itself
expands to in each unit is outside placement.

### 1.4 Question (a): the A6 obligation over configurations where `at` is live

*Is stating the A6 caller obligation over the configurations in which `at` is live correct?* Yes.
Step 7 quantifies over the `C'` in which `at` is live, so a configuration in which `at` is dead
cannot falsify the claim. The obligation should read: "for every target configuration of this
translation unit in which `at` is live, either none of the listed arms and sites is taken, or that
configuration is an observed command that certifies the same edit". This is a change of wording in
the spec, with no change in kiln.

*Does it close the refused arms?* Only some. By the corrected table it closes row 9 (the commands
that take the arm are C commands that never read the file) and rows 2 to 6 at cuts the live command
never enters. It does not close row 1, rows 2 to 6 at cuts in `raw_ostream.h`, or row 7. In those,
the command that takes the arm *does* have `at` live. It takes the arm in a later instance of the
header, after the cut. No package below rests on the wording.

*What breaks when a header is entered in several instances with different arms live?* A
`WaivedArmTarget` names a file, a chain and an arm. "The arm is taken in `C'`" then has three
readings.

- *In any instance.* Sound, and what kiln's command-wide live-conflict check implements. It is too
  strict: an instance entered after the cut cannot bear on the braces at the cut, yet it turns the
  waiver into `A6LiveConflict` (rows 1 and 7) or blocks a caller that closes receipts by file and
  arm.
- *In the instance read before `at`.* This is what the proof needs. The receipt cannot say it.
- *In an instance the reader picks.* Unsound. Take a header entered twice before the cut in `C'`.
  The first instance takes arm `X`, whose text is `} namespace other {`. The second does not. A
  reader that samples the second instance records "`X` dead in `C'`" and discharges a receipt that
  the first instance violates.

So the wording is right, and it is safe only with instance-scoped liveness that kiln computes. A
caller that derives liveness itself is a second reader of the source and can pick the wrong
instance.

### 1.5 Instance identity and position bounds

An *instance* is one entry of a file in one unit. Kiln names it with an `InstanceKey`: the include
directives that entered it, innermost first, out to the main file. Its *anchor* is the shortest
prefix of that path that ends in a file with exactly one entered instance in this unit. A directive
in a file instance executes at most once, so the anchored path names at most one instance per unit,
by observation and without A4. Two units compare instances by file name and anchored path. A key
with no such prefix is comparable only between units with the same main file.

Every observed event (an arm's outcome, an include entered or skipped, a directive executed) has a
`CutOrder` relative to the cut in translation-unit order: `Before`, `Encloses` (the group contains
the cut, or the include is on the cut's includer path) or `After`.

**Position principle.** Preprocessing is sequential. An event that is `After` the cut cannot change
the braces at the cut or the macro state at any mention before it. Permissions are different:
whether a name is open (A3') or present in the name table is a statement about what `C'` may do from
its first line, so those stay whole-unit facts.

### 1.6 What the records mean under A8

A record is a step-7 finding of this unit: a way in which a configuration could read different text
before the cut. Inside `U` every record is discharged by AG. For a record `r` of unit `u` and any
`v` in `U` with the cut live, either `v` observed the same state for `r`'s chain and reads that text
as `u` did, or `v` observed another state and `v`'s own admitted answer covers what `v` read. The
proof never uses the record list, so the list's completeness is not load-bearing.

The records are the concrete content of C1: each names an arm, site or macro whose other state no
unit of `U` vouches for. Since each carries an instance-scoped observation, the caller can sort them
by aggregation alone: *uniform* (every unit observed the same state, so the assumption concerns
configurations outside `U` only) or *varying* (each observed variant was admitted).

## 2. API

All additions are opt-in. The existing public enums (`PlacementReason`, `WaivedArmTarget`,
`PlacementHazardRule`) get no new variant. New data sits in new types, reached through one new field
each on `PlacementOptions`, `PlacementEvidence` and `PlacementHazard`, as A7 was added.

### 2.1 Options

```rust
pub enum ScopeClaim { Fleet /* default */, ObservedUnit }
pub enum A6ReceiptForm { FileArm /* default */, InstanceArm }   // package 4
// PlacementOptions gains the fields `scope: ScopeClaim` and `a6_receipts: A6ReceiptForm`, and the
//     builders `with_observed_unit_scope(self)` and `with_a6_instance_receipts(self)`.
// PlacementAssumptions gains `A8_OBSERVED_UNIT = 1 << 12`, tag "A8-observed-unit".
```

With `scope == ObservedUnit`, every `placement_admissible*_with_options` form, `FrontEnd` method and
`RequalSession` constructor that takes `PlacementOptions` returns the observed claim. `a5`, `a6` and
`a7` do not change an A8 verdict. They only decide which findings the hazard report shows as waived
with a receipt and which as demoted (2.4).

### 2.2 Witness, liveness, instance key

```rust
pub struct FileContentId { pub len: u32, pub hash: u64 }   // kiln_source::hash::content_hash
pub struct InstanceKey {
    pub file: String,
    pub path: Vec<PlacementSite>,   // entering directives, innermost first
    pub anchor: u32,                // path[..anchor] is the cross-unit identity; 0: none
    pub entered: bool,              // false: a header kiln lexed but the unit never entered
}
impl InstanceKey { pub fn anchored(&self) -> Option<&[PlacementSite]>; }
pub struct WitnessOpening {
    pub head: u32, pub brace: u32,   // byte offsets of the first head token and of `{`
    pub name: Option<String>,        // as the unit's AST names it; None: unnamed
    pub inline: bool,
}
pub struct ScopeWitness {
    pub file: String, pub content: FileContentId, pub offset: u32,
    pub openings: Vec<WitnessOpening>,   // outermost first; from `outer` for the `_in` forms
}
pub struct InstanceLiveness {
    pub instance: InstanceKey, pub live: bool,
    pub dead_arm: Option<ArmObservation>,   // outermost non-taken arm when dead
}
pub struct PositionLiveness {
    pub file: String, pub content: FileContentId,
    pub instances: Vec<InstanceLiveness>,   // every entered instance, in unit order
    pub precompiled: bool,                  // read through precompiled input
}
pub struct ObservedPlacement {
    pub instance: InstanceKey,   // the one live instance of step 1
    pub liveness: PositionLiveness, pub witness: ScopeWitness,
}
// PlacementEvidence gains: pub observed: Option<ObservedPlacement>   (Some iff ObservedUnit)
pub fn position_liveness(ast, sm, pp, file, offset) -> PositionLiveness;   // + FrontEnd method
pub enum FileEntryLiveness { Entered(Vec<InstanceKey>), NotEntered, Unknown(FileEntryUnknown) }
pub fn file_entry_liveness(ast, sm, pp, path: &str, content: FileContentId)
    -> FileEntryLiveness;                                                 // + FrontEnd method (WP-5422)
```

`position_liveness` needs no option and answers for refused cuts too, so the caller reads liveness
from kiln in every unit: no instance means the file is not in the unit, none live means the group is
skipped, more than one live is the `MultipleInstances` refusal. It uses step 1's liveness function,
including the rule for a paste at the `#` of a continuing or closing conditional directive.

`file_entry_liveness` (WP-5422) decides whether a command belongs to the set `U` of a file at all,
keyed by the path the command names the file by and its content, so the caller does not read "this
unit never reads the header" from which buffers a unit holds. It reads the same source instances as
`position_liveness`: `Entered` lists their keys; `NotEntered` is stated only when the record proves
the command entered no file with that path (complete record, no preprocessing error, preprocessing
that ran to the end of the input, no precompiled input, no `#embed`, the path absent on disk or
holding the caller's bytes, no other read file that is an alias of the path, no `#line` naming it
or a file with its final path component); anything else is
`Unknown` with its reason, which the caller treats as a missing answer (C2). A unit whose parser
stopped at a fatal error (the error limit, `-Wfatal-errors`) never preprocessed the rest of its main
file, so its record says `PpRecord::stopped_early` and every path is `Unknown(StoppedEarly)`;
`position_liveness` and the placement queries (A8 included) refuse it with `NoRecord` (one reason
on every path), since the instances after the stop are missing. A command that reads
the header only through `-include-pch` is `Unknown(Precompiled)`, and so is any command with a
precompiled prefix for a file it does not show entered (`Unknown(RecordGap)` when the prefix's
record was not carried). A header that was only probed
(`__has_include`) or reached by an include in a skipped group is `NotEntered`: no text of it was
read. The same path with other content is `Unknown(ContentMismatch)`, and so is a path not entered
whose file on disk holds other bytes than the caller's. Another read file is an alias of the path
(`Unknown(PathAlias)`) when it has the same normalised path, the same bytes, or the same file
identity on disk: the device and inode or the resolved path, from the load-time key the source
manager recorded and from `stat`, so a symbolic link, a hard link or another spelling on a
case-insensitive file system is caught even after the file was rewritten. A query reads only its own
path from disk: the read buffers' identities and content ids are computed once per front end, at its
first query, and cached beside the placement index; a buffer that did not resolve then
stays `IdentityUnknown` for the command. A read
header that only shares the final path component (`a/Utils.h` against `b/Utils.h`) with other bytes
and another identity does not block `NotEntered`. Where identity cannot be shown (a file read from
disk that no longer resolves, a query path that is no readable regular file, no file identities off
Unix) the answer is `Unknown(IdentityUnknown)`; a buffer made in memory read no file and is compared
by name and bytes. Path normalisation and the full rule set are in spec/ast.md §4.3.1.

The witness lists the namespace openings that enclose the cut. Step 4 already guarantees that all of
them lie in the cut's own file instance and that the file is entered at translation-unit scope
without linkage or export wrapping. Offsets are physical. Names come from the unit's AST, so a unit
in which a macro renames the namespace has a different witness. Equal content identity and equal
offsets mean the same tokens.

### 2.3 Records

```rust
pub enum CutOrder { Before, Encloses, After }
pub struct ArmObservation {            // one arm, in one instance
    pub instance: InstanceKey,
    pub arm: PlacementHazardArm,       // file, chain, arm, range, text, liveness in `instance`
    pub order: CutOrder,
}
pub struct ChainObservation {          // all arms of one chain, in one instance
    pub instance: InstanceKey, pub opener: PlacementSite,
    pub arms: Vec<PlacementHazardArm>, pub order: CutOrder,
}
pub enum ObservedObligation {
    /// Holds in a unit whose answer reports an equal observation for this chain in the
    /// instance with the same anchored key.
    ChainState(ChainObservation),
    /// Holds in a unit that reports the same include site, in the same instance, entered or
    /// skipped alike before the cut.
    IncludeState { instance: InstanceKey, site: PlacementSite, entered: bool, order: CutOrder },
    /// Nothing narrower can be stated. Covered by the agreement rule only.
    Agreement,
}
pub struct ObservedHazard {
    pub instance: Option<InstanceKey>,   // instance of the raising site
    pub order: CutOrder,
    pub obligation: ObservedObligation,
    pub demoted: bool,                   // true: fleet scope would have refused here
}
// PlacementHazard keeps reason, rule, chain_opener, raising_site, arms and receipts, and gains:
//     pub observed: Option<ObservedHazard>   (Some iff ObservedUnit)
```

`placement_hazards` and `placement_hazards_in` (and the `FrontEnd` and `RequalSession` forms) are
the record query. Under A8 they run the same step-7 walk as today with the caller's A5, A6 and A7
policies. A finding that fleet scope waives keeps its receipt and `waived_by`. A finding that fleet
scope would refuse is *demoted*: `waived_by` gains `A8_OBSERVED_UNIT` and `observed.demoted` is
true. The report's verdict stays equal to the `_with_options` verdict, and `blocking_hazards()`
yields steps 1 to 6 only.

A record's obligation is checkable by aggregation: the caller keys `ChainState` and `IncludeState`
by anchored instance key and site and compares the observations across units. AG implies every
obligation (1.6); the narrower forms let the caller tell uniform from varying assumptions. A finding
whose only sites are `After` the cut gets no narrower obligation.

### 2.4 Composition with A5, A6, A7 and the requal surface

- **Verdict.** Under A8 it does not depend on `a5`, `a6`, `a7`. The cheapest call is A8 alone. The
  verdict path does not run step 7.
- **Receipts.** `assumed_external_macros`, `assumed_observed_arms` and `assumed_paste_products` are
  `None` in an A8 answer, and the assumption set is exactly `A8_OBSERVED_UNIT`. Receipts are
  fleet-scope objects that AG does not need. They stay visible, per finding, in the hazard report.
- **Requal.** Every `RequalSession` constructor that takes `PlacementOptions` accepts A8. Its step-7
  calls for placements, split cuts and added directives return observed claims. The session collects
  one `ObservedPlacement` per certified position, exposed as `RequalSession::observed_placements()`,
  `split_cut_observed_placements()` and `directive_observed_placements()`, beside the
  `directive_assumed_*` accessors, which then return `None`. Move-invariance checks (`exact_path`,
  `macro_state_stable`) are per-command checks and stay in force.
- **Pairing (WP-5439).** A split session also observes the positions it relies on besides its
  insertions (each cut opening's body start, each pair's retained directive and each respelled
  written directive when it is in a group, the body start of an opening that starts a namespace a
  directive nominates, and every written reference that relies on a cut,
  `reference_observed_placements()`), and every
  entry carries `pairing: ObservedPairing`: `Unpaired`, or the groups it belongs to, each with its
  kind (`SplitOpening`, `DirectivePair`, `Nomination`, `DirectiveLookup`) and role (`Member`,
  `Dependent`, `Provider`). A `DirectiveLookup` group has one directive of the session as provider
  and every observed reference it can serve as dependents (C5); `reference_observed_placements()`
  also lists those references. C5 is checked over these groups. A dependency the session relies on but cannot
  observe refuses the session with `RequalReason::ObservedPairing` instead of reading as unpaired.

### 2.5 Fail-closed rules

An A8 answer refuses, with an existing reason, when its claim cannot be stated in a form the caller
can check:

- any refusal of steps 1 to 6, unchanged, with its existing reason;
- an incomplete record (`NoRecord`, including preprocessing that stopped early at a fatal error),
  or a preprocessing error anywhere in the command (`UnknownText`): the observation is not the
  build's;
- a witness that cannot be stated (`UnknownText`): the head or `{` of an enclosing opening is not
  physical text of the live instance (a macro-made opening), the file has no stable name, or the
  live instance has no key.

A record whose narrower obligation cannot be stated (an unidentifiable arm, a non-file site, an
unterminated chain, an instance with no anchor) carries `ObservedObligation::Agreement`. Kiln never
states a narrower obligation than it observed. No step-7 finding refuses under A8. That includes the
A1 `defined` precheck, imported images and `SystemIncludesUserText`, which become demoted records
with `Agreement`. Keeping A1 as a refusal was considered: it would be the one step-7 refusal left
and would put the name table on the verdict path, while the observed claim is about kiln's recorded
evaluation of this command in the build's compat mode, whatever a macro spells.

### 2.6 Instance receipts for fleet-scope A6 (opt-in, package 4)

`A6ReceiptForm::InstanceArm` requires A6 and changes how fleet-scope A6 names what it waives.

```rust
pub enum InstanceWaiver {
    Arm(ArmObservation),
    Include { instance: InstanceKey, site: PlacementSite, order: CutOrder },
    Definition { arm: ArmObservation, site: PlacementSite, macro_name: String,
                 kind: SkippedDefinitionKind },
}
pub enum AssumedInstanceArms { None, Known(BTreeSet<InstanceWaiver>), Unknown }
pub struct PlacementEvidence { /* ... */ pub assumed_instance_arms: AssumedInstanceArms }
```

- **Live conflict per instance.** A candidate arm or include site is waivable when it is not live
  *in the instance the finding was raised in*. That the same file and chain are live in another
  instance is no conflict: the other instance's text is live text, checked as such. `Unterminated`
  and unidentifiable sites fail as today.
- **Position bound.** A waiver whose site is `After` the cut is dropped from the placement answer.
  This covers definition-credit arms and the skipped-include sites of a neutrality proof attached to
  a placement finding. The per-command `external_macro_neutrality` query has no cut and is
  unchanged.
- **The legacy receipt.** Under this form `assumed_observed_arms` is `Unknown` whenever A6 was
  relied upon, so a reader of the legacy field fails closed and the instance form is the only
  receipt.
- **The caller's obligation** is the wording of 1.4 over instance waivers. In a closed set with one
  configuration per unit it reduces to "every unit in which the cut is live certifies it".

*Why the position bound is sound.* Take `C'` in `Conf(u)` with `at` live. The existing rules bound
what `C'` reads before the cut: R3 and Rule E fix the entered files and the path, and every skipped
include or arm before the cut is certified inert or is itself a waiver with order `Before`. So text
this run reads after the cut is read after the cut in `C'` too, unless a site before the cut is
violated, and that site has its own waiver. By the position principle such text cannot change the
macro state at a mention before the cut.

## 3. Walkthrough

Cut A is `llvm/Support/Allocator.h:440`. Cut I is `llvm/IR/Instruction.h:37`. "A8" is packages 1 to
3. "Fleet" is fleet scope with A5, A6 and A7 on.

**Row 0, X-macro tables in an enumerator list (`Value.def`, `Metadata.def`), cut I, every IR unit.**
- *A8:* steps 1 to 6 pass (no directive between lines 29 and 37), so each unit admits. Witness:
  `Instruction.h`, its content identity, one opening (`namespace llvm`, head and `{` on line 29).
- *Record:* `R2UnstableMacro`, demoted. Chain opener `Value.def` `#ifndef HANDLE_GLOBAL_VALUE`,
  raising site the mention `HANDLE_GLOBAL_VALUE(Function)`, instance "`Value.def` entered from the
  first include inside `enum ValueTy` in `Value.h`" (anchored at `Value.h`), order `Before`,
  `ChainState` [opener taken, implicit `#else` not taken]. Likewise for the other table names and
  for `Metadata.def`.
- *Discharge:* AG over the IR units; expected classification uniform. *Fleet:* refused until
  package 5.

**Row 1, `inttypes.h:101`, implicit `#else` of a compound guard (definition credit), cut A.** The
command that takes the arm, `RemarkLinker.cpp`, enters `Allocator.h` first and takes the arm in a
second, later instance of `inttypes.h`.
- *A8:* every unit that reads `Allocator.h` admits, `RemarkLinker.cpp` included.
- *Record:* in the asking units, the `A5ExternalMacro` finding with its definition-credit arm as
  `ChainState` in the first `inttypes.h` instance, order `Before`, arm not taken. `RemarkLinker.cpp`
  reports the same observation for that instance. Its second instance is `After` the cut and takes
  no part.
- *Fleet:* package 4. The at-live wording does not help.

**Rows 2 to 6, `stdarg.h:47/56/61/66/71`, includes skipped in the asking units (whole-unit
neutrality receipt for an open name).** The arms are taken by a plain `<cstdarg>`, as in
`PrettyStackTrace.cpp`.
- *Cut A:* that command never enters `Allocator.h`. `file_entry_liveness` answers `NotEntered`, so
  it carries no obligation. Under fleet scope the at-live wording of 1.4 closes it.
- *Cuts in `raw_ostream.h`:* the command enters `raw_ostream.h` before its `<cstdarg>`. A8 admits
  it. Records: `IncludeState` for each site in the `stdarg.h` instance entered before the cut, not
  entered, order `Before`. The later plain instance is `After`.
- *Fleet:* package 4, by the position bound and the instance key.

**Row 7, generated `Attributes.inc`, `#ifdef GET_ATTR_NAMES` (A6 waiver of R2; `A6LiveConflict` in
`Attributes.cpp`), cut I.** `Attributes.cpp` enters `Instruction.h` with the arm dead in the
instance included inside `enum AttrKind`, and takes it in instances entered after the cut.
- *A8:* every IR unit admits, `Attributes.cpp` included.
- *Record:* `R2UnstableMacro` at the chain, instance "`Attributes.inc` entered from
  `Attributes.h:90`", order `Before`, `ChainState` [not taken]. In `Attributes.cpp` the finding that
  fleet scope reports as `A6LiveConflict` is demoted with the same observation. Expected
  classification: uniform.
- *Fleet:* package 4.

**Row 8, `FileSystem.h:48`, `<sys/stat.h>`.** Unclassified: not reproduced in any asking unit. Under
A8 no neutrality receipt can refuse, so a cut still refused there fails one of steps 1 to 6 and
should be reported with its unit and offset.

**Row 9, glibc `sys/cdefs.h:142`, `#else` of `#ifdef __cplusplus` (definition credit).** Only C
commands take the arm, and they read no file with a cut.
- *A8:* `position_liveness` shows no instance in those commands. The asking units list the arm as a
  waived record with `ChainState`, order `Before`.
- *Fleet:* closed by the at-live wording alone.

**What stays refused under A8, and why.** Every refusal of steps 1 to 6 in any unit where the cut is
live (the cut is unsafe in that unit's own preprocessing). A cut whose enclosing opening is made by
a macro (no statable witness). A cut for which two units report different witnesses, for example
`namespace a {` and `namespace b {` in two arms of one chain (C4). A cut in a file some unit reads
only through precompiled input (`NotEditable`). A cut for which some unit has no answer (C2).

**What stays refused under fleet scope after packages 4 and 5.** The diagnosis lists further first
blockers behind row 0 in the IR units (R1 inactive branches at `BasicBlock.h:716` and
`DebugInfoMetadata.h:270`) and leaves open whether a skipped redefinition of
`HANDLE_CONSTANT_EXCLUDE_LLVM_C_API` blocks next. Each fleet-scope fix exposes the next blocker. A8
has no such tail.

## 4. Packages

Ranked by the refused cuts each unblocks. Each is one implementer, one to three days. Every test
runs at `-fclang-compat=19` and `=22`.

### Package 1 (rank 1): A8 verdict, scope witness, position liveness

*Unblocks:* every cut refused by step 7 in direct `placement_admissible*` queries: row 0, rows 1 to
7 and 9, and the blockers behind them.

*Work.* `crates/kiln_driver/src/placement.rs`: `ScopeClaim`, the `scope` field and
`with_observed_unit_scope`, `A8_OBSERVED_UNIT` and its tag, `PlacementEvidence::observed`,
`position_liveness` and the `FrontEnd` method. In `placement_admissible_in_with_evidence_and_base`,
under A8, run `placement_admissible_lexical` and `outer_first_decl`, check
`pp.has_preprocessing_error()`, build the witness, and skip
`config_scope::check_config_scope_with_exemptions`. New module `placement/unit_scope.rs` for the
types of 2.2, the instance key (from `build_includer_path` and `PlacementSources::entries`), the
anchor rule, the witness walk from `opening` out to the unit or `outer` (the head and brace
locations `outer_first_decl` already validates), and `FileContentId`. `spec/ast.md`: the A8 block
after A7, the API paragraph, and the A6 obligation wording of 1.4.

*Positive tests* (`tests/placement/wp5412_scope.rs`): the three tables of `wp5409.rs` (forwarded
paste, direct paste, forwarded plain) admit under A8 alone, with the expected witness; a header with
a dead scope-changing arm before the cut admits; `_in` gives a witness that starts at `outer`; a
nested `namespace a::b {` gives two openings with one head and one brace; liveness lists two
instances of a guarded header as live and dead.

*Negative twins, refused under A8:* a cut inside a macro invocation, a directive, a comment, a
declaration; a cut in a skipped group (liveness reports it dead, with the arm); an unguarded header
included twice; a header included inside a namespace or `extern "C"`; an opening whose `{` comes
from a macro; a unit with a preprocessing error; a truncated record. *Cross-unit twins,* two units
and a small AG helper in the test: `namespace a {` and `namespace b {` in two arms of one chain
(both admit, witnesses differ); `-Dllvm=other` in one unit (names differ); header bytes that differ
between the units. *Off twin:* under `Fleet`, every existing placement test and `wp5409.rs` pass
unchanged.

*Review attack points.* Any input where A8 changes a steps 1 to 6 verdict. Witness equality that
does not imply the same tokens: macro-made heads, a name that differs only in the AST, an opening in
another instance. Liveness that differs from step 1's (`is_live`, `paste_cond_at`, snapshot-prefix
and partial entries). Two instances of one unit with the same anchored key. Files without a stable
name. Byte-for-byte equality of fleet-scope answers.

### Package 2 (rank 2): A8 through `RequalSession`

*Unblocks:* the same cuts where the edit is built through a session: wraps, split segments,
directive pairs. *Depends on:* package 1.

*Work.* `crates/kiln_driver/src/requal.rs` (`with_placements_options`, `RequalPlacementState`) and
`requal/split.rs` (the `placement_admissible_with_options` call and the
`check_placement_config_scope_exempt` call): under A8 return observed claims and collect
`ObservedPlacement`s; add the three accessors of 2.4. A split whose opener is a paired macro has no
statable witness and refuses under A8.

*Tests.* Positive: a wrap and a split around a declaration behind the forwarded-paste table, with
one `ObservedPlacement` per cut and `None` in the `*_assumed_*` accessors. Negative twins: a move
that crosses a `#define` which flips a live arm still refuses (`macro_state_stable`); a directive
pair whose halves differ in liveness refuses; a paired-macro opener refuses under A8 and is still
admitted under fleet scope.

*Review attack points.* A session path that still reaches step 7, or skips a move-invariance check,
under A8. Positions certified but not collected.

### Package 3 (rank 3): A8 records in `placement_hazards`

*Unblocks:* no further verdict. It delivers the records the client lists as assumptions, with
instance identity, order and obligation. *Depends on:* package 1. Parallel with package 2.

*Work.* `placement/config_scope.rs`: in `collect_config_scope_hazards` and `HazardSink`, under A8,
demote blocking findings and fill `PlacementHazard::observed`. Give `CondArmMap` per-instance arm
and include liveness (today `live_arm_sites` is command-wide). Compute `CutOrder` from locations in
unit order, including sites in headers kiln lexed but the unit never entered (keyed at the skipped
include site in its entered instance). Keep `dedup_hazards_in_place` from merging findings of
different instances. `config_scope/provenance.rs`: carry the instance key into `complete_report`.

*Tests.* Positive: the forwarded-paste table gives a demoted `R2UnstableMacro` with the table's
instance key and `ChainState`; the row 7 shape (a table included inside an enum with `#ifdef NAMES`
dead, then again at file scope after the cut with it live) gives `Before` and not taken, in two
units, one with the later include and one without, with equal observations; the rows 2 to 6 shape
gives `IncludeState`. Negative twins: a finding whose arm is unidentifiable carries `Agreement`; a
site after the cut is `After` and gets no narrower obligation; the report verdict equals the
`_with_options` verdict in every case; under fleet scope the report is unchanged.

*Review attack points.* A narrower obligation than the unit observed. Arm liveness taken
command-wide instead of in the raising instance. Order wrong for guard-skipped re-entries and for
the includer path (`Encloses`).

*As built (WP-5416).* The coordinator decided two deviations from the work above. One obligation
per hazard: a hazard whose receipt spans several include sites records `Agreement`, so the rows 2 to
6 shape gives `Agreement`, not `IncludeState`; per-site include state is a possible follow-up.
`IncludeState` is reserved and not produced yet; every finding without a `ChainState` records
`Agreement`, a guard-skipped re-include in the gap included. After review, `ChainState` needs the
finding to depend on its witness chain alone, which kiln establishes only when the finding is raised
at a directive of that chain in its own instance (the witness of an unstable macro is the first of
possibly several chains that make it unstable, so a mention, even inside the chain, records
`Agreement`). Row 0's finding is raised at the table mention, outside its
`#ifndef HANDLE_GLOBAL` witness, and also reads the `#ifndef HANDLE_VALUE` chain, so row 0 records
`Agreement`; row 7, raised at its chain's `#endif`, keeps `ChainState`. Records are computed only
for admitted cuts.

### Package 4 (rank 4): instance waivers for fleet-scope A6

*Unblocks, under fleet scope:* row 1, rows 2 to 6 at `raw_ostream.h` cuts and row 7. Row 7 is one of
the two blockers of every IR cut. No further cut for a caller on A8. *Depends on:* package 3
(per-instance liveness, order).

*Work.* First write minimal repros for rows 1, 2 to 6 and 7; none exists. Then, in
`config_scope.rs`: `CondArmMap::arm_target` and `skipped_include_target` decide `LiveElsewhere` per
instance under `A6ReceiptForm::InstanceArm`; `A6Deps` carries instance waivers; `After` waivers are
dropped in `Step7Evidence::record_a6` and `record_a5`; `config_scope/observed.rs` (definition
credit) and `collect_unread_skipped_include_receipts` pass the instance and order. `placement.rs`:
the option, `AssumedInstanceArms`, the evidence field, the legacy field forced to `Unknown`.
`spec/ast.md`: replace "a conflicting live arm in another instance therefore invalidates this proof"
by the per-instance rule and the position bound, with the argument of 2.6.

*Tests.* Positive: each repro certifies with instance waivers, and the unit that takes the arm after
the cut certifies too. Negative twins: the same arm live in another instance *before* the cut with
scope-changing text refuses (as live text); an unterminated chain refuses; a skipped include before
the cut keeps its waiver; a header first entered after the cut whose skipped twin site lies before
the cut keeps that site's waiver; with `FileArm` every answer is unchanged, including
`A6LiveConflict`.

*Review attack points.* A configuration that reads before the cut a file this run first reads after
it. Whole-unit permissions (open names, name-table presence) wrongly position-bounded. The legacy
receipt left `Known` under the new form.

### Package 5 (rank 5): A7 closure of forwarded paste arguments

*Unblocks, under fleet scope:* row 0, the other blocker of every IR cut. Independent of packages 1
to 4.

*Work.* `config_scope/a7.rs` (`site`, the `ArgumentForwarded` return) and `paste_defs.rs`: close a
paste site whose argument reaches the `##` operand through parameters of enclosing definitions when
the outermost argument, as written at the call, is a single plain identifier, and every definition
on the way passes the parameter on as one whole argument. An argument that is not a `#` or `##`
operand is macro-replaced before substitution (`[cpp.subst]`), so the forwarded identifier itself
must be plain and goes into `assumed_paste_products` with the product. First step: extend the
`wp5409.rs` repro with the `#if LLVM_C_API` / `#undef` / redefine tail and find out whether it
blocks next.

*Tests.* Positive: the forwarded table of `wp5409.rs` certifies under A5, A6 and A7, with products
and forwarded identifiers in the receipt. Negative twins: the three of `wp5409.rs` (scope keyword
product, product with a definition elsewhere, operand with a definition elsewhere); a forwarded
identifier with a name-table entry in a skipped arm; a way that stringizes or pastes the parameter;
a variadic forwarder; a forwarder with a second read definition that does not forward.

*Review attack points.* Any way in which a forwarded identifier can expand before it reaches the
paste. Read definitions of the forwarders in skipped arms and skipped headers. Replay with an
allowlist that lacks a forwarded identifier must refuse.

*As built (WP-5434).* Built for the nested-macro shape reduced from real code (a test macro that
forwards its name to an inner macro which pastes it, three levels deep, with a class body). A name
whose replacement forwards a parameter to a paste is a *forwarder*. It closes per call: at each call
in running text A7 walks the whole chain with the written arguments, through every read definition,
and the receipt holds the products and the forwarded identifiers (`TEST(Paste)` over
`CN(s) s##_Test` requires `Paste` and `Paste_Test`). A forwarded argument must not hold a name with
a name-table entry or a builtin anywhere it is substituted, not only at the paste operand, since its
replacement could change the inner call's arguments. A forwarder needs no `##` of its own but must
be regular and nonvariadic. The walk is bounded at 32 nested calls and 4096 calls. A paren group
after a complete call is now ordinary text (`CLASS_NAME_(a, b)() = default;`). A redefinition of the
inner macro between two calls gives the union of both definitions' products, as for a direct paste.
`spec/ast.md` A7 ("Forwarded paste arguments") states the rule; tests are in
`tests/placement/wp5434.rs`.

### Not proposed now (rank 6)

Compound include guards in A4 (`#if !defined(A) || !defined(B)`) and a readable-closure proof for
open names with no read definition. Each removes single fleet-scope receipts that package 4 already
makes harmless.

### Order

Package 1, then 2 and 3 in parallel. These three are all a closed-set caller needs. Package 1's
tests reuse the fixtures of `wp5409.rs`, so the diagnosis lands first. Packages 4 and 5 serve fleet
scope only. Build them if a caller needs fleet claims for these headers: 4 before 5, because 4 alone
unblocks the Support cuts and neither alone unblocks an IR cut.

## 5. Alternatives rejected

**Fleet scope first (packages 4 and 5 before A8).** It keeps the strongest claim: a certified cut
holds for every configuration of each unit, not only the observed one. The cost is a tail. Each fix
exposes the next first blocker (two R1 branches and an open question are already known behind row
0), each is a proof extension with its own soundness review, and the client's cuts stay blocked
until the last one lands. A8 answers the closed-set caller now; fleet scope can be extended behind
it.

**Reword the A6 obligation and change nothing else.** Free, and correct as far as it goes (1.4). By
the corrected table it closes row 9 and rows 2 to 6 at some cuts only, and it is safe only with
instance-scoped liveness, which today's receipts cannot carry.

**A hybrid: demote findings in dead arms, keep refusing findings on live text.** It looks more
careful, but the line is arbitrary. Row 0 is a finding on live text (a live mention of an open
name), so the largest amplifier would stay refused. Inside a closed set a live finding is covered by
observation exactly as a dead arm is.

**Discharge each record separately instead of the agreement rule.** It matches the picture "kiln
lists assumptions, the caller ticks them off". It makes the completeness of the record list
load-bearing, and it is stricter than needed: a unit that takes another arm and still admits the cut
would fail a per-record check. AG needs neither.

**Position bound without instance keys.** Dropping what lies after the cut would already fix rows 1,
2 to 6 and 7, and is cheaper. It cannot tell apart two instances that are both before the cut, and
it does not meet the client's condition that liveness be instance-scoped and kiln's.

**New entry points in place of option fields.** `placement_observed*` functions with their own
result type would add no field to a public struct. The session constructors take `PlacementOptions`,
so the option is needed anyway, and fields with defaults follow the way A7 was added. This is the
fallback if the client builds these structs with literals (question 2).

## 6. Open questions for the client

1. Which `RequalSession` constructors build your wraps? Package 2 covers placements, split segments
   and directive pairs. Say so if another path is on your critical path.
2. Do you build or exhaustively destructure `PlacementOptions`, `PlacementEvidence` or
   `PlacementHazard` anywhere? Each gets one new field.
3. Do you want records for every query, or only for cuts you accept? The design keeps them on
   `placement_hazards`, because the full walk costs far more than the A8 verdict.
4. Rule C5: can you treat a wrap as one edit, so that a unit in which either half is live must admit
   both?
5. Rule C2: a unit that does not compile under kiln blocks every cut in the files it reads. Is that
   acceptable, or do you list such units under C1?
6. Openings made by a macro stay refused under A8. Do your targets have cuts inside such openings?
7. After A8, do you still need fleet claims for these headers (packages 4 and 5), for example to
   list fewer assumptions about configurations outside the database?
8. The witness names files as kiln saw them, as receipts do today. Do all your units name a header
   by one path, or do you canonicalize?
