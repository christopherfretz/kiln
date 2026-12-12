# WP-5127: keys formed only while trying a discarded overload candidate

Status: design, with a measured prototype on base 8c5d72a07.
Scope: spec/ast.md §18.14 (substitution keys), `kiln_sema` overload resolution and key scopes,
`kiln_ast` keyed table, PCH and module images.

## 1. Summary

Downstream refactoring tooling compares the substitution keys of a unit before and after an edit. A
key on one side only is a gate. Some one-sided keys are harmless by construction: they were formed
only while overload resolution tried a candidate that it then removed from the viable set. Moving
that candidate out of the set removes the key and changes nothing else.

This design adds a **discarded-only mark**: a side table of the keyed table that says, for a key,
"every use of this key in this unit is inside the trial of a candidate that was discarded as
non-viable", and names the outermost such candidates and the calls they were tried for.

The mark is decided at the end of the unit by **liveness over a use graph**, not by a flag set at
formation. That is what makes it independent of memoization order. The rules are fail-safe: whatever
the graph does not understand is live, and live means unmarked. The mark adds information only. It
never touches keys, rows, attempts, places, charges or certification: the dump of a unit with marks
is byte-identical to the dump without them once the mark lines are removed.

Measured on the prototype: the request's key is marked and names the candidate and the call; the
viable-loser contrast has no mark on any of the candidate's keys; the answer is the same in both
orders of every twin. On the `bits/stdc++.h` C++20 census 1106 of 8738 keys are marked at
`-fclang-compat=22` and 1778 of 9623 at 19, about nine tenths of the keys that vanish when the
discarded trials are not run. A two-pass check (rerun with every always-discarded
trial skipped; a marked key must then be absent) finds no over-mark on any input. Cost with keys
on: CPU time within the noise of the measurement, peak memory up 1 to 2.6 % (2 to 4 MB); nothing
with keys off.

## 2. The request

Reduced from real code. `clang++ -std=c++17` accepts it.

```cpp
#include <string>
#include <type_traits>
#include <utility>
namespace legacy {
struct Meta { int d; };
template <class F> struct ref;
template <class R> struct ref<R()> {
  template <class C, class = std::enable_if_t<
      std::is_convertible<std::invoke_result_t<C &>, R>::value>>
  ref(C &&) {}
};
int begin(const char *, ref<std::string()>) { return 1; }
int begin(const char *, ref<Meta()>) { return 2; }
int scope() { return begin("x", [] { return std::string("detail"); }); }
}
int main() { return legacy::scope() == 1 ? 0 : 1; }
```

Trying `begin(const char *, ref<Meta()>)` completes `is_convertible<std::string, legacy::Meta>`,
`enable_if_t` fails, the candidate is discarded. The unit has the key "base-clause of
`is_convertible<std::string, legacy::Meta>`" and nothing says that only a discarded candidate formed
it. When the candidate moves to another namespace the key disappears and the chosen callee is the
same.

Wanted: a mark on every key formed **only** while trying a candidate that resolution discarded as
non-viable (failed deduction, failed substitution, unsatisfied constraints, no conversion: anything
that removes it from the viable set), naming the call.

Not to be marked:

1. a key that any other use in the unit also forms or reuses, in either order;
2. any key of a **viable** candidate that only lost the ranking. Contrast: give `Meta` a constructor
   from `std::string` and write `begin(const char *, ref<std::string()>, int)` and
   `begin(const char *, ref<Meta()>, long)`, called as `begin("x", lambda, 0)`.

A wrong mark turns a real gate into evidence; a missing mark only loses precision. Every rule below
is chosen on that asymmetry.

## 3. Why a flag set at formation is wrong

A key has one identity and is formed once. Everything behind it is memoized: the key itself, the
class instantiation, the function template specialization. So:

- trial first, other use later: the later use hits memos and forms nothing. A flag set at formation
  would stay.
- other use first, trial later: the trial forms nothing. A flag would never be set. This order is
  right by accident, and the two orders disagree.
- the key may be formed inside a class that the trial instantiated; a later viable path completes
  the same class and never opens the key's scope again.

So the question is not "who formed the key" but "is there any use of the key that is not inside a
discarded trial", where a use is transitive: a use of a class instantiation is a use of every key
that instantiation formed.

