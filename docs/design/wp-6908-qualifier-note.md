# Design ruling: a namespace qualifier inside an identity key under a move (WP-6908, with WP-6933)

Design note, read from `ext/wp-6908` (0eb4bfe89096), `ext/wp-6917` (c971e5f8818b), `ext/wp-6903` (8f44ff482c49) and
`integration/digest` (0580715f92b5). PREDICTED = read from the code; MEASURED = a program that was run. The consumer of the
keys is a tooling client, called the client below.

## The ruling in five lines

1. CLAIM. For a name with a namespace qualifier whose lookup the tree keeps unresolved, the key writes the qualifier at the ONE
   path, of the namespace's own and its mapped one, from which the unit WITH THE PLAN APPLIED reaches exactly the declarations
   the parse reaches, each by the same kind of route; if neither path does, the key refuses (`UndecidedQualifier`).
2. RULE. One walker computes "what `N::k` reaches at the end of the unit" for the parse and for both candidate paths of the
   planned unit (stayers of the namespace at that path plus movers that land there, their inline namespaces, their
   using-directives). `own == before` -> kept; else `mapped == before` -> mapped; else refuse. The four arms of the head go.
3. ONE PATH. `map_moves` is removed. "Does `d` move" is `is_moved_in` for both entries; the bare rename is the selection
   "the namespace at `from`". The bare entry stays public; its answers change only in the qualifier code.
4. WITH THE MERGE UNIT. The merge unit accepts a plan that merges overload sets; THIS unit refuses each reader whose
   qualified set changes (arriving or staying reader). `a_signature_that_finds_the_merged_set_changes_its_key` keeps
   holding (PREDICTED). Row 8 of the merge ruling's section 9 becomes `DifferentTargets` for a member list too (PREDICTED).
5. WP-6933 is cured by this unit's head for its two measured programs and five cases (PREDICTED, not measured); it stops being
   a code package: its programs become tests of this pass, which is built on a tree that has stays lists and the merge unit.

## 1. What the key claims

What the key writes (PREDICTED, read at the head and on main, `identity/written.rs` `push_written_lookup`): for an
`UnresolvedLookupExpr` or a dependent member expression, a flag byte, the NAME, a qualifier-present byte, the qualifier, the
template arguments. No found declaration is written anywhere (one exception: the first candidate when it is a template
template parameter). A name that resolves to ONE entity is a `DeclRefExpr` and is written as that entity at its own placement;
the qualifier code never sees it. Which form a call `N::k(t)` with a dependent argument takes (PREDICTED, `kiln_sema`
`expr.rs`): unresolved when the set holds a function template or more than one function; resolved when it is one
non-template function.

So the qualifier bytes are the only part of such a key that can say what the name means, and a qualified name has no
argument-dependent part: the claim below is about the found set, expressed through the placement.

THE CLAIM (attack it with programs). Let P be the parse, `pi` the map (a plan, or a rename = the plan "the namespace at
`from`"), and `P+pi` the planned unit: the declarations of P and no other, each in the namespace `pi` gives it, in the
order of P; a using-directive goes with the namespace that holds it. For a qualifier naming namespace N and a name k:

- the key under `pi` EQUALS the key of an edited unit only if that unit spells the path the rule answers, and the rule answers
  a path Q only if in `P+pi` the name k reaches from Q the same declarations as from N in P, each as a member (through inline
  namespaces) or each through a using-directive as before (end of unit, no hiding);
- it REFUSES (`UndecidedQualifier{ns, name}`) when neither N's own path nor its mapped path has that property, or when the
  route passes a using-directive whose fate the plan does not fix (section 2, row R3);
- it never DIFFERS by a decision of this code: a different key arises only where the edited unit's tree has another form
  (one function resolved, a set unresolved) or the edit spells another path than the one answered.

Why no false equal is possible inside the claim: if the edit spells the answered path, the sets are the same by the rule; if
it spells anything else, the qualifier bytes differ. What is OUTSIDE the claim, stated once: (a) a declaration that exists only
in the edited text (a new overload at the old path, a forwarding using-declaration the edit adds): no function of P and `pi`
can know it; it is an added row for the client, and that program is read so; (b) a name
WITHOUT a qualifier: its key holds the name alone ([temp.over.link]: for a dependent name only the name is considered), its
set also depends on the arguments; the merge ruling already records the client's position for unqualified names; (c) the point
of use: both sets are read at the end of the unit, so a declaration written after every use still counts (fail closed, the
refusal accepted earlier). The oracle is kiln's own parse of `P+pi` (the client's standing position): no cell exists to
agree with another compiler, and exit codes of another compiler in a finding are illustrations.

