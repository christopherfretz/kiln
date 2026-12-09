# WP-4999 design: caller events as a per-instantiation set with links

Baselines: base = b389d5bdfa77 (WP-4987), flat = cde9c136 (flat lists, hashed bookkeeping),
head = e377a6fd (flat lists + serial intervals). This replaces the bookkeeping of all three.

## 1. Diagnosis

A flat list copies every event of a nested instantiation into each enclosing one, so one miss
exists in many lists and has no identity. Every defect found so far is a consequence:

- Reusing outer K and then nested M gives the caller M's miss twice unless something remembers
  that K covers M. Head remembers it with transient serial intervals, on the keyless path only:
  the keyed path counts 2, and after a PCH/BMI restore the intervals are gone.
- The keyed path has a second, older order dependence (base, flat and head alike):
  `replay_inst_caller_events` returns when the caller scope already received the entity, without
  giving the events to the instantiation frames open between the scope and the reuse. Key S
  uses M, then instantiates K, which reuses M: `E(K)` lacks M's events, and a later key that
  reuses K records fewer delegations than if it had instantiated K itself.
- Whether a frame captures a miss depends on the caller key's running count
  (`scope.misses == mark.misses`, `mark.misses == 0`), so a list's content depends on which
  key happened to instantiate the entity first.
- Copies make capture O(depth) per event, replay O(list x open frames), storage O(n x depth).

## 2. The rule

For an instantiation `I = (first declaration, reach)`, `E(I)` is an insertion-ordered **set**:

- `Edge(d)`: a delegation of an attempt whose home is I;
- `Miss`: present when at least one attempt whose home is I reached a lookup without
  committing a key (at most one per instantiation);
- `Inst(J)`: an instantiation J with non-empty `E(J)` completed in I, or was reused in I.

**Home.** The home of an attempt event, of a completing instantiation and of a reuse is the
innermost open instantiation frame with a reach (`inst_reach_of`) at stack index >= the caller
floor. The floor is unchanged (`inst_caller_floor`: above the frame of the innermost key scope
that owns a frame, never below the innermost suspension depth; none while an image is built or
an alias root / shadow alias is replayed). An event is recorded at its home only; enclosing
instantiations hold the `Inst` link, not a copy. With no home the event belongs to the caller
key alone (a *root* event) or, without a recording caller, to nobody.

**Visit.** A recording key scope S visits I when I's frame completes with S as its caller
(`deduction_caller_mark`), or when S requires the completed entity again (the existing reuse
points). Visiting I visits every J linked from I, transitively; S visits an instantiation at
most once (`inst_given_set`). On a visit, in pre-order over `E(I)`: each `Edge` is delegated to
S (`key_scope_delegate_to`, which already keeps an edge once), `Miss` adds one to `S.misses`.

**Count.** `S.misses` = its root misses (rules unchanged: a rejected attempt charges once unless
`S.misses` moved since the attempt began; a cached selection charges only when `S.misses == 0`)
+ the number of distinct visited instantiations that hold `Miss`.

Completion and reuse run one function (`reach_inst`, section 4) on the keyed and keyless paths.

### Why it is independent of order

- `E(I)` is a function of I's own instantiation. What is homed at I is decided by the frame
  stack, the frame-owning scopes and the suspensions inside I's extent. It does not read any
  caller scope's state, and a nested J contributes the same `Inst(J)` whether J ran inside I or
  was complete before (in both cases only if `E(J)` is non-empty and J is not shielded).