## 4. The model: a use graph with liveness

### 4.1 Nodes

- a **trial**: one attempt to add one candidate to one candidate set;
- a **memoized entity**: a class template specialization's definition; a function template
  specialization's signature;
- a **key scope**: bound to the key it commits.

Each node has one bit, `live`, which only ever goes from dead to live, and a list of out-edges.

### 4.2 Edges and contexts

An edge `a -> b` says: whatever uses `a` uses `b`. The **context** of a point in the compilation is
either `Live` or a node. Every formation and every reuse reports itself to the current context:

- context `Live`: the target becomes live, and so does everything reachable from it;
- context node `a`: add the edge `a -> b` (or make `b` live at once if `a` is live already).

The context is derived from a stack of entries (trial, frame, bracket). Each entry is stamped with
the depths, at its push, of the instantiation frames, the key scopes, the implicit-member synthesis
stack and the constant-evaluation stack.

- No trial is open: `Live`. This is the fast path and covers almost all of a unit.
- A synthesis or constant-evaluation boundary opened above the top entry: `Live`.
- A key scope opened above the top entry: that scope's node (`Live` if it has none).
- Otherwise the top entry's context.

### 4.3 Rules

**T (trial).** A trial opens when one of the four candidate funnels is entered (function,
function template, conversion function, conversion function template) and closes when it returns.
Its node is created lazily, the first time something is reported under it; about nine in ten of
the census's trials never get one. At the close:

- it pushed at least one candidate and none of the pushed candidates is viable: **discarded**.
  Nothing ever uses a discarded trial's node. It stays dead for ever.
- otherwise (a viable candidate, or nothing pushed): the trial is a **conduit**: an edge from the
  context it was opened in to its node. A viable loser therefore passes its context's liveness on
  to everything it formed. This is the whole of requirement 2.

**F (frames).** When an instantiation frame is pushed inside a trial:

- class instantiation, member class: the class entity's node (rule E);
- substitution steps that are re-run at every use (deduced, explicit and prior argument
  substitution, default template argument, partial specialization deduction, alias template,
  constraint check and substitution, concept check, requirement instantiation): transparent;
- **every other kind** (member function, function body, exception specification, default member
  initializer, static data member, variable template initializer, lambda, deduction guide building,
  enumeration, default function argument, and any kind added later): an opaque `Live` entry. What
  is formed under it is live.

**E (entities).** The definition of a class specialization and the signature of a function template
specialization are nodes found by declaration. Instantiating one inside a trial brackets the work
with an entry whose context is the entity's node. A **reuse** is reported at the existing choke
points:

- a class: every completion request, first or repeated (`link_completion_as`), except a read from
  inside the class's own definition;
- a function template specialization: every hit of the specialization memo
  (`probe_function_spec_memo`), and the specialization's first build
  (`get_function_spec_signature`, `finish_function_spec_explicit`).

An entity with no node is live: it was first formed outside every trial.

**S (key scopes).**

- A scope opened inside a trial under a node context gets a node, used by that context.
- A scope opened for an identity that already has a key uses that key's node; no node means live.
- A variable-initializer or constant-evaluation-body scope never gets a node (live).
- At the close:
  - a new key: the key is bound to the scope's node;
  - the identity already had a live key (no node, or a live one): the scope's node becomes live;
  - the identity already had a dead key: the two nodes are joined (an edge each way);
  - no key committed: the node becomes live, **except** a deduction scope that succeeded, failed
    or was rejected, which stays a conduit of its context. A deduction has no memo of its own in
    any of these outcomes: success is memoized by the specialization (rule E), failure is re-run at
    every use. An aborted deduction (depth limit, unwinding) is live.
- Every attempt stamp (`stamp_attempt`: the single choke point of first placements, repeats and
  cache reuse) reports a use of its key.

**Z (end of unit).** After the last instantiation of the unit: every trial still open is made
live; a key whose node is dead is marked. The marks are computed once, here, from the final bits.

### 4.4 Why both orders agree