## 2. The rule

Definitions (all on the parse; `moves(d)` is section 3's one predicate; `selected(X)` = `moves(X)` for a namespace X;
`map(p)` replaces the prefix `from` by `to`):

- A SIDE is one namespace of `P+pi`, written as a pair `(stay, arrive)`: the members of `stay` that do not move are there,
  and the members of `arrive` that move land there. `at_own(X) = (X, S)` where S is the namespace with `map(path S) = path X`
  (only when X lies under `to`). `at_mapped(X) = (the namespace at map(path X) if the parse has one, X)`, defined only when X
  lies under `from`.
- `members((s, a), k)` = the declarations named k that inhabit `s` and do not move, and those that inhabit `a` and move
  (the head's `lookup_local`, an enumerator of an unscoped enumeration inhabiting the enumeration's namespace; a
  using-declaration's shadow counts as ITSELF, placed like its using-declaration; what it names is not an element).
- Steps from `(s, a)`: (i) each inline child C of `s` -> `(C, the selected inline child of a with that name)`; each selected
  inline child of `a` not yet paired -> `(the child namespace of s with that name, C)`; route kind unchanged. (ii) the unnamed
  namespace: as (i), route kind VIA. (iii) the using-directives of `s`, only if `s` is NOT selected (a selected namespace
  takes its directives along; its remnant has none): nominated X not selected -> `at_own(X)`; X selected -> UNSURE.
  (iv) the using-directives of `a`, only if `a` IS selected: X selected -> `at_mapped(X)` (no path: UNSURE); else `at_own(X)`.
  Kind VIA after (iii) and (iv).
- `reach(start, k)` = the set of `(declaration, kind)` over all sides reachable from `start`, or UNSURE if an UNSURE step
  leads to a side whose own reach (followed both to `at_own(X)` and `at_mapped(X)`) holds any declaration named k. An UNSURE
  step with nothing named k behind it is ignored.
- `before` = `reach((N, none), k)` with the identity plan (nothing moves; no step is unsure).

DECISION, a pure function `decide(before, own, mapped, selected(N), through_alias)`:

```
before empty and N selected                 -> UndecidedQualifier   (nothing to place a selected namespace by)
through an alias                            -> only the aliased namespace's own placement is tried:
                                               selected: mapped == before -> mapped; not selected: own == before -> kept
own == before                               -> kept                 (own = reach(at_own(N)); a tie is answered here)
mapped == before                            -> mapped               (mapped = reach(at_mapped(N)), walked only when needed)
otherwise, or the needed side UNSURE        -> UndecidedQualifier
```

then, for every using-declaration shadow in `before`: the same decision for (the namespace its using-declaration's qualifier
names, k) must answer (kept or mapped); a refusal there refuses here (a using-declaration that would name more or less after
the move changes this name's set). Recursion is cut by an in-progress set and the depth limit of the head.

A plan that selects nothing: `own == before` by construction, so every cell is kept and the bytes are those of no map (pinned,
section 6). An unnamed namespace as N, or N inside one: no path, written as on main (unchanged from the head).

### Decision table (reader `N::k`, unresolved; "head" = 0eb4bfe89096)

| # | Situation | Answer | Head | True equal lost by a refusal? |
|---|---|---|---|---|
| S1 | N selected (rename or whole plan); everything reached moves with it; nothing named k at or reached from the mapped path | mapped | mapped (MEASURED, the reported program) | |
| S2 | N selected; some of the set on the stays list, some moving | refuse | refuse (PREDICTED) | yes, ordinary (owned overloads beside header overloads): needs a forwarder the plan does not carry (L1) |
| S3 | N selected; ALL of the set stays (declared by staying code), nothing arrives at the old path | kept | refuse (PREDICTED, arm `(false, true) if !itself`) | regained; routine for plans with stays |
| S4 | member list: N not selected, every declaration of the set listed, all direct members of N | mapped | mapped (PREDICTED, `direct`) | |
| S5 | member list: part of the set listed | refuse | refuse | as S2 |
| S6 | member list: a listed member comes out of an unselected inline or unnamed namespace below N | refuse | refuse | yes, rare: whether the landing namespace is inline is the edit's choice (L4) |
| S7 | nothing of the set moves, N not selected, nothing arrives | kept | kept | |
| D1 | S1 or S4, and the namespace at the mapped path holds or reaches (inline, unnamed, its using-directives) a declaration named k that stays | refuse | mapped, keys equal (MEASURED, plan listing `legacy::in::k` and `f`; also rename) | no: the set changed |
| D2 | S1, and a mover named k from ANOTHER source namespace lands where the mapped path reaches | refuse | mapped (PREDICTED) | no |
| A1 | N stays (at or under `to`, or anywhere), and a mover named k lands in N or in a namespace N reaches | refuse | kept under a plan (PREDICTED); `RenameCollision` under a bare rename when N is under `to` (PREDICTED) | no: the mirror of D1 |
| A2 | A1 where the arriving declaration is one the set already holds through a using-declaration in N (the reverse direction of the outcome pair `x-undecided-qualifier`) | refuse | refuse (MEASURED on the integration branch) | yes (L3); see below |
| U1 | k in the unnamed namespace below a selected N | mapped, both entries | plan mapped; bare rename refuses (MEASURED) | regained under the rename |
| U2 | the mapped path's namespace has an unnamed namespace with a k | refuse | bare rename: mapped (PREDICTED); a plan does not exist (the merge unit refuses it) | no |
| I1 | k in an inline namespace selected with N | mapped | mapped | |
| I2 | member list selects an inline namespace below an unselected N; the reader names N | mapped | refuse (PREDICTED) | regained; if the grid's edited unit disagrees, this cell is refused, not patched |
| I3 | N lies ABOVE the source path (it is a prefix of `from`) and the set is in the moving part (inline namespace or a using-directive) | refuse | refuse (test `an_enclosing_qualifier_of_a_moving_inline_namespace_refuses_the_key`) | rare |
| P1 | N above the source path, the set does not move, nothing arrives | kept | kept | |
| R1 | a using-directive in selected N nominates a selected X whose k move | mapped | mapped | |
| R2 | a using-directive in selected N nominates a namespace outside the plan, whose k stay | mapped (the directive goes along) | refuse (PREDICTED; test `a_using_directive_out_of_the_source_path_refuses_the_key`) | regained |
| R3 | a using-directive that STAYS nominates a selected namespace, and a declaration named k is behind it (also `::k` through a directive at global scope; also through a second directive beyond it; also into an unnamed namespace) | refuse | plan: refuse; bare rename with k in an unnamed namespace: kept, keys equal (MEASURED) | yes, rare (L2): the plan does not say where the edit points the directive |
| R4 | staying directive to a staying namespace, nothing moves or arrives | kept | kept | |
| R5 | R1 with a stayer named k in X | refuse | refuse | as S2 |
| R6 | a using-directive elsewhere that nominates N | no effect: lookup in N does not follow it | none | |
| G1 | the global qualifier: N is the translation unit, no mapped path; rows S7, A1, R3 apply | kept or refuse | as those rows | |
| N1 | written through a namespace alias: the alias names the same namespace entity after the move, so only that namespace's own placement is tried, with the same set test | own placement or refuse | own placement with no test (PREDICTED: an alias goes to `Work::Nns`) | new refusals are D1, A1, S2, S3 through an alias; S3 through an alias is a lost equal, rare (L5) |
| C1 | a using-declaration in the set names a namespace whose own set for k changes (an arrival beside its target; its targets split) | refuse | counts the target as an element: refuse when target and using-declaration differ in movement, else answered (PREDICTED) | no |
| C2 | a using-declaration in a moving N names a target that stays (`using lib::k;`) | mapped | refuse (PREDICTED: mixed) | regained |
| E1 | empty set at the end of the unit, N not selected | kept (if nothing arrives) | refuse (PREDICTED), also under an EMPTY plan | must not refuse: an empty plan equals no map |
| E2 | empty set, N selected | refuse | refuse | unknown whether any program reaches it (step 0) |
| Z1 | a plan that selects nothing | kept, bytes of no map | kept, except E1 (PREDICTED) | |
| Z2 | bare rename | the same cell as the whole plan of the namespace at `from` | differs for members of unnamed namespaces (MEASURED) | |

Lost true equals that stay refused, as listed classes for the grid: L1 split set (needs forwarders in the plan), L2 staying
directive into a selected namespace, L3 the arrival the set already held through a using-declaration, L4 a member listed out
of an unselected inline or unnamed namespace, L5 an alias whose namespace moves while the set stays, L6 end-of-unit reading
(a declaration after every use). Only L1 is something ordinary code hits; it cannot be won back by a rule, only by a plan that
carries the using-declarations the edit adds (a later unit, by need).

The reverse direction of `x-undecided-qualifier` (L3): it cannot be kept at end-of-unit granularity without giving up the
soundness argument, because the arriving declaration is visible before the using-declaration that used to bring it. A sound
exception exists and needs no recorded lookup ("the using-declaration that names the arrival is a direct member of N and
precedes every other element of the set": then no well-formed use can lie between the two), but it is one more arm with its
own position test, and on a tree with the rebuilt merge unit the reverse plan may be refused before any key is asked
(step 0, item 9). RULED: not in this pass; the pair's reverse direction stays UNKNOWN; a unit of its own if the client's
count of such rows asks for it.

## 3. The code shape

File `crates/kiln_sema/src/bmi_ast/inst/identity/qualifier.rs` (plus small edits in `identity.rs`).

DISAPPEARS: `map_moves` (the two-path function); `closure_moves` with its four arms; `struct Closure`, `Closure::new`,
`push_named`, the `routes` / `on_way` / `direct` bookkeeping.

NEW:
- `IdentityCx::moves(d) -> Option<bool>`: `is_moved_in(ast, &sel.moved, &sel.retained, sel.block_stays, d)` where `sel` is the
  plan's selection or, for a bare rename, a selection built once per context: the canonical first declaration of the
  namespace at `from` (none when the unit has no such namespace: then nothing moves), no retained set, no block stays. This is
  the ONLY movement predicate of `qualifier.rs`; `using_qualifier_part`, `outer_qualifier_part`, `placed_qualifier` call it
  where they called `map_moves`. `has_destination` stays (a path test, not a movement test).
- `namespace_at(ast, path) -> Option<DeclId>`: direct child namespaces by name from the translation unit (no lookup through
  using-directives; the merge unit's `existing_namespace` reports collisions and belongs to plan validation, do not reuse it).
- `struct Side { stay: Option<DeclId>, arrive: Option<DeclId> }`, `enum Kind { Member, Via }`,
  `reach(&mut self, start: Side, name, planned: bool) -> Option<Reached>` with `Reached::{Set(sorted Vec<(DeclId, Kind)>),
  Unsure}`; `planned = false` is the identity plan and gives `before`. The implicit using-directive of an unnamed namespace
  is told apart from a written one (the nominated namespace is an unnamed child of the namespace asked): step (ii), not (iii).
- `decide(...)`: the pure function of section 2, no `Ast` in its signature.
- `place(&mut self, ns, name, through_alias) -> Option<bool>` replaces `closure_moves`: `before`, lazily `own` and `mapped`,
  `decide`, then the using-declaration test. `push_lookup_qualifier` gains the arm `Nns::NamespaceAlias` (through_alias).
- A cache `(entity key of N, name, through_alias) -> answer`: REQUIRED on a plan (`DeclIdentityMove`, interior mutability;
  `RefCell` unless something needs `Sync`, step 0), per context for a bare rename. Looked up only, never iterated.
- `write_identity_namespace` honours an explicit `Some(false)` / `Some(true)` under a bare rename as it does under a plan
  (today the rename arm maps by prefix whatever `moved` says; PREDICTED reachable only from `Part::At`).

UNCHANGED on purpose: the rename arm of `write_identity_namespace` for everything that is not a qualifier part, with
`RenameCollision`; the bare entry validates no destination. The using-declaration path keeps the head's rule (section 5). The
bytes of a kept qualifier are those of `Work::Nns` (PREDICTED; pinned by the empty-plan test).

THE BARE-RENAME ENTRY stays a thin public wrapper: `decl_identity_key(ast, sm, d, Some(rename))` = placement and qualifiers
of the plan that selects the namespace at `from`, minus destination validation, plus `RenameCollision`. What the client must
change: nothing breaks at the API. Its three uses of `definition_candidates(.., Some(rename))` read the qualifier code only
through `decl_identity_key` of each candidate and each found declaration (a candidate whose own signature holds an unresolved
namespace-qualified name; a found using-shadow, through `using_qualifier_part`) (PREDICTED). After this pass a candidate's key
can be absent where it had a value (rows D1, D2, R3, N1, C1) and present where it was absent (U1): the "expected key" use must
treat an absent key as unknown; the test `key(Some(rename)) == key(None)` stays sound in the direction "equal means
independent of the move"; the `is_none()` test must be checked by its author against the new refusals. The client should
move these three to `definition_candidates_after_move` on the whole plan, which also validates the destination.

## 4. Agreement with the merge unit and with the stays unit

The merged-set case, one answer on a tree with both units:
- the PLAN is accepted by the merge unit (overloads that differ are apart);
- a READER whose unresolved qualified name reaches the merged set is refused by THIS unit: the arriving reader by D1, the
  staying reader by A1. A reader whose name resolved to one function before and is a set after gets different keys by tree
  form, with no code of either unit involved.
- the merge ruling's sentence "the client sees a different row, never an equal one" is FALSE on the merge unit alone when
  the destination's name was already unresolved before the move (two overloads or a template in `acme`: both keys are name
  plus qualifier `acme`, equal; PREDICTED) and becomes true with this ruling (row A1).
- `a_signature_that_finds_the_merged_set_changes_its_key` (present on the integration branch) still holds with this unit
  merged (PREDICTED): `acme::f` is one non-template function before, so `q` is keyed by entity and never reaches the
  qualifier code. Its doc comment ("a signature holds the overloads its qualified name finds") is not what the key does;
  correct it where the units meet, and add the twin: the same program with `int f(long);` also in `acme` gives
  `UndecidedQualifier` for `q`.

Row 8 of the merge ruling's section 9 (`p { using acme::f; using legacy::f; }`, accepted for a member list "as the qualifier
limit predicts"): this unit removes that limit. `using legacy::f` is placed by what it found, a listed member of `legacy`,
so its key gets the qualifier `acme`, `check_other_scopes` sees a changed key and `repeat` answers `DifferentTargets`
(PREDICTED; this is already so on any tree that holds this unit's head). The member-list pin of that row flips to the ruled
answer when the units meet; it is the answer the merge ruling wanted.

One change the meeting needs in `movement.rs` (three lines, with a test): `check_other_scopes` and `repeat` call
`declaration_key(d)?`, so a staying using-declaration whose named set splits (`UndecidedQualifier`) refuses the WHOLE PLAN as
soon as its scope holds a second introduction of the name (PREDICTED), for example
`namespace legacy { int k(int); int k(long); } namespace p { using legacy::k; int k(char); }` with `k(long)` staying.
RULED: an introduction whose key refuses with `UndecidedQualifier` is skipped there (it has no key, so it repeats nothing and
cannot share one); every other error propagates as today.

The second stays ruling (templated friends): nothing in it changes this rule. It changes inputs only: which declarations
`moves` calls moving (a defined friend bound to its class), and more plans exist (no refusal for a friend in an unnamed
namespace). Its sentence "nothing in an unnamed namespace has a key or a destination path" agrees with rows U1 and U2: a
member of an unnamed namespace is an ELEMENT of a set and needs `moves`, never a path. If `lookup_local` also returns hidden
friends (step 0), a friend that stays apart from the others splits a set: fail closed, accepted.

## 5. The using-declaration's own qualifier (WP-6933)

A using-declaration's key holds its scope, its qualifier and its name, not its targets (the merge unit compares targets for
repeated introductions and pins an equal key for a staying using-declaration whose set grows). Its found set is its own
shadows: recorded per declaration, not shared, true at its point of declaration. So it keeps the head's rule
(`using_qualifier_part`, `placed_qualifier`, `outer_qualifier_part`), on the one predicate, and gets NO arrival or
destination refusal. A wrong answer here is never a false equal, only a using-declaration that reads as removed and added.

| Case (merge ruling, section 5) | Answer of the head's rule (all PREDICTED) |
|---|---|
| the using-declaration moves or stays, its target stays in a selected namespace (first measured program: `k` on the stays list) | kept `legacy` (the member found stays): cured |
| the target moves, the using-declaration stays | the target's landing path |
| both move | the target's landing path |
| the target is found through an inline namespace of the nominated one | as a member: follows the target (second measured program, the listed enumeration: an enumerator is a member of the enumeration's namespace, `acme`: cured) |
| the target is found through a using-directive | the nominated namespace's own placement when it moves, or when it stays and everything found stays; a staying namespace with a moving find refuses (row R3's reason) |
| the named set splits | `UndecidedQualifier` for the using-declaration; each shadow's key is placed by its own target |

Deviations from the merge ruling's draft table: the reason code of the split case is `UndecidedQualifier`, not
`Unkeyable(using)`; the directive case refuses where that table wrote "own placement" for a staying namespace with a moving
find. RULED: WP-6933 is not a code package. Its two measured programs and the six rows above become tests of THIS pass (they
need a stays list). The unnamed-namespace fault of the using-declaration path is the predicate's and goes with `map_moves`.

Base: this pass needs stays lists (rows S2, S3, R5, this section) and meets the merge unit in row 8 and in
`check_other_scopes`. My default: build it on `ext/wp-6908` plus ONE merge of the merge unit's head (which holds the stays
unit), land it third. Building on main alone leaves the stays columns of the grid for a later package, which is the split I
would avoid. The order is decided in section 10.

## 6. Tests

(a) GENERATED GRID, `decl_identity_move/qualifier_grid.rs` with the pinned table `qualifier_grid.txt`, after the pattern of
the merge unit's `grid.rs` (each cell parses the source and the text of the edit separately). Axes:
- spelling of the reader `template <class T> auto f(T t) -> decltype(Q::k(t));`: `in::k`, `legacy::in::k`, `::legacy::in::k`,
  an alias of `legacy::in`, `acme::in::k` (a staying reader of the destination), `u::k` and `::k` through a using-directive,
  `legacy::k` with k in an inline child;
- where k lives: direct member, inline child, unnamed child, behind a using-directive (to a sibling under `from`; to a
  namespace outside), a using-declaration in N (of an outside target; of a sibling's), an enumerator; one or two overloads;
- what the destination holds: no namespace, an empty one, a k (direct, inline, unnamed, behind its own using-directive, by a
  using-declaration);
- the map: bare rename, whole plan, whole plan with one overload staying, with all staying, member list of the k, member
  list of one k, a listed inline namespace, the empty plan;
- the reader moves or stays; direction: every answered cell is also run backwards on its edited text.
ORACLE, mechanical, kiln only. A pure function writes the edited text of a cell for BOTH spellings of the reader (own path,
mapped path): every declaration in a namespace block at its landing path, order kept, a using-directive that goes along
re-pointed with its namespace. For each: parse, read the reader's key and its found set (the `Closed` set of
`definition_candidates(.., None)`; before the move the same set through the plan's keys). Then:
- answered Q: the edited text spelled Q has no error, the key under the map equals the edited key, the found sets agree;
- refused: the error is `UndecidedQualifier` and nothing else; if some spelling parses with an agreeing set, the cell is a
  LOST EQUAL (uppercase letter) and must fall in a listed class L1 to L6 by a predicate on the cell, like `allowed_clash`;
- never: an answer whose edited unit finds another set (the test panics with "false equal");
- empty plan: every key byte-equal to the key with no map; bare rename: equal to the whole plan's key, or absent where the
  source text declares something under `to`.
Keep it under about 2,500 cells; level 19 on a diagonal only.
(b) `decide` table test in `kiln_sema`: every arm and guard with hand-made sets. This kills arm mutants without a program,
which is the cure for arms no program reaches.
(c) Mutants, each killed by a NAMED test listed in the PR text: `moves` answering "stays" for a member of an unnamed namespace;
`members` without its stay half, without its arrive half; `at_mapped` with no existing namespace (D1); `at_own` with no
arriving namespace (A1); inline children of either side not followed; directives of a selected stay side followed;
directives of an unselected arrive side followed; UNSURE treated as sure (R3); UNSURE refusing with nothing named k behind
it; the kind dropped from the comparison (cell: a listed member of an inline child that the destination reaches only through
its own using-directive); `own` and `mapped` tried in the other order; the using-declaration test dropped (C1); the alias
arm trying both paths; the cache keyed without the name.
(d) Pins: `qualified.tsv` as it is (taken on main, never regenerated from the branch); a new test
`an_empty_plan_writes_the_keys_of_no_map` over every program of `qualified.rs`, `qualified_closure.rs` and the grid's sources:
`DeclIdentityMove::new(.., &[], &[])` gives for every declaration the bytes of `decl_identity_key(.., None)`, and no error
where that gives a key.
(e) For each FORM of `qualified.rs` (noexcept, requires-clauses, default template argument, array bound, variable and alias
template, member forms) one program of row D1: refused. All forms pass through `push_written_lookup`, this proves it.
(f) Tests of `qualified_closure.rs` whose expectation changes are named in the PR text with the row that changes them;
expected: R2 (`a_using_directive_out_of_the_source_path_refuses_the_key` becomes mapped) and any S3 or C2 program. A changed
expectation that is not one of the "regained" rows of section 2 is a STOP.
No sweep over the whole corpus; `cargo test -p kiln_sema`, the move's test binary of `kiln_driver`, `kiln_parse`, fmt, lints.

## 7. Spec sentences (kiln's rule; examples only as measured)

For `spec/ast.md` 18.12.9, replacing the paragraph of the head:
- Under a namespace map, the namespace qualifier of a name whose lookup the tree leaves unresolved is written at the
  namespace's own path or at its mapped path. It is written at its own path when, in the unit with the map applied, the name
  reaches from that path the declarations it reaches in the unit as parsed, each as a member or each through a
  using-directive as before; otherwise at the mapped path when the same holds there; otherwise the key has no value
  (`UndecidedQualifier`).
- The unit with the map applied holds the declarations of the unit as parsed and no other, each in the namespace the map
  gives it, in their order. A using-directive goes with the namespace that holds it. A using-directive that stays and
  nominates a selected namespace is not followed: a name that reaches a declaration through it has no key.
- Both sets are read at the end of the unit, without the rule that a member hides what a using-directive reaches.
- A using-declaration among the declarations reached must keep what it names, by the same test for the namespace its own
  qualifier names. Through a namespace alias only the placement of the aliased namespace is tried.
- A name without a qualifier, and a name that resolves to one entity, are not subjects of this rule.
- The rename of a whole namespace answers as the plan that selects the namespace at its source path. A plan that selects
  nothing writes the bytes of no map.
- Examples, each marked "measured" and written only after its test ran: the reported program (mapped); the same with a
  second overload already at the destination (no value); every overload of the name on the stays list (kept).
18.12.10, the row of `UndecidedQualifier{ns, name}`: "the name reaches the same declarations from neither path". No list
that claims to be complete; no statement about another compiler; advice for the user: qualify the name where it is declared
or keep the overloads of one name together.

## 8. Step 0 (before building; reported in a few lines; any disagreement with a PREDICTED answer is a STOP)

1. Is there a program whose unresolved name with a namespace qualifier has an EMPTY set at the end of the unit (candidates:
   a dependent member expression `t.N::k`; a name found only as a hidden friend)? If none, rows E1 and E2 are covered by (b).
2. Does `lookup_local` return hidden friends and block-scope externs? Does `ast.lookup.using_directives(n)` list the unnamed
   namespace of `n`, and how is it told from a written directive?
3. The tree form of `N::k(t)`, dependent argument: one non-template function, one template, two functions (three keys with
   no map). This fixes which readers the rule covers.
4. At the head, before any change: every program reported against the head (the three earlier-use programs, the two
   staying-directive programs, both unnamed-namespace programs, the destination program, the second-directive program)
   under bare rename, whole plan, and member list where it applies; write the answers beside section 2's rows.
5. At the head: empty plan against no map over the programs of `qualified.rs`: any differing byte, any refusal.
6. Alias: do `A::k(t)` and `legacy::in::k(t)` have different keys with no map (is the alias in the canonical qualifier)?
7. Nested paths (`to` under `from`, `from` under `to`): one grid row each. If a cell disagrees with its edited unit, RULED in
   advance: every qualifier refuses when the two paths nest; do not patch the walker.
8. Does anything require `DeclIdentityMove: Sync` (decides `RefCell` or a mutex for the cache)?
9. On a tree with the rebuilt merge unit and this unit's head: row 8 for a member list; the plan of the reverse direction of
   `x-undecided-qualifier` (does plan construction refuse it?); the `check_other_scopes` program of section 4.
10. Does `definition_candidates(.., None)` answer `Closed` for the grid's reader in the source and in the edited text? If
    not, name the reading the oracle uses instead before writing the grid.
11. The two measured programs and six rows of section 5 on a tree with stays lists, at the head.

## 9. Cut

NOT cut: the rule is one comparison; a pass that only added the two missing refusals to the head's arms would build what the
next pass removes. Cut OUT of this pass: forwarders in the plan (L1); the position exception for L3; making the bare entry a
validated plan or removing `RenameCollision`; any change of the using-declaration rule beyond the predicate.

## 10. Decisions

1. Base: `ext/wp-6908` plus one merge of the merge unit's head (which holds the stays unit). The unit lands after the stays
   unit and the merge unit.
2. The split set (class L1) gets no unit now: a plan that carries the using-declarations an edit adds is built by need.
3. The reverse direction of the outcome pair `x-undecided-qualifier` (class L3) stays unknown; no unit now.
4. The bare-rename entry stays as the thin wrapper of section 3. A client that reads candidate keys under a bare rename
   treats an absent key as unknown; the whole plan with `definition_candidates_after_move` is the recommended entry.
5. The `movement.rs` change of section 4 is built by this pass.
6. The reason code of a using-declaration whose named set splits is `UndecidedQualifier`.
7. WP-6933 is not built as a code package: its programs and the rows of section 5 are tests of this pass.

## 11. Corrections after step 0 (measured; they override sections 2 and 3 where they differ)

1. ALIAS. The canonical qualifier of an unresolved name drops a namespace alias: with no map, a name written through an
   alias and the same name written with the namespace's path have the same key bytes (measured). So there is no alias arm
   and no `through_alias` in `decide`: a reader through an alias is a reader of the namespace its canonical qualifier names,
   and both paths are tried. This is sound by the argument of section 1: the key answers a path only when the planned unit
   reaches the same set from it; an edited unit whose alias resolves to that path has that set, and one whose alias resolves
   elsewhere has other qualifier bytes. Row N1 and class L5 are dropped.
2. CHILDREN BY PATH (step (i) and step (ii)). Pairing an inline child of the stay part only with a SELECTED inline child of
   the arrive part gave false equals (measured, a staying reader of the destination whose key was kept): a listed member of
   an unselected inline child landing in an inline child that exists at the destination; the namespace at `from` landing in
   an inline child of a namespace above `to`; the same where that child does not exist at the destination. The rule: the
   children of a side at path X are found by path. For each child name c, the stay part is the child c of the side's stay
   namespace, and the arrive part is the namespace S' of the parse with map(path S') = X::c, whether or not the side itself
   has an arrive part. `members` filters by `moves` as before. The child is followed as inline when its stay part exists and
   is inline, or when it has no stay part and S' is selected and inline. A child with no stay part whose S' is not selected
   (a member listed out of an unselected inline or unnamed child, with no namespace at the landing path) is UNSURE if
   anything named k is there: class L4 is exactly this case. The unnamed child is paired the same way: the unnamed namespace
   of the stay part and that of a selected arrive part are one namespace in the planned unit.
3. An empty set at the end of the unit is reachable (a dependent member expression with a namespace qualifier), so rows E1
   and E2 have programs, and the empty-plan test covers them.

## 12. Two more regained rows (measured after the walker was built)

Both follow from section 2 (a using-declaration's shadow counts as itself; what it names is no element of the set), and
both were refused before. Measured at level 22: in each program the key of `f` under the move equals its key in the
edited unit, and the set the name reaches is the one shadow before and after.

- **S4 through a listed shadow.** `legacy { in { k } u { using in::k; } f: u::k }`, with `k`, the using-declaration and
  `f` listed and `u` not selected: the stay part `legacy::u` no longer has `k`, the arrive part `acme::u` has the
  shadow: mapped, `acme::u`.
- **C3, the mirror of C2: the shadow stays and its target moves.** `namespace u { using legacy::in::k; }` with `legacy`
  selected whole or renamed: kept, `u`. `legacy::u { using in::k; }` staying, with `in::k` and `f` listed: kept,
  `legacy::u`.

Their edges stay refused and are tested beside them: a shadow that names an overload set of which only a part moves
(the split set, class L1), and a listed shadow that arrives beside a `k` its arrive namespace already has (not equal to
`before`). The grid has a cell for each row.

## 13. One more class of lost equals: hiding (L7) (measured on the generated grid)

The rule reads the set a qualified name reaches WITHOUT hiding: the direct members of the namespace and what its
using-directives and its unnamed namespace reach are one set. Qualified lookup hides: where a direct member `k` exists,
what a using-directive or the unnamed namespace reaches is not looked at. So row D1's last column is wrong as written
('no equal lost'): an equal IS lost where a direct member arrives beside, or stays beside, a `k` that is only reached
through a using-directive or the unnamed namespace. Example: `acme::in` holds a `k` in its unnamed namespace,
`legacy::in::k` arrives as a direct member: the rule refuses (the set changed), and in the edited unit `acme::in::k`
finds exactly the arriving `k`, the same set as before. The same when the hidden `k` is on the source side and only the
visible one moves.

The answer stays the refusal (fail closed). The class is listed as L7, with a predicate on the program (a direct
member and a using-directive or unnamed namespace meet in the namespace asked, or in one a using-declaration names,
before or after the move), a named test for each side that also states the edited unit's set, and its count among the
grid's lost equals. Regaining it is a later unit, by need.