- The set S visits is the link closure of what S itself instantiates or reuses: a set. The
  count is the cardinality of its miss-holding subset; the delegations are a first-occurrence
  pre-order, which equals the order a first run under S produces (nothing is recorded at a
  parent home while a child frame is open, so the link sits where the child's events sat).
- The root rules read only `S.misses`, and S's own sequence of operations is the same in every
  order; each step changes `S.misses` identically whether the entity is completed or reused.

Consequence: a repeat no longer gets `s.misses > subst_misses(existing)` (a `diverged` mark)
from instantiation order alone.

### Why it is identical with `-include` and a PCH/BMI prefix

The only state consulted is `E` itself. Links are part of `E` and are carried with it; visited
sets live in key scopes, which never span a prefix boundary, and no frame is open across it.
No serial, interval or liveness table exists any more.

Serialized state: the new `CallerEvent::Inst` variant inside the existing
`subst_inst_caller_events` (PCH) and `inst_caller_events` (image) tables; bump `FORMAT_VERSION`
and `IMAGE_VERSION` to the next free numbers. A rule that counts a covered nested instantiation
once needs the covering relation after a restore; the link is that relation in its smallest
form. The alternative without it (saturate a key's instantiation-borne misses to one bit, keep
flat sets) fixes the double count but must replay into every open frame on the keyed path too
to close the second defect in section 1, which is the cubic fan cost again.

## 3. Spec text (spec/ast.md §18.9.3; mirror the sentence in §18.14.12)

Replace from "the caller's key receives the delegations and misses" through
"(an edge once, each miss counted)" with:

> the caller's key *visits* the instantiation, whether it first ran under a recording key scope
> or with none. Each instantiation keeps, per entity (its first declaration) and reach, a set of
> caller events in the order first given: the delegations of the attempts that ran in it; one
> miss when any such attempt reached a lookup without committing a key; and a link to each
> instantiation that completed in it or that it reused, when that one has events. An attempt, a
> completing instantiation and a reuse belong to the innermost instantiation open above the
> caller floor (the frame of the innermost key scope that owns a frame, and the depth of the
> innermost `key_scope_suspend`); enclosing instantiations hold only the link. A key visits an
> instantiation when it completes under the key or when the key requires the entity again
> (...the existing list of reuse points...), and with it every instantiation linked from one it
> visits, each once per key: it records the visited delegations in that order, each once, and
> counts one miss per visited instantiation that holds a miss. The events of an instantiation do
> not depend on the key under which it first ran, nor on whether a nested instantiation ran in
> it or was reused, so a key's delegations and miss count are the same in every instantiation
> order.

Carriage sentences: "writes them all, links included (`FORMAT_VERSION` n)"; for the image:
"one with an event the image or the importer cannot map, or with a link to an instantiation
that is left out, is left out whole". Rollback: "... or linking to an instantiation whose
events are dropped". Keep "only while keys are recorded (zero allocation when keys are off)".

## 4. Implementation

### kiln_ast
- `CallerEvent::Inst(DeclId, InstReach)`.
- `note_inst_caller_event(entity, reach, event) -> bool` (true when inserted): every kind is
  kept once (linear scan up to 16 events, then the hash index; rename `inst_caller_edges` to
  `inst_caller_seen: FxHashMap<_, FxHashSet<CallerEvent>>`). Refuses a self link.
- Delete `note_inst_caller_events_bulk`.
- `truncate_subst`: an `Inst` target must be live like an edge template; afterwards drop every
  list that links to an entity without a list, to a fixed point (shared helper
  `drop_dangling_inst_links`). Invariant: a link target always has a list.
- PCH restore validation (`written_refs_carry.rs`): no repeated event of any kind, no self
  link, link target id in range and present as a list.

### kiln_sema/written_keys.rs
- `inst_event_home(caller: Option<KeyScopeId>) -> Option<(DeclId, InstReach)>`:
  `frames[floor..].iter().rev().find_map(reach)`. Stops at the first reach frame; the frames
  above it own no key scope, so the scan is bounded by source nesting and never costs more
  than base's walk over all crossed frames. No per-frame serial or anchor.
- `note_attempt_edge(mark, ..)`: valid recording mark: `key_scope_delegate_to` (unchanged,
  live), then record `Edge` at the home. `None`: record at the home. Stale mark: nothing.
- `note_rejected_deduction_miss(mark)` (second parameter removed): valid recording mark and a
  home: record `Miss` at the home, do not touch `S.misses` (S counts it when it visits the
  home at its completion). Valid mark, no home: the root rule as today. `None`: record at the
  home if any. `note_cached_deduction_miss(Option<mark>)`: the same, with root rule
  `mark.misses == 0`. Delete `note_keyless_cached_deduction_miss`; `has_inst_caller_target`
  becomes `inst_event_home(None).is_some()`.
- `reach_inst(key)`: `caller = deduction_caller_mark()`; if there is a home `h != key`, record
  `Inst(key)` at h; if there is a caller, `visit_inst(caller, key)`. The link is recorded
  whether or not the caller has already visited `key`.
- `visit_inst(scope, root)`: return if `inst_given_set` has root; iterative pre-order with an
  explicit stack of `(key, cursor)` (chains are thousands deep; lists are not mutated by the
  walk); mark each instantiation in `inst_given`/`inst_given_set` before descending (this also
  makes the walk safe on a cyclic graph, which an import merge could produce).
- `replay_inst_caller_events(entity, reach)` (call sites unchanged): keep the guards (events
  exist, entity not on the stack), then `reach_inst`.
- `complete_inst_frame(entity, kind)`: if any events exist, the kind has a reach and `E(key)`
  is non-empty, `reach_inst(key)`. Called by `pop_inst_frame` after the pop, and by the two
  pops of a resumed definition frame in `templ/pending.rs` (a resumed frame is a home for the
  definitions it required and can gain links after its first completion).
- `key_scope_truncate` and `KeyScopeMark::given_len`: unchanged.

### Removed
`InstFrame::serial`, `next_frame_serial`, `keyless_inst_live`, `keyless_inst_replayed`,
`completed_inst_intervals`, `keyless_inst_intervals`, `keyless_inst_misses` (and the attempt's
copy), the interval types and helpers, `capture_inst_caller_event`.

### Module image (bmi_image/refs.rs)
- Record event: `Miss | Edge(DelegRec) | Inst { entity word, reach }` with its own tag byte.
- Writer: build records as today (a link whose entity has no record word fails the record),
  then drop records linking to a record that is absent, to a fixed point.
- Reader validation: link word valid, not `LEX_TU`, reach valid, target record present, no
  repeated event. Importer: map all records, drop those with an unmappable event, then those
  linking to an entity with no list in the importer, to a fixed point; insert through
  `note_inst_caller_event` (idempotent, so an entity carried by two images merges cleanly).

### Kept, with complexity
- `inst_caller_events` map and its hash index: O(1) insert, storage linear in direct events
  plus links (deep chain of n: about 2n events; flat: n^2/2).
- `KeyScope::inst_given` + `inst_given_set`: O(1) membership.
- Capture O(1) per event; completion O(1) keyless, O(|E(I)|) keyed; keyless reuse O(1);
  keyed reuse O(unvisited instantiations + their events), each pair (scope, instantiation)
  once. Fan (outer recursion reusing a deep chain at every level): n links in total, one
  O(n) walk for the key that reuses the top. Expected within 1.1x of base at n = 100..800.

## 5. Differences from cde9c136

Root events (no instantiation between the key and the attempt), delegation sets and delegation
order are unchanged. Miss counts (`unaccounted=`) change only as follows; every changed golden
line must be attributed to one of these in the change description:

- D1 an instantiation holds at most one miss (flat: one per rejected attempt, and copies).
- D2 a key counts an instantiation's miss once however it is reached: K then nested M gives 1.
- D3 a miss at a frame home no longer reads the key's count: an attempt rejected in C after a
  nested D took a miss marks C as well (+1); a cached-selection miss in C under a key that
  already had misses marks C (+1); a keyless miss inside a suspended region no longer
  suppresses the enclosing attempt's miss.
- D4 a reuse inside a new instantiation links even when the caller key already received the
  reused entity: later reusers of the outer one gain the delegations and misses flat dropped.
- D5 an entity carried by two imported images no longer doubles its misses.

Not changed, and still dependent on which definition first required it: a definition taken
from the end-of-unit queue is linked under the resumed frame of its requester, as flat copied
its events there.

## 6. Tests

1. Unit, `written_keys.rs`: K encloses M, M holds a miss and an edge. (A) key scope over
   consumer_a reuses K then M; (B) consumer_b keyless reuses both, then a key reuses
   consumer_b; (C) a key instantiates consumer_c, K2, M2 itself and reuses M2; (D) as A with M
   then K. Assert misses == 1 and equal delegation lists in all four.
2. Unit: key S reuses M, then instantiates K, which reuses M: `E(K) == [Inst(M)]`; a second
   key that reuses K receives M's edge and miss (D4).
3. Unit: the head tests' shielding controls (a `Skip` scope or a suspension depth between):
   no link, nothing recorded below the shield.
4. Unit, kiln_ast: dedup of `Miss`/`Inst` past the linear limit; rollback cascade; restore
   validation rejects a repeated miss, a self link, a dangling link. Unit, image: round trip
   with a link; writer and importer cascades; a double import is idempotent.
5. Conformance pair `written_refs/inst-miss-keyed-first.cpp` / `-keyless-first.cpp`: consumer
   uses outer K and nested M, M's instantiation holds a miss (an attempt rejected without a
   key; the keyed-first dump must show the consumer key with `unaccounted>=1`). The files
   differ only by `static_assert`s that instantiate K and M first; the `keys` lines of the
   consumer must be byte-identical. Driver test in `written_refs_carry.rs` on the same
   source: `-include` vs PCH vs image dumps equal, at compat 19 and 22.