`live` is reachability from `Live` over the final edge set. The edge set does not depend on the
order of the uses, because a first formation and a memo hit report the same edge: `stamp_attempt`
runs for a first placement and for a reuse alike, `link_completion_as` runs at every completion
request, the specialization memo is probed at every call. Where a rule cannot guarantee that (an
identity that was live before a trial touched it, a keyless close, an opaque frame) it answers
`Live`, which is also order-free. Nothing is ever cleared from live to dead, so no later event can
create a mark; and at the end of the unit no later event exists.

Set, cleared, overridden:

- **set**: never during the unit. A key is marked at Z if and only if its node exists and is dead.
- **cleared**: the moment any use arrives from a live context, directly or through any chain of
  entities, scopes and viable trials. This is one bit flip plus a walk over nodes that were dead;
  each node is walked at most once in the whole unit.
- **overridden**: never. There is no state that a later event could restore.

## 5. The mark

### 5.1 Where it lives

In a side table of the keyed table. Not on the key: the key is an identity that the consumer
compares across images, and a mark is not identity. Not as an attempt and not as a new key kind:
attempts feed places and the completeness account, and the mark must not.

```
DiscardTrial { candidate: DeclId,      // first declaration of the function or function template
               place: <attempt place>, // the home of the rows of the call, as attempts name it
               at: Loc }               // the candidate set's location (the call, the operator, the
                                       // initializer)
discard_trials: Vec<DiscardTrial>
discard_marks:  Vec<(SubstKeyId, DiscardTrialId)>   // sorted by key
discard_more:   Vec<(SubstKeyId, u32)>              // keys with more roots than are named
```

### 5.2 What it names

The **root** trials of the key: the discarded trials whose own context is live and from which the
key's node is reachable through dead nodes. A discarded trial inside a discarded trial is not a
root; its keys are named by the outer one, the candidate an edit can actually act on.

A key can have several roots (the same failing default argument tried for several calls). Up to 16
are named per key; beyond that the mark stays and carries the exact count of the rest. On the
census that names every root of 84 to 88 % of the marked keys; the others are keys such as
`enable_if_t<false, void>` that hundreds of trials form. A consumer that has to check every call
treats a mark with unnamed roots as a gate.

The trial's place goes through the same sink as attempt stamps, as a `NotedTrial` beside
`NotedAttempt`, created only by one function and resolved when its home is placed. A root whose
place never resolves is dropped **with the mark of every key it roots** (fail closed) and counted.

### 5.3 API

```
subst_discard_marks(key) -> &[(SubstKeyId, DiscardTrialId)]   // empty: not marked
subst_discard_more(key) -> u32                                // roots not named
discard_trial(id) -> &DiscardTrial
subst_discard_marked_len() -> usize
```

### 5.4 Dump

One line per named root, after the key's line, in key order:

```
keys  key=base-clause:std::is_convertible@type_traits:1498:12<std::basic_string<char, ...>, legacy::Meta> discarded-only=candidate:legacy::begin(const char *, legacy::ref<legacy::Meta ()>)@13:5 for=<place>@14:22
```

`candidate:` is the candidate printed as a function key prints, with the position of its first
declaration. `for=` is the place printed as an attempt line prints its place, with the position of
the call. A key with unnamed roots ends its last line with ` more=<n>`. The census dump gains
`census-discarded-only-keys`, `census-discarded-only-roots`, `census-discarded-only-more` and
`census-discarded-only-unplaced`.

## 6. Nesting

| form | answer |
|---|---|
| discarded candidate inside the trial of a **viable** candidate | the outer trial is a conduit of its (live) context, so the inner trial is a root: its keys are marked and name the inner candidate |
| discarded candidate inside the trial of a **discarded** candidate | one dead subtree; every key names the outer root |
| a candidate discarded for one call and viable for another | what both trials share is live through the viable one; what only the discarded attempt formed (its failed-deduction key for those arguments) is marked. Same in both orders |
| candidates tried during the deduction of a template that is itself discarded | substitution frames are transparent: the inner trials, viable or not, hang under the outer trial and everything names the outer root |
| a class instantiated during a discarded trial and completed later from a viable path | the completion request makes the entity live, and with it every key the instantiation formed. Same if the viable path comes first: the entity has no node |
| members instantiated later (bodies, default member initializers, static members, exception specifications, default arguments) | opaque frames: live when instantiated inside a trial, live by default outside one. They can never be marked |
| a function template specialization deduced in a discarded trial and called later | the specialization memo hit makes it live |

## 7. Composition

- **Places and attempts (§18.14.12).** The graph only listens at `stamp_attempt`, at key scope
  open and close, at frame push and pop and at the completion request. It writes nothing there. A
  trial's place is a new record beside the attempts, not an attempt: no key gains or loses a
  place.
- **Holders (WP-5107: a charge follows its holder, never its place; WP-5106: template heads as
  holders).** A marked key keeps its holder and its charge. The root of a mark is not a holder and
  is never charged. The relation "key is rooted by trial" is separate from "key is delegated to
  holder".
- **Delegation (WP-5105 §4.4: settle at the close, reach at the name).** The graph takes its edges
  at exactly those two points, the close of a scope and the stamp at a name. Delegations
  themselves are not used as evidence: they also record what ran inside discarded trials, so
  reading them as uses would unmark nested keys for no reason, and reading them as non-uses would
  be unsound.
- **Completeness account (§18.14.11).** The mark is not an input. `cert`, `unaccounted` and every
  cause are unchanged. A marked key can be certified or not; the consumer combines the two.
- **Verifier.** New checks: a marked key exists; every named root has a candidate declaration and
  a resolved place; no key has both a mark and zero roots; the marks are sorted and unique.

Measured on five runs (the request at 19, the contrast and the operator/constructor/guide test at
22, the library unit at both levels): the dump with marks minus the mark lines equals the dump of
the base compiler byte for byte, diagnostics included.

## 8. Rollback

A rollback of the written-reference table (§18.14.5) drops keys, compacts the key pool and lets
declaration ids be reused. The graph is bound to both kinds of id. Rule: at a rollback, every node
bound to a key at or above the lowest dropped key index, and every entity node of a declaration
above the rollback's declaration mark, becomes live and loses its binding. A surviving key that
was renumbered then has no node, which reads as live. The graph forgets by going live; it never
rebinds.

## 9. Carry

A key that is dead at the end of a prefix can still become live in the unit that uses the prefix.
So an image cannot carry final marks. It carries the **dead subgraph**: the dead nodes, the edges
among them, the key and entity bindings and the trial records with their parents. Live nodes are
not carried: absence means live.

**PCH.** The snapshot keeps key and declaration ids, so the dead subgraph is stored as it is and
the consuming unit continues the same graph.

- trial in the prefix, viable use in the unit: the use reports to a dead node from a live context
  and clears it;
- viable use in the prefix, trial in the unit: the identity has no node; the trial's reuse is a
  use of a live key;
- trial in the prefix, nothing in the unit: still dead at Z of the unit, marked, rooted in the
  prefix's trial, whose place is a prefix place like any carried attempt place.

The prefix's own dump shows the marks as of its own end.

**Module images.** The importer has its own id spaces. With each carried key and each carried
specialization the image stores its dead node, the dead edges and the root trial records. On
import the nodes are matched by identity:

- the importer, or any other image, has the identity live: live wins;
- dead on both sides: the nodes are joined and the roots are united;
- a node, an edge target, a candidate declaration or a place that cannot be mapped: the node
  becomes live, with everything reachable from it.

The snapshot format version and the module image version each go up by one.

The prototype does not carry the graph. A key formed in a prefix is therefore never marked in the
consuming unit, which is the fail-closed half of this section; the other half (viable use in the
prefix, trial in the unit) already gives the same marks with a prefix as with a textual include.

## 10. Measurements

Prototype on base 8c5d72a07, debug build, libstdc++ 14, aarch64.

### 10.1 Matrix

Marked keys / all keys:

| unit | compat 19 | compat 22 | note |
|---|---|---|---|
| request | 68 / 331 | 32 / 295 | `is_convertible<std::string, legacy::Meta>` marked, names `begin(const char *, ref<Meta()>)` and the call |
| viable-loser contrast | 66 / 330 | 30 / 294 | no key of the `ref<Meta()>` candidate is marked; the marks are library keys under trials that really were discarded |
| twin, other use after the call | 67 / 331 | 31 / 295 | the `is_convertible` key is unmarked |
| twin, other use before the call | 67 / 331 | 31 / 295 | same marks as the line above |
| one candidate discarded in one call, viable in another (both orders) | 0 / 4 | 0 / 4 | |
| nested trials (four forms of §6) | 9 / 14 | 6 / 11 | at 22 the outer template of one form is never deduced |
| class reused later, viable path first | 2 / 4 | 2 / 4 | |
| operator, constructor set, guides, viable loser | 9 / 13 | 8 / 8 | the viable loser's keys are unmarked |