6. Conformance pair for D4: `f` uses `M<T>` then `K<T>` (K derives from M), `g` uses `K<T>`;
   calls in both orders; `g`'s key lines identical.
7. `wp4999_deep_keyless_instantiation_chain_perf` with its 10 s cap and the fan == direct
   delegation check, plus a deterministic bound: total stored caller events <= 3n for the
   deep and the fan source (catches copying without a timer).
8. Existing goldens: regenerate; only `unaccounted=` values (D1..D3) and delegations gained
   by D4 may change. The source shape that yields a keyless rejected attempt for test 5 is
   not fixed here: confirm it from the keyed-first dump before writing the pair.

## 7. Riskiest point

A flat list survives a missed hand-off because every enclosing frame holds a copy. Here an
instantiation's events reach later users only through the one link written by
`complete_inst_frame` (or the reuse). A reach frame that leaves the stack without that call
(a raw `inst.stack.pop()`, a resumed frame, a new frame kind) silently cuts its whole subtree
from every later key: fewer delegations and misses, with no divergence to flag it. Likewise a
miss recorded at a frame home is counted by the key only at that frame's completion. Guard:
route every pop of a reach frame through the one hook (grep the five `stack.pop()` sites), a
unit test per reach kind (class, member class, variable, initializer, static member, function,
member function) that a parent or a key receives the child, and tests 5/6 end to end.
Second: D1 and D3 move `unaccounted` on existing goldens; attribute each line.