The other marks in the request unit are right: for example the keys of
`basic_string`'s string-view constructor template, tried and discarded for `std::string("detail")`.
At 22 a template candidate is not deduced at all when a non-template candidate matches exactly, so
there are fewer trials and fewer keys.

### 10.2 Census

| unit (C++20) | compat | keys | marked | root pairs | keys with more than 16 roots |
|---|---|---|---|---|---|
| `bits/stdc++.h` | 22 | 8738 | 1106 | 8872 | 174 |
| `bits/stdc++.h` | 19 | 9623 | 1778 | 12999 | 210 |
| library unit (variant, optional, functional, ranges, map, with uses) | 22 | 4412 | 669 | 3180 | 40 |
| library unit | 19 | 5681 | 1788 | 5498 | 49 |

By kind on the census at 22: 319 failed deductions, 312 satisfactions, 225 aliases, 156 base
clauses, 76 partial matches, 18 default arguments. The largest sources are the string-view constructor and member templates of
`basic_string` and `basic_string_view`, `__or_fn`, the `error_code` and `error_condition`
comparison operators found by argument-dependent lookup, `std::forward`'s rvalue overload and
`__to_address`.

### 10.3 The two-pass check

Pass 1 records every trial with an identity (candidate set location and kind, candidate, argument
types and value categories, explicit template arguments) and its outcome. Pass 2 runs the same
unit and skips every trial whose identity was discarded every time, leaving a non-viable
placeholder in the set. Then:

- **soundness**: a key marked in pass 1 must not exist in pass 2. A real over-mark has a use
  outside every discarded trial, which pass 2 still runs, whatever identity scheme is used.
- **precision**: a key that is gone in pass 2 and was not marked is an under-mark.

| unit | compat | keys gone in pass 2 | marked | over-marks | under-marks |
|---|---|---|---|---|---|
| every matrix unit | 19 and 22 | 288 and 140 in total | all of them | 0 | 0 |
| `bits/stdc++.h` | 22 | 1236 | 1106 | 0 | 130 |
| `bits/stdc++.h` | 19 | 1954 | 1778 | 0 | 176 |
| library unit | 22 | 711 | 669 | 0 | 42 |
| library unit | 19 | 1980 | 1788 | 0 | 192 |

With a finer identity that adds the three innermost instantiation frames, the library unit shows
4 and 16 keys present in pass 2. They are artifacts of the check: skipping trials changes which
caller instantiates a body first, so the finer identity of a discarded trial is new in pass 2 and
the trial is not skipped. The coarser identity has none, and a real over-mark would show under
both.

The under-marks that remain are led by variable initializers (42 of 130 on the census at 22, 73
of 176 at 19) and what forms under them (§11).

The conduit for keyless deduction closes in rule S was measured on its own. With those closes
live instead, the marks at 19 fall to 964 (census) and 591 (library unit) and the under-marks
rise to 990 and 1389; at 22 almost nothing changes (1106 and 663), because there a template
candidate is rarely deduced only to fail. Neither variant has an over-mark.

### 10.4 Spot check

30 marks of the census at 22, every 31st mark line, were checked by hand against the library
source: the candidate, the call, why the candidate is not viable there and why nothing else in
the unit forms the key. 30 of 30 are right. Examples: `error_code::_Check<filesystem::path>` under
`operator==(const error_code &, const error_code &)` for `_M_path == __rhs._M_path`;
`common_reference<const int &, const int &>` under `basic_string_view(_It, _End)` for
`string_view(__buf, __n)`; `__iter_concept<char8_t *>` formed by completing
`__normal_iterator<char8_t *, u8string>` for a conversion that has only an explicit constructor;
the failed deduction of the deleted out-of-range `std::get` for `std::get<1>(_M_t)`.

### 10.5 Cost

Keys on, no dump, base and marks interleaved, three runs each: median CPU seconds (user + system)
and median peak resident memory.

| unit | compat | base | with marks |
|---|---|---|---|
| `bits/stdc++.h` | 19 | 20.05 s, 146.4 MB | 20.34 s (+1.4 %), 150.2 MB (+2.6 %) |
| `bits/stdc++.h` | 22 | 19.12 s, 148.0 MB | 18.22 s (-4.7 %), 148.9 MB (+0.6 %) |
| library unit | 19 | 6.90 s, 84.5 MB | 6.87 s (-0.4 %), 86.4 MB (+2.2 %) |
| library unit | 22 | 6.82 s, 85.0 MB | 6.79 s (-0.4 %), 86.9 MB (+2.2 %) |

The run-to-run spread of the base alone is 7 % on the census, so the CPU differences are noise. An
earlier session on a busier host measured +7 % on the census at 19 and nothing elsewhere. The
memory difference is steady.

The census at 19 has 149859 trials, 118647 discarded, 11919 with a node, 38207 nodes in all.
With keys off the graph does not exist and every hook returns at its first test.

## 11. Known limits

All of these lose marks, none adds one.

1. **Variable template initializers and constant-evaluation bodies** are live. Their reuse is a
   delegation to the committed key, not a stamp, so the graph cannot see it yet. This is the
   largest remaining barrier (about 600 scopes on the census). Lever: report a use where the
   delegation to a committed initializer key is made, and treat the initializer frame as an
   entity.
2. **Opaque frames** (member functions, bodies, exception specifications, default arguments,
   default member initializers, lambdas, guides, enumerations): live. Each can become an entity
   once its reuse has a single choke point.
3. **Keyless closes** other than deductions: live.
4. **Roots beyond 16** are counted, not named.
5. **Candidates that do not go through the four funnels** (built-in candidates, surrogate call
   functions, taking the address of an overload set, template argument deduction outside a
   candidate set): no trial. Their keys belong to the enclosing context.
6. **Speculative work that is not overload resolution** (a failed partial specialization match, a
   requires-expression that is false): not a discarded candidate; out of scope.

## 12. Test matrix

All at `-fclang-compat=19` and `22`, under `tests/conformance/written_refs/`, checked on the dump.

| test | expects |
|---|---|
| `discard-mark-request` | the `is_convertible` base-clause key and the failed deduction of `ref<Meta()>::ref` are marked, candidate and call named |
| `discard-mark-viable-loser` | no key of the losing viable candidate is marked |
| `discard-mark-twin-after`, `-twin-before` | another use after or before the call: unmarked, identical mark sets |
| `discard-mark-twin-class-member` | the other use reaches the key only through a class completed in the trial |
| `discard-mark-twin-function-spec` | the other use is a call that hits the specialization memo |
| `discard-mark-two-calls-d-first`, `-v-first` | discarded in one call, viable in another |
| `discard-mark-nested-in-viable`, `-nested-in-discarded` | root is the inner, respectively the outer, candidate |
| `discard-mark-deduction-of-discarded` | candidates tried in a default template argument of a discarded template |
| `discard-mark-class-later-member` | class instantiated in the trial, member used later from a viable path; and the reverse order |
| `discard-mark-operator` | binary operator, rewritten and reversed candidates, argument-dependent lookup |
| `discard-mark-ctor-set` | copy-initialization and direct-initialization constructor sets, conversion functions |
| `discard-mark-ctad` | implicit and user-declared guides |
| `discard-mark-roots-many` | 17 calls rooting one key: 16 named, `more=1` |
| `discard-mark-rollback` | a trial inside a parse that is rolled back: nothing is marked wrongly afterwards |
| `discard-mark-var-template`, `-member-body` | limits 1 and 2: unmarked, pinned so that a lever shows as a change |
| `discard-mark-pch-trial-in-prefix` | viable use in the unit: unmarked; no use: marked, rooted in the prefix |
| `discard-mark-pch-use-in-prefix` | trial in the unit: the prefix's key unmarked, the unit's own keys marked |
| `discard-mark-module-trial-in-module`, `-module-use-in-module`, `-module-two-images` | the same three for an imported image; live wins between two images |
| `discard-mark-account-unchanged` | dump minus mark lines equals the dump with marks disabled |

Plus the two-pass check of §10.3 as a harness: on every test above per change, on the census in
the release validation.

## 13. Spec changes

- §18.14.13 (new) "Discarded-only marks": §4, §5, §6 and §8 of this document as rules.
- §18.14.5: the rollback rule and the carriage of the dead subgraph.
- §18.14.6: the dump lines and the census lines.
- §18.14.9: the tests of §12.
- §18.14.12: `NotedTrial` beside `NotedAttempt`.
- spec/sema-overload.md §10.1: the four funnels are the only places a candidate of a declared
  function is added; a new funnel must open a trial.

## 14. Implementation plan

1. `kiln_ast`: the three vectors of §5.1 in the keyed table, the API of §5.3, the dump and census
   lines, the verifier checks of §7. No producer yet: everything is empty and every dump is
   unchanged.
2. `kiln_sema`: a module for the graph (nodes, trials, entry stack, bindings) as a field of the
   key-scope state. Context derivation of §4.2 with the fast path first.
3. Trials: each of `add_candidate`, `add_template_candidate`, `add_conversion_candidate`,
   `add_conversion_template_candidate` becomes a bracket around its present body. Outcome by rule
   T. In debug builds, assert at selection that no candidate of a trial recorded as discarded is
   viable.
4. Frames: one call after the push and one after the pop in the instantiation stack, with the
   table of rule F. The default arm is the opaque one.
5. Entities: the bracket in `instantiate_class_as` (before the extent opens, so that the partial
   specialization choice is inside), `get_function_spec_signature`,
   `finish_function_spec_explicit`; the reuse reports in `link_completion_as` and
   `probe_function_spec_memo`.
6. Key scopes: a node id on the scope at both push sites; rule S at
   `close_attempt_key_with_omission` and `close_deduction_key`; the use report as the first
   statement of `stamp_attempt`.
7. Rollback rule of §8 at the place where the key-scope state is rolled back.
8. Rule Z after the unit's last instantiation and before the table is verified, dumped or
   carried: liveness, roots, the cap, the counters.
9. `NotedTrial` through the attempt sink; unplaced roots drop their marks.
10. The tests of §12 except carriage; the two-pass harness behind a hidden driver switch.
11. PCH: snapshot the dead subgraph, version up, three tests.
12. Module images: carry and merge by identity, version up, three tests.
13. Spec text of §13.
14. Later, each behind its own twin tests and the two-pass check: the levers of §11 in the order
    1, 2.

Steps 1 to 10 are one change; 11 and 12 can follow separately, because without them an image
only loses marks.

## 15. Risks

1. **A silent memo.** A memo that can be filled inside a trial and read later without passing
   `stamp_attempt`, a completion request or the specialization probe would leave a node dead
   under a live use: an over-mark. Guards: unknown frames are live, keyless closes are live, the
   two-pass check runs on every test and on the census, every memo kind has a twin test in both
   orders. A new memo must either report its reuse or be a live barrier; §18.14.13 says so.
2. **Outcome flips.** If a candidate that is non-viable when its funnel returns could later become
   viable, its trial would be wrongly discarded. No such path exists today (reversed operator
   candidates only rewrite the failure, deferred templates are pushed later, not flipped). The
   debug assertion of step 3 guards it.
3. **Rollback.** The prototype does not implement §8. Until step 7 is in, a rollback that
   renumbers keys could bind a dead node to another key. The two-pass check saw no case on any
   input, but the rule is required before the mark is trusted.
4. **Image merge.** A mapping error in a module image could attach a dead node to the wrong
   identity. The rule "what cannot be mapped is live" and the three image tests bound it; the
   mark of an imported key should be the last part to be switched on.
5. **Meaning.** The mark says "only discarded trials used this key in this unit". It does not say
   the candidate's removal is harmless: the key may be what decided the discard. The consumer
   still has to prove the callee and the outcomes equal, as it intends to.
6. **The deduction conduit.** It rests on a deduction having no memo of its own. It is worth half
   of the marks at 19. A cache of failed deductions, if one is ever added, must report its reuse
   (risk 1) or the conduit must go back to live for that outcome.
