# WP-4670: comparable evidence for failed deductions and partial matches

Design review. The review base was main `8b85e949b` (PCH `FORMAT_VERSION` 262,
`IMAGE_VERSION` 156, before PR #1354). Probe identifiers refer to the review
sources. Use the probes with and without `-DPROOF` and run with
`kiln++ -std=c++20 -fclang-compat=19|22 -fsyntax-only [-DPROOF] -fkiln-written-ref-keys -fkiln-dump-written-refs`.

## 0. Verdict

**Yes: record attempt evidence, as keys in the existing keyed table. No new table and no
new row kind.** A discarded attempt becomes a committed `SubstKey` with a new outcome
(`Failed`, or `Rejected` for a function deduction), its reached bindings as ordinary rows,
the failing name as an `(unresolved)` row (the row a failing requirement already gets), a
recorded failure point, and the usual account and delegation edges.

- The three kinds that already have key scopes (`PartialMatch`, `Alias`, `DefaultArg`) keep
  their identity unchanged. Today their scope records the rows and then drops them on
  failure. The change is to commit them.
- Function template deduction gets one new kind, `Deduction`, keyed by (template, canonical
  arguments known at the failing step, step). No call site is in the identity.
- The caller's WP-4530 miss becomes a delegation edge to the attempt key. It stays a miss
  whenever the attempt commits no key.

The central point of the soundness argument (§3.1): **for a failed attempt, the record is
the whole result.** A success's result is a type or value that the rows only describe, so
an unrecorded binding can change it unseen. A failure's result is one fact, "failed at this
point for this reason", and that fact is stored in the record. Both worlds are compiled, so
the post-edit record is an observation, not a prediction. Equal records therefore mean the
same outcome for every failure kind, including the ones that are not lookups (access,
deleted, narrowing, invalid type). The rows and the account serve the binding index, not
the outcome.

I checked the core claim by experiment (`experiment.diff`, one hunk in `key_scope_close_as`
that commits failed scopes): the scopes on main already hold the reached bindings, a
`Reach` event for the failing entry and the edge to the failed child. Only the failing
name's row is missing (§3.3).

**Fully recordable now:** name not found, ambiguous member, found but inaccessible, found
but not a type or template, no viable function, deleted function selected, failure inside
a child alias or default (enable_if), a partial's substituted arguments not matching,
constraint not satisfied (the existing `Unsatisfied` key plus an edge), and a candidate
rejected by deduction or conversion after its explicit or default arguments bound names
(the `std::forward` shape).

**Stay misses:** the list in §6. In short: failing sites that cannot record their name
(the WP-4254 list), a missing pattern node or occurrence, attempts whose arguments are
dependent, attempts with no written owner, hard errors, divergent repeats, and anything
from a producer without keys.

Plan: 5 implementer PRs plus 1 optional follow-up (§5).

## 1. What main does today

Compat 19 and 22 give identical dumps on every probe. "Flip" means clang++-19 and
clang++-22 both accept plain and reject `-DPROOF` (a `static_assert` on the selected
overload or specialization); kiln agrees on all of them.

| probe | shape, and the PROOF edit | clang flip | main, plain world |
|---|---|---|---|
| `a1_member` | `typename T::type f(T)`; add `X::type` | yes | `spec-miss 7:31 spec=f` |
| `a2_overload` | `decltype(g(T())) f(T)`; add `n::g(X)` | yes | `spec-miss 7:28 spec=f` |
| `a3_access` | `X::type` private; make it public | yes | `spec-miss 8:31 spec=f` |
| `a4_enable` | `enable_if_t<T::ok, int> f(T)`; `X::ok` false to true | yes | 2 misses, both owned by `f` (one is the alias's `type`) |
| `a5_default` | two default template arguments, the second fails | yes | 2 misses (`other` bound, `type` failed: not told apart) |
| `a6_requires` | `requires requires { typename T::type; }` | yes | **no miss**: `type -> (unresolved) key=sat:f<X> unsatisfied`, `unaccounted=0` |
| `a7_short` | two defaulted function parameters, the first fails; add `X::first` | no (still fails, at the second) | 1 miss plain, 2 misses PROOF |
| `a8_partial` | `S<T, void_t<typename T::other, typename T::type>>` | yes | 2 misses owned by the partial |
| `a9_caller` | the `a1` failure inside an alias and inside a concept | yes | `alias:R<X> unaccounted=1`, `sat:C<X> unaccounted=1` (`unaccounted-misses=1`) |
| `a10_relocate` | the template moves from `from::` to `to::`; same failure | no (by design) | 1 miss in each world |
| `a11_deleted` | `g(X) = delete`; undelete | yes | 1 miss |
| `a13_child` | a partial's argument `En<T::ok>` fails in the alias | yes | 2 misses owned by the partial |
| `a14_classdef` | `W<T>*` in a signature, `W`'s default fails | yes | 1 miss owned by `f` |
| `a15_diverge` | one (template, arguments) attempted at two points with different results | n/a (valid in both) | 2 misses |
| `a16_forward` | explicit argument binds `rr<T>::type`, then the argument does not convert | yes | 1 miss, although nothing failed to resolve |
| `a17_ambig` | `T::type` ambiguous over two bases; remove one | yes | 1 miss |

`a6` matters: the keyed table already records a negative lookup and a negative outcome,
for constraints. This design extends that rule to the other discarded substitutions.

Library and corpus (compat 19):

| TU | misses | keys | keys with `unaccounted > 0` | of those, miss-caused |
|---|---|---|---|---|
| `p/l1_lib.cpp` (libstdc++ 14 `<utility>`, `<string>`, `<type_traits>`, `<vector>`, a few uses) | 25 | 1972 | 67 | 15 `unaccounted-misses` lines |
| LLVM `lib/Support/CommandLine.cpp`, libstdc++, `-std=c++17` | 190 | 2906 | 36 | 36 |

The misses in `l1_lib` are the brief's shapes: `std::forward` (move.h:84, the `a16`
shape), `__and_fn`/`__or_fn` (type_traits:138 `__enable_if_t`, the `a4` shape),
`basic_string`'s `_If_sv` constructors, `pair`'s constrained constructors
(`sat:std::pair<...>::pair ... unaccounted-misses=1`, the `a9` shape).

## 2. Record format and identity

### 2.1 Outcomes and the new kind

`SubstOutcome` gains two values. `outcome` stays outside the identity.

| value | on kinds | meaning |
|---|---|---|
| `Substituted` (1) | all | unchanged |
| `Unsatisfied` (2) | `Satisfaction` | unchanged |
| `Failed` (3) | `PartialMatch`, `Alias`, `DefaultArg`, `Deduction` | the substitution reached at least one dependent lookup or child substitution and then failed in a SFINAE context without a diagnosed error. A function of the identity |
| `Rejected` (4) | `Deduction` | the steps recorded substituted without failure, and the candidate was then rejected by deduction or by a conversion against the call. Not a function of the identity: the rows are, the rejection is the call's |

`SubstKind` gains `Deduction` (5): one attempt to deduce and substitute a function template.

| field | `Deduction` |
|---|---|
| `template` | the function template's first declaration; a member template of a class template specialization as itself (the rule `Satisfaction` uses) |
| `args` | `canonical_args` of the template arguments known at the step that ended the attempt: the prior list for a parameter step, the full list for the signature step |
| `extra` | `step << 24 \| explicit_count << 16 \| index`: `step` is `Explicit` (1, `index` = parameter), `Deduce` (2), `Default` (3, `index` = parameter), `Signature` (4), `Post` (5); `explicit_count` is the number of explicitly specified arguments, saturating at 255 |
| root | none (zero slots) |

Why `explicit_count` is in the identity: the explicit arguments are substituted into the
parameter types before deduction. With `f<X>(y)` the entry `typename U::other` stays
dependent at that step and binds later; with `f<X, Y>(y)` it binds at once. The two runs
record different rows for the same later step. Why the step is in the identity: the same
argument prefix can end at a parameter (`Default`, `Explicit`) or after it (`Deduce`).

The existing kinds keep their identities exactly:

| kind | identity (unchanged) | failed run that now commits |
|---|---|---|
| `PartialMatch` | (partial, the specialization's canonical arguments) | deduction succeeded, then the template-template check, the non-type parameter type check, the argument substitution or comparison, or the constraints failed |
| `Alias` | (alias template, canonical arguments) | the type-id's substitution failed |
| `DefaultArg` | (template, canonical prior arguments, parameter) | substitution or conversion of the default failed (class, variable and alias templates; a function template's defaults are rows of its `Deduction` key) |

A failed key is committed only when the run recorded a row, a delegation or a miss. A
run rejected before any lookup commits nothing, as today (9,094 failed deductions in
`CommandLine.cpp`, 7,690 of them with no lookup).

### 2.2 Rows, including negative lookups

Today's row kinds are enough. Three small changes:

1. **The failing name records its `(unresolved)` row** (`entity: None`, `REF_UNRESOLVED`)
   in any recording scope, not only inside a requirement. §18.14.2 already defines the
   row and §18.14.11 already counts it as qualifying. Today the same site adds no row and
   poisons the scope.
2. **An unresolved qualified or member row carries `naming_class`** (the class searched),
   printed with the existing ` naming=`. This makes "name N not found in scope S"
   self-contained when the qualifier is a template parameter and has no row of its own.
   A qualifier that is a dependent name already gets its own row (§18.9.4 "Qualifiers").
3. **An unresolved row may carry `found`** when lookup found exactly one declaration that
   could not be used (inaccessible, deleted, not a type). This serves a reader asking
   "which rows looked at this declaration". The implementer must check the restore
   validation for a rule that ties `found` to a present `entity`.

Negative unqualified lookup is already expressible: the entry's definition-time found set
(`def=0+adl`, §18.12), plus the row's `how` and associated set (§18.7.4), plus
`(unresolved)`. That reads "the set found at the definition together with the
argument-dependent set over these namespaces and classes had no usable function".

### 2.3 The failure point

A sparse per-key record, like `subst_misses(K)`: `WrittenRefs::subst_fail(K) ->
Option<SubstFail>`, present exactly on `Failed` keys.

```rust
pub struct SubstFail {            // 12 bytes
    pub entry: Option<WrittenRefId>, // the failing name, when the failure is a name's
    pub child: u16,               // index into subst_delegations(K) of the failed child, or NONE
    pub reason: FailReason,       // u16
}
```

`FailReason` is the identifier of the first diagnostic the SFINAE trap caught (the one
`DeductionFailure::diag` and `fn_spec_failures` already keep), or one of a few values for
failures with no diagnostic: `Mismatch` (a partial's substituted arguments differ),
`Constraint`, `Child`, `Memo` (a failure replayed from `fn_spec_failures` without its
diagnostic). Using the diagnostic identifier answers "failure kind" with no new
classification code: no member, ambiguity, access, deleted, narrowing and invalid type all
have distinct identifiers. A `Rejected` key has no failure point (its `Tdk` belongs to
the first call that hit the identity and would not be comparable).

### 2.4 The account

- `Failed` keys with a region (`PartialMatch`, `Alias`, `DefaultArg`): the WP-4245 rule
  applied to the reached prefix. Region entries up to the last reached entry need a
  qualifying row or a not-reached mark. Entries after it are listed in
  `subst_not_reached(K)` with the new reason `after-failure`. Misses, unlinked
  delegations, reach-short entries and pending sets count as today.
- `Deduction` keys: there is no parse-time region for a function signature today, for
  successes either (a formed specialization's evidence is its rows plus the absence of a
  miss). The account is: every `Reach` event credited by a qualifying row, plus misses,
  unlinked delegations and pending sets. It is numeric, never `?`. Signature regions are
  the optional follow-up (§5 PR 6) and would strengthen successes too.
- A reached occurrence without a qualifying row keeps its `SpecMiss` and adds one to the
  key's misses. So a miss survives exactly where a reached lookup was not recorded.

The prefix rule cannot see a site that looked a name up without telling the recorder
*and* lies after the last recorded reach. §3.1 shows why that cannot produce a wrong
equality answer; it can only leave the binding index short, as a silent site in a
function signature does today.

### 2.5 Edges to the caller

At the close of an attempt, with `caller` the scope `deduction_caller_mark` finds:

| attempt | caller gets |
|---|---|
| committed a key now, or its identity already has one | a delegation `(kind, template, args, extra)` |
| reached a lookup and committed no key (poison, error, dependent arguments, closure type, limit) | one miss (today's WP-4530 behaviour) |
| reached nothing and has no key under its identity | nothing (today's rule) |

The second row needs one hash lookup per failed attempt while a caller scope records. It
is needed because a failure can be replayed from `fn_spec_failures` without substituting
again: the replay reaches nothing, and the caller still depends on it.

`note_reused_partial_selection` follows the same table: for each unselected partial that
admits the argument shapes, a delegation when a key exists for (partial, arguments), and
the old conservative miss when the selection came from an unrecorded source.

A delegation is linked when its target key exists with a numeric account, as today. The
consumer rule is unchanged: follow delegations recursively and require
`unaccounted() == Some(0)` on every key reached. So a caller is complete only when the
attempt is.

No edge is ever dropped. This satisfies the #1354 HIGH-1 rule trivially: in this design
there is no "waiting-only" attempt. An attempt with dependent arguments commits no key,
so its caller keeps the miss. If dependent attempt keys are added later (on top of
#1354), the HIGH-1 predicate applies as written there: drop the edge only for a child
that withheld solely because of `SUBST_DEPENDENT` rows and whose own account is zero.

Callers in the main table (a call in non-template code) have no key and get no edge.
They do not need one: the call's row names the selected function, and the attempt key is
in the table for the comparison.

### 2.6 Repeats

- `PartialMatch`, `Alias`, `DefaultArg`: a committed identity opens `Skip`, as today, for
  either outcome. This is cheaper than today for a failing alias: `__enable_if_t<false,
  void>` records once instead of on every use. One new check at close, free because the
  open already looked the key up: if a `Skip` run's result class differs from the
  committed outcome (committed `Failed`, this run completed; or the reverse), set the
  key's `diverged` flag, which adds one to its account. Without this check the reverse
  case would be a regression: today a later failure of a committed alias leaves a miss.
- `Deduction`: the identity is known only at close, so the scope always records. At a
  failed close with an existing identity the buffer is compared with the committed rows
  (a slice compare) and dropped; a difference sets `diverged`. A later success of the
  same (template, arguments) forms its specialization as usual; the failed key stays.
  `a15_diverge` is this case and is valid C++ in both clangs.

A diverged key is rare (it needs a result that depends on the point of use) and fails
closed.

### 2.7 How it prints

The header of a `Deduction` key is `deduce:<template>@<loc><args>#<step>[<index>]/e<n>`.
Step, index and explicit count are all part of the identity and all printed, so two keys
never print the same header and no commit-order suffix is needed (#1354 MED-1). Attempt
keys have concrete arguments only, so positional parameter printing does not arise yet;
if dependent attempt keys are added they print by position as #1354 specifies. Rows and
`keys` lines end in ` failed` or ` rejected`, as ` unsatisfied` does today. A `Failed`
key prints one more line: `keys key=<header> fail=<reason> [at=<line:col>] [child=<header>]`.

### 2.8 The records in both worlds

Lines are the proposed dump, abbreviated. "PROOF" rows marked *(today)* exist on main.

| probe | plain world | PROOF world |
|---|---|---|
| `a1_member` | `type -> (unresolved) naming=X key=deduce:f<X>#signature/e0 failed`; `rows=1 unaccounted=0 failed`; `fail=no-member at=7:31` | `type -> X::type spec=f<X>` *(today)*; no `deduce` key |
| `a2_overload` | `g -> (unresolved) how=adl adl-ns=n adl-cls=n::X key=deduce:f<n::X>#signature/e0 failed`; `fail=no-viable at=7:28` | `g -> n::g spec=f<n::X> how=adl` *(today)* |
| `a3_access` | `type -> (unresolved) found=X::type naming=X ... failed`; `fail=access` | `type -> X::type spec=f<X>` *(today)* |
| `a11_deleted` | `g -> (unresolved) found=g@6:5 ... failed`; `fail=deleted` | `g -> g@4:5 spec=f<X>` *(today)* |
| `a17_ambig` | `type -> (unresolved) naming=X ... failed`; `fail=ambiguous-member` | `type -> A::type spec=f<X>` *(today)* |
| `a4_enable` | `ok -> X::ok key=deduce:f<X>#signature/e0 failed`; `fail=child child=alias:enable_if_t<false, int>`; and `type -> (unresolved) naming=enable_if<false, int> key=alias:enable_if_t<false, int> failed` | `ok -> X::ok spec=f<X>`, `alias:enable_if_t<true, int>` with `type -> enable_if<true, int>::type` *(today)* |
| `a5_default` | `other -> X::other key=deduce:f<X, int>#default2/e0 failed`; `type -> (unresolved) naming=X`; `rows=2`; `fail=no-member at=8:66` | both rows under `spec=f<X, int, int>` *(today)* |
| `a6_requires` | unchanged: `sat:f<X>` `unsatisfied`, complete | unchanged |
| `a7_short` | `first -> (unresolved)`, `rows=1`, `fail at=7:40`; `second` not reached | `first -> X::first`, `second -> (unresolved)`, `rows=2`, `fail at=7:70`. Same outcome, different records: refused. Conservative, and it shows the cut is in the record |
| `a8_partial` | `other -> X::other key=partial:S<X, void> failed`; `type -> (unresolved) naming=X`; `rows=2 unaccounted=0 failed`; `root[1]=(failed)` | `partial:S<X, void> rows=2 unaccounted=0` *(today)* |
| `a13_child` | `ok -> X::ok key=partial:S<X, void> failed`, `fail=child child=alias:En<false>`; `alias:En<false>`: `type -> (unresolved) naming=enable_if<false> failed` | `partial:S<X, void>`, `alias:En<true>` *(today)* |
| `a14_classdef` | `deduce:f<X>#signature/e0 rows=0 failed fail=child child=default:W<X>#1`; `default:W<X>#1`: `type -> (unresolved) naming=X failed` | `default:W<X>#1 rows=1` *(today)* |
| `a9_caller` | `alias:R<X> rows=1 unaccounted=0` with `delegation=deduce:pick<X>#signature/e0`; the same on `sat:C<X>`; the `deduce` key as in `a1` | `pick -> pick<X>` in both keys *(today)*, no delegation |
| `a10_relocate` | `type -> (unresolved) naming=X key=deduce:from::f<X>#signature/e0 failed` | `... key=deduce:to::f<X>#signature/e0 failed`: equal under the edit's name and location map. The tooling's pattern becomes provable |
| `a16_forward` | `type -> rr<S &>::type@4:41 key=deduce:fwd@6:23<S &>#deduce/e1 rejected`, `rows=1 unaccounted=0 rejected` | the row binds the explicit specialization's `type@9`, and the candidate is no longer rejected (its specialization is formed) |
| `a15_diverge` | first run `g -> (unresolved)`; the second fails at `h`: the compare differs, key `diverged`, `unaccounted=1` | first run as plain; the second succeeds: `spec=f<n::X>` rows appear beside the failed key |

## 3. Soundness

### 3.1 The argument

Setting: the downstream tooling compiles the pre-edit and the post-edit unit and compares
their records under the edit's map of names and locations.

**Claim 1 (outcome).** If an attempt identity has equal records in both worlds and the
outcome is `Failed`, the attempt failed in both worlds at the same point for the same
reason. This holds by construction: outcome, failing entry and reason are fields of the
record, and each world's record is written by that world's run. It does not depend on
the rows being complete, and it covers failure kinds that no lookup row could explain
(access, deleted, narrowing, an invalid type such as `void&`).

**Claim 2 (no invisible flip).** If the attempt fails in one world and succeeds in the
other, the records differ: the failed key is absent in the world where it succeeds, and
that world has success evidence under the same (template, arguments): a `Substituted`
key of the same identity, or for a function template the formed specialization's rows.
The success path reaches the same leading entries the failure reached, so it has a row.

**Claim 3 (short-circuit).** "Not reached" needs no separate proof. The failure point is
in the record. If an edit made the failing check pass, the post-edit run goes further and
its record has another failure point or is a success (`a7_short`). If the record is
equal, the run stopped at the same place, so the same lookups were not reached.

**Claim 4 (the caller).** A caller's answer depends on an attempt only through its
outcome. The caller holds a delegation to the attempt key, or a miss when no key exists
(§2.5). With Claims 1 and 2, equal caller rows, equal delegations and equal target keys
give an equal answer.

**Claim 5 (`Rejected`).** A rejected candidate is in the position of a non-template
candidate that is not viable. The key certifies the substitution part (which names the
explicit and default arguments bound, hence the substituted parameter types). Viability
against the call is overload resolution, and its result is observed in the caller's row
or root. If a rejected candidate becomes viable, its specialization is formed and its
rows appear.

**What the rows and the account add.** They are not needed for Claims 1 to 5. They are
needed for the other use of the table: the index of which substitutions looked at a
given declaration (`subst_rows_naming`), and for a readable difference when records
differ. An incomplete account on a failed key therefore means "the index may be short
here", not "the outcome may be wrong". The downstream rule still fails
closed when a failed key's account is not exactly zero (§8). The residual
is small (§5.4).

### 3.2 What the argument depends on

1. **The post-edit attempt is run and recorded.** True within one compilation. For
   carried artifacts see §4.
2. **Identity is stable and does not merge attempts that matter.** The identity is
   semantic (template, arguments, step), so a rename or relocation maps it one to one
   (`a10_relocate`), and many call sites share one key (bounded memory). Two runs of one
   identity at different points can differ (`a15_diverge`, #1354 MED-2). The first run
   is kept. This is safe for the comparison: a later run that still fails changes
   nothing a program can observe; a later run that succeeds leaves success evidence
   (Claim 2); and the two checks of §2.6 turn the remaining cases into a `diverged` key.
3. **Comparison is over the whole evidence set**: keys of all outcomes, the rows of
   formed function specializations in `specs()`, and the main rows. A consumer that
   compared only keys would miss "fails here, succeeds later" for a function template.
   The spec text says so (§5.2).
4. **Attempts that reach no lookup have no record**, in either world, as today.
   `p/a12_twice.cpp` (`int = sizeof(T)` with `T` incomplete, then complete) is such an
   attempt. Its outcome is visible only in the caller's row. This is unchanged and is
   the same for committed substitutions.

### 3.3 The experiment

`experiment.diff` commits a failed scope instead of dropping it (reusing `Unsatisfied`
for display) and prints the scope's state. No other change.

| probe (plain) | scope at failed close | committed key |
|---|---|---|
| `a8_partial` | `PartialMatch poisoned=true rows=1 events=[Reach(3), Credit(3), Reach(5)]` | `other -> X::other key=partial:S<X, void>`; `rows=1 unaccounted=1`; `unaccounted-silent=10:69 type 'type'` |
| `a13_child` | `Alias poisoned=true rows=0 events=[Reach(6)]`, then `PartialMatch poisoned=false rows=1 delegs=1` | `ok -> X::ok key=partial:S<X, void>`, `unaccounted=0`; `alias:En<false> rows=0 unaccounted=1`, `unaccounted-silent=4:52 type 'type'` |
| `a14_classdef` | `DefaultArg poisoned=true rows=0 events=[Reach(2)]` | `default:W<X>#1 rows=0 unaccounted=1`, silent `7:39 type 'type'` |
| `a4_enable` | `Alias poisoned=true rows=0 events=[Reach(7)]` | `alias:enable_if_t<false, int> rows=0 unaccounted=1`, silent `4:80 type 'type'` |

Reading: the reached bindings are already in the buffer; the failing entry is already
reached (a `Reach` with no `Credit`) and the existing account already names it as the one
uncovered entry; the edge to the failed child is already recorded. Giving the failing
name its `(unresolved)` row turns each `unaccounted=1` above into 0. The PROOF dumps are
unchanged by the experiment.

On `CommandLine.cpp` the experiment commits about 190 failed keys of the three existing
kinds (150 alias, 31 partial, 6 default). Of the 1,373 failed closes, 37 were poisoned
(the failing name itself). The alias count includes closes where `complete` is false for
a reason other than failure, which PR 3 must separate.

## 4. Artifacts and versioning

Attempt keys are `SubstKey`s, so they travel as keys do (§18.14.5): with their rows and
root or not at all, the identity index rebuilt on restore.

- **PCH snapshot.** The section also carries the failure points and the `diverged` flags
  (sparse, keyed by key id). New restore checks, each `Invalid`: `Failed` not on a
  `Satisfaction` key; `Rejected` only on `Deduction`; a failure point exactly on `Failed`
  keys, its entry in range and `DEPENDENT`, its child index inside the key's delegations;
  a `Deduction` key's `extra` decodes to a known step, its index below the template's
  parameter count, its root empty; `Failed` and `NotReached` slots allowed in a failed
  key's root. One `FORMAT_VERSION` bump.
- **Module images.** The same fields under the rules of `specs`. A key the image cannot
  carry is left out and counted (`ModuleKeysLeftOut`); a caller key that is carried keeps
  its delegation, which is then unlinked in the importer, so the caller is incomplete.
  One `IMAGE_VERSION` bump.
- **A consumer whose producer lacked attempt records** never sees a silent gap:
  - producer without the table, or with the table and without keys: the existing
    `Unrecorded::Prefix`, `Module`, `PrefixKeys`, `ModuleKeys` gaps;
  - producer of an older format: the version bump refuses the artifact;
  - producer with the same format and an older recording policy (PR 2 to 4 change what
    is recorded, not the layout): a carried section holds WP-4530 misses where the
    consumer would record keys. Misses fail closed, so mixing is safe, but to keep
    producer and consumer in step add a policy component `ATTEMPT_EVIDENCE_POLICY`
    (1 after PR 2, 2 after PR 3, 3 after PR 4) and refuse a section whose value differs.
    This is the convention #1354 introduces for its policy components.
- **A consumer that re-runs a carried identity** follows §2.6 against the carried key.
- **Numbers.** Main is at PCH 262 and image 156. #1354 takes image numbers up to 161 and
  adds policy components. Take the next free numbers at land and collapse to one bump
  per landed PR.
- **Keys off.** With the table on and keys off nothing changes: WP-4530 misses.

## 5. Plan

### 5.1 Packages, in order (each one PR)

1. **Table support** (`kiln_ast`, carriage, dump; no producer). `SubstOutcome::{Failed,
   Rejected}`, `SubstKind::Deduction` with the `extra` encoding, `SubstFail` and
   `subst_fail`, the `diverged` flag, the `after-failure` not-reached reason, `naming` on
   unresolved rows, dump and header printing, PCH and image carriage with the new
   validations, census columns (`failed`, `rejected`, `diverged` per kind). Unit tests
   in `written_refs_subst.rs`, `written_refs_carry.rs`, `bmi_image/refs.rs`. Every
   existing golden is unchanged. Format and image bump here.
2. **Failed `PartialMatch` keys.** The failing-name row outside requirements: generalise
   the WP-4254 funnel so that a recording scope takes an `(unresolved)` row and a failure
   point where it now poisons, and sites that cannot record keep poisoning.
   `deduce_partial` closes with `Failed` (`templ/order.rs:235`); the prefix account; the
   root with `Failed` and `NotReached` slots; the caller delegation in place of
   `note_rejected_deduction_miss`; `note_reused_partial_selection` per §2.5; the
   `SpecMiss` only for uncovered occurrences. Goldens `a8`, `a13` (partial side),
   a variable template, a constrained partial. Policy 1.
3. **Failed `Alias` and `DefaultArg` keys.** Close sites `templ/class.rs:734` and
   `templ/args.rs:2653`; separate "failed" from the other reasons `complete` is false;
   the `Skip` outcome check and `diverged`; the alias cache and `written_memos` replay
   (a replayed `Lookup::Miss` fact becomes a delegation to the failed key when one
   exists). Goldens `a4` (alias side), `a13`, `a14`, a `std::meta::substitute` failure.
   Policy 2.
4. **`Deduction` keys.** A scope opened at the deduction's first SFINAE frame, owned by
   each `ExplicitArgSubstitution` and `DeducedArgSubstitution` frame of that deduction,
   with the function template's own default-argument frames transparent (the frame set
   of `attempt_dependent_lookup`). Identity set at close from the step reached. `Failed`
   and `Rejected` commits, the compare on a repeat, the caller delegation including the
   memoised-failure case, nothing committed on success (the specialization keeps its
   rows as today). Withhold, with the old miss, for dependent arguments, a closure type
   created inside the attempt, an image build, and no written owner. Goldens `a1`, `a2`,
   `a3`, `a5`, `a7`, `a9`, `a10`, `a11`, `a15`, `a16`, `a17`. Policy 3. This PR removes
   most library misses.
5. **Verifier, census and baselines.** Under `KILN_VERIFY_WRITTEN_REFS`: recompute failed
   keys' accounts; check that every reached occurrence of a failed attempt has a keyed
   row or a `SpecMiss`; check that no `SpecMiss` remains at an occurrence a failed key
   covers; shadow-compare `Skip` repeats of failed identities (report, never fail valid
   code: this is #1354 MED-2's lesson). Regenerate `tests/written_refs_census/*`. Record
   the library delta of §5.3. Consolidate the spec text.
6. **Optional follow-up: signature regions.** `RegionPart` values for a function
   template's return type and parameter types, so `Deduction` keys and formed function
   specializations get the region account. File as its own row; not needed for the
   downstream goal.

PR 2, 3 and 4 touch different close sites and can be written in parallel after PR 1, but
they share the failing-name funnel, so PR 2 should land first. Dependent-argument
attempt keys are a later row and depend on #1354.

### 5.2 Spec text

**§18.9.3**, replacing the sentences from "A partial match or function deduction that
reaches a dependent written lookup and then fails records a `SpecMiss`" to "retain their
source owners and anchors":

> A partial match or a function template deduction that reaches a dependent written
> lookup and is then discarded keeps its evidence. With keys on it commits an attempt
> key (§18.14.12) holding the rows it reached. A reached occurrence with no qualifying
> row under that key records a `SpecMiss` naming the written partial or function
> template, and so does every reached occurrence when no key is committed or keys are
> off. A discarded attempt that reached no lookup records nothing. A key that was
> recording around the attempt gets a delegation to the attempt key, or counts one miss
> when the attempt reached a lookup and committed no key. Reusing a class or variable
> template specialization bypasses the match of its partials: the caller gets a
> delegation to each existing key of an unselected partial that fits the argument
> shapes, and counts a miss when the original selection came from an unrecorded source.

**§18.14.1**, the outcome row and the "completed" paragraph:

> `outcome`: `Substituted` (1); `Unsatisfied` (2), on a `Satisfaction` key only;
> `Failed` (3), on a key of any other kind: the substitution reached a dependent lookup
> or a child substitution and then failed without a diagnosed error; `Rejected` (4), on
> a `Deduction` key only: the recorded steps substituted and the candidate was then
> rejected by deduction or by a conversion against the call.
>
> A key exists for a substitution that completed, and for one that was discarded after
> it recorded a row, a delegation or a miss. A substitution discarded before that has no
> key. A substitution in which an error was diagnosed has no key.

**New §18.14.12 Attempts:**

> An attempt key is a key whose outcome is `Failed` or `Rejected`. Its rows are the
> names the run bound before it ended, in the order reached, and for `Failed` the
> failing name when the failure is a name's: a row with no entity and `REF_UNRESOLVED`,
> with `naming_class` the class searched for a qualified or member name, the row's
> associated set for an unqualified call, and `found` when lookup found one declaration
> that could not be used. `WrittenRefs::subst_fail(key)` gives a `Failed` key's failure
> point: the failing entry if any, the delegation of the failed child substitution if
> any, and the reason (the first diagnostic the substitution's SFINAE context trapped,
> or `Mismatch`, `Constraint`, `Child`, `Memo`). Names after the failure point were not
> reached and have no row.
>
> A `Deduction` key records one attempt to deduce and substitute a function template.
> `template` is the function template's first declaration (a member template of a class
> template specialization as itself), `args` the canonical template arguments known at
> the step that ended the attempt, `extra` that step, its parameter index and the number
> of explicitly specified arguments. A deduction that forms its specialization has no
> `Deduction` key: its rows are the specialization's (§18.9.2). A function template's
> default template arguments are part of its deduction and have no `DefaultArg` key.
>
> An attempt key's account (§18.14.11) covers what the run reached: every reached entry
> needs a qualifying row; for a kind with a region, entries before the last reached
> entry need a row or a not-reached mark and later entries are listed as not reached
> after the failure. One identity has one key, that of its first run. A later run of a
> committed identity whose result differs in kind from the key's outcome, or a later
> failed deduction whose rows differ, sets `subst_diverged(key)`, which counts as one
> unaccounted.
>
> What a reader may rely on: equal attempt keys in two compilations mean the attempt
> ended at the same point for the same reason. An attempt that fails in one compilation
> and completes in the other leaves a difference: the attempt key is absent where it
> completed, and a `Substituted` key of the same identity or the rows of the formed
> specialization are present there. A comparison must therefore cover keys of every
> outcome together with `specs()`. A `Rejected` key certifies the substitution only;
> whether the candidate is viable for a call is the call's resolution.

**§18.14.3** "Failure inside": "adds its unresolved row and sets the scope's failure
point; a site that cannot record the failing name poisons the scope" and "Closing: ...
or, when the substitution was discarded, the scope is not poisoned and it recorded a
row, a delegation or a miss, as an attempt key". **§18.14.5**: the carriage and
validation of §4. **§18.14.10**: "A failed partial match commits its root with `Failed`
for the part that failed and `NotReached` after it." **§18.14.11**: remove "WP-4530
covers only rejected attempts" and add the attempt account.

Public-repo text names no tool: "downstream refactoring tooling" where a consumer is
mentioned.

### 5.3 Test strategy

- **Conformance goldens**, `tests/conformance/written_refs/attempt-*.cpp` with `.refs`,
  one per probe of §1, both worlds as two files or two runs of one file per the existing
  two-world convention. Each needs a `written-refs:` golden so the seed corpus does not
  hand `-fkiln-written-ref-keys` to clang (#1354 MED-0). Compat 19 and 22 both.
- **Two-world test.** One driver test compiles each probe plain and PROOF and asserts:
  where clang flips, the record sets differ; in `a10_relocate`, they are equal under the
  name map; in `a7_short`, they differ in the failure point only.
- **Unit tests** as listed under PR 1, plus in `written_keys.rs`: a failed close commits
  with its failure point, a poisoned failed close commits nothing and leaves the miss,
  `Skip` with a differing result sets `diverged`, the caller gets a delegation or a miss
  per §2.5, a `Deduction` repeat with equal rows adds nothing.
- **Carriage.** A snapshot and an image round trip of `a4`, `a8`, `a9`; a producer
  without keys gives `PrefixKeys`/`ModuleKeys`; a left-out attempt key leaves the
  caller's delegation unlinked.
- **Library census delta**, in PR 5, on libstdc++ `<utility>`, `<string>`,
  `<type_traits>` (and the tracked libstdc++ and libc++ baselines). Record: misses
  before and after; keys by kind and outcome; keys with `unaccounted > 0` by reason.
  Acceptance: misses fall; `unaccounted by reason: miss` falls; `silent` does not rise;
  no key that was `unaccounted=0` becomes incomplete; the verifier is silent on all of
  `tests/conformance/written_refs`. Then the same on the LLVM `lib/Support` units the
  brief names (`std::forward`, `__and_fn`/`__or_fn`, `pair`, `basic_string`).

### 5.4 Cost

Measured on `CommandLine.cpp` (LLVM `lib/Support`, libstdc++ 14, `-std=c++17`, release
build, main): 0.83 s with the table off, 0.84 s with keys; 1,385 keys, `written_refs`
live 9.4 MB of which the keyed table 457 KB. An instrumented build counted:

| | count |
|---|---|
| function deductions | 15,506 (6,412 formed, 9,094 failed) |
| failed with at least one reached lookup | 1,404 (2,696 occurrences, about 2 rows each) |
| distinct (template, arguments) among those | 696, over 210 templates |
| of the 1,404: substitution failure / conversion / mismatch | 982 / 284 / 138 |
| with a recording caller scope | 107 |
| partial matches | 1,651 (663 failed, 22 with a reached lookup, all 22 already in a key scope) |

Estimate for this unit:

- **Memory.** About 700 `Deduction` keys and 190 failed keys of the other kinds. Each is
  24 bytes of key, about 2 rows of 28 bytes, 12 bytes of failure point and an index
  entry: about 120 bytes. Total about 105 KB: +1.1% of `written_refs`, +23% of the keyed
  table. `l1_lib.cpp`: 54 attempts with lookups, 31 identities.
- **Time.** A `Deduction` scope per deduction that reaches a substitution step (about
  7,800 here): pooled buffers, no allocation at steady state, about 0.1 us each. Rows
  are pushed to one more target. 1,404 closes with a hash lookup; 696 commits; 708 slice
  compares. Under 2 ms on a 0.84 s unit. Failing aliases get cheaper (`Skip` after the
  first run).
- **Keys off:** one `bool` test where the scope would open, as `key_scope_open` does
  today. Nothing allocated. The `-fkiln-memory-report` output with the table off must
  stay byte-identical (PR 1 and PR 4 tests).
- **Lazy:** the scope opens at the first SFINAE frame, not at the deduction's start (the
  7,690 lookup-free failures never open one); the identity is interned only at a failed
  close; no root is built for a `Deduction`; the failure point exists only on failed
  keys; a run with no row, delegation or miss commits nothing.
- **Bound:** one key per distinct identity, which is of the order of the specializations
  formed. Add a saturating table limit (2^20 attempt keys); past it attempts fall back
  to misses, counted in a memory row `written_refs.subst.attempt_limit`.
- **One quadratic spot to watch:** `key_scope_delegate_to` deduplicates with a linear
  scan. A caller with a hundred failing candidates (a large `operator<<` set) scans up
  to a hundred entries per edge. Acceptable now; switch to a small set if the census
  shows callers with more than about 64 delegations.

Expected residual misses on this unit: the 37 poisoned closes are failing names, which
become rows. What remains is §6. I expect under 10% of the 190, to be confirmed by the
PR 5 census; I did not measure it.

#### 5.4.1 Full `lib/Support` measurement (WP-4787)

Measured post-implementation across all 151 translation units of LLVM `lib/Support`
(`llvmorg-19.1.7`, commit `cd708029e0b2869e80abe31ddb175f7c35361f90`; exact TU list and
flags in `tests/written_refs_census/llvm-support/tus.txt` and `README.md`; aarch64 Linux,
libstdc++ 14, `-std=c++17`, `-fclang-compat=19`, `--release` build) via the committed
reproducible driver subcommand:

```bash
KILN_LLVM19_SRC=<llvm-src> KILN_LLVM19_BUILD=<llvm-build> \
  cargo xtask written-refs llvm-support-cost --profile release --trials 3
```

Each TU is compiled sequentially across three interleaved trials wrapped in GNU
`/usr/bin/time -f "%U %M"` (stdout redirected to `/dev/null`), taking the minimum wall and
user CPU time and maximum observed peak RSS (`ru_maxrss`) per TU to suppress shared-host
CPU noise while never under-reporting peak memory.

| mode | total wall (s) | wall overhead | total user CPU (s) | user CPU overhead | sum of per-TU peak RSS (MiB) | RSS sum overhead | max per-TU peak RSS (MiB) | RSS max overhead |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| (i) plain `-fsyntax-only` | 35.69 | — | 32.79 | — | 6,790.0 | — | 73.4 (`VirtualFileSystem.cpp`) | — |
| (ii) `+ -fkiln-written-ref-keys` | 43.06 | +20.63% | 39.92 | +21.74% | 7,764.5 | +14.35% | 134.0 (`UnicodeNameToCodepointGenerated.cpp`) | +82.49% |
| (iii) `+ -fkiln-written-ref-keys -fkiln-dump-written-ref-census` | 42.78 | +19.86% | 39.55 | +20.62% | 7,835.9 | +15.40% | 134.0 (`UnicodeNameToCodepointGenerated.cpp`) | +82.49% |
| (extra) `+ -fkiln-written-ref-keys -fkiln-dump-written-refs` | 58.64 | +64.28% | 53.87 | +64.29% | 12,458.0 | +83.48% | 222.7 (`UnicodeNameToCodepointGenerated.cpp`) | +203.22% |

Five TUs with the largest wall-time overhead for (ii) `-fkiln-written-ref-keys` vs (i) plain:

| TU | plain wall (ms) | keys wall (ms) | wall delta | plain peak RSS (MiB) | keys peak RSS (MiB) | RSS delta |
|---|---:|---:|---:|---:|---:|---:|
| `llvm/lib/Support/BalancedPartitioning.cpp` | 658.2 | 852.1 | +193.8 ms (+29.4%) | 71.3 | 84.4 | +13.1 MiB (+18.4%) |
| `llvm/lib/Support/UnicodeNameToCodepointGenerated.cpp` | 160.1 | 322.3 | +162.2 ms (+101.3%) | 48.6 | 134.0 | +85.4 MiB (+175.6%) |
| `llvm/lib/Support/ARMAttributeParser.cpp` | 601.2 | 758.4 | +157.2 ms (+26.1%) | 68.1 | 78.3 | +10.2 MiB (+15.0%) |
| `llvm/lib/Support/CSKYAttributeParser.cpp` | 296.7 | 452.4 | +155.7 ms (+52.5%) | 49.3 | 56.7 | +7.4 MiB (+15.1%) |
| `llvm/lib/Support/BinaryStreamRef.cpp` | 448.5 | 591.7 | +143.2 ms (+31.9%) | 49.7 | 56.6 | +6.9 MiB (+13.9%) |

Five TUs with the largest wall-time overhead for (iii) `-fkiln-written-ref-keys -fkiln-dump-written-ref-census` vs (i) plain:

| TU | plain wall (ms) | keys+census wall (ms) | wall delta | plain peak RSS (MiB) | keys+census peak RSS (MiB) | RSS delta |
|---|---:|---:|---:|---:|---:|---:|
| `llvm/lib/Support/ARMAttributeParser.cpp` | 601.2 | 791.3 | +190.1 ms (+31.6%) | 68.1 | 80.3 | +12.2 MiB (+17.9%) |
| `llvm/lib/Support/UnicodeNameToCodepointGenerated.cpp` | 160.1 | 319.2 | +159.1 ms (+99.4%) | 48.6 | 134.0 | +85.4 MiB (+175.6%) |
| `llvm/lib/Support/APFixedPoint.cpp` | 412.8 | 571.9 | +159.1 ms (+38.5%) | 52.6 | 60.7 | +8.1 MiB (+15.3%) |
| `llvm/lib/Support/BalancedPartitioning.cpp` | 658.2 | 815.6 | +157.3 ms (+23.9%) | 71.3 | 85.7 | +14.4 MiB (+20.2%) |
| `llvm/lib/Support/TimeProfiler.cpp` | 422.9 | 551.8 | +128.9 ms (+30.5%) | 69.3 | 82.8 | +13.5 MiB (+19.5%) |

Five TUs with the largest wall-time overhead for (extra) `-fkiln-written-ref-keys -fkiln-dump-written-refs` vs (i) plain:

| TU | plain wall (ms) | keys+dump wall (ms) | wall delta | plain peak RSS (MiB) | keys+dump peak RSS (MiB) | RSS delta |
|---|---:|---:|---:|---:|---:|---:|
| `llvm/lib/Support/BalancedPartitioning.cpp` | 658.2 | 1,103.0 | +444.8 ms (+67.6%) | 71.3 | 153.1 | +81.8 MiB (+114.8%) |
| `llvm/lib/Support/AMDGPUMetadata.cpp` | 691.4 | 1,116.5 | +425.1 ms (+61.5%) | 55.6 | 113.4 | +57.8 MiB (+103.9%) |
| `llvm/lib/Support/ARMAttributeParser.cpp` | 601.2 | 1,013.2 | +412.0 ms (+68.5%) | 68.1 | 135.0 | +67.0 MiB (+98.4%) |
| `llvm/lib/Support/CommandLine.cpp` | 559.4 | 957.3 | +397.9 ms (+71.1%) | 67.5 | 138.0 | +70.6 MiB (+104.6%) |
| `llvm/lib/Support/APFloat.cpp` | 533.4 | 872.5 | +339.1 ms (+63.6%) | 52.9 | 102.0 | +49.1 MiB (+92.7%) |

Note: `UnicodeNameToCodepointGenerated.cpp` is the single largest peak-RSS outlier across
all modes (`134.0 MiB` / `+82.49%` max RSS for both `(ii) -fkiln-written-ref-keys` and
`(iii) -fkiln-written-ref-keys -fkiln-dump-written-ref-census`, and `222.7 MiB` / `+203.22%`
with the extra full text dump), while the compact census dump (`(iii) -fkiln-dump-written-ref-census`)
adds negligible wall time (within 0.6% run-to-run variance) and `~0.9%` sum RSS on top of
`(ii) -fkiln-written-ref-keys`. Census baseline across all 151
TUs (`tests/written_refs_census/llvm-support-cxx17.txt`, `-fclang-compat=19`): 54
`spec-misses` (all `frame=discarded-no-key`: `llvm::SmallVectorImpl::append` 19,
`llvm::SmallVectorImpl::assign` 19, `llvm::function_ref::function_ref` 16), 197,082
committed keys (75,668 alias, 41,512 deduce, 34,655 default, 45,247 partial), 1,914
diverged deduction keys, 170,388 withheld dependent runs, 5,531 inert key commits, 0
dependent no-account commits, and 0 failed-run un-remarked twins.

## 6. Cases that stay a miss

| case | why |
|---|---|
| the failing name is at a site that cannot record it: a dependent template-template argument, a pseudo-destructor, a reflection operand, a qualified member conversion-function-id, a member-qualifier root relook, an implicit dependent member qualifier, an ambiguous occurrence choice, a qualifier prefix with an unsubstituted component (the §18.14.2 list) | the site has no row to give; the scope is poisoned, no key, the WP-4530 miss stays |
| a reached name whose pattern node or written occurrence cannot be found (§18.9.4 "Misses") | the key commits with a miss in its account and the `SpecMiss` at the occurrence |
| an attempt whose arguments at the failing step are dependent or hold an unexpanded pack | no concrete identity. Follow-up on top of #1354 |
| a closure type created inside the attempt appears in its arguments | the identity would be new on every run and never comparable |
| an attempt with no written owner (a synthesised deduction guide, an implicit `operator==`) | no entries to key; unchanged from today |
| a diagnosed error, or the instantiation depth limit, inside the attempt | no key is committed inside an error (§18.14.3) |
| a `diverged` key | two runs of one identity disagreed |
| the conservative charge for a candidate's dependent non-type parameter type (`note_nttp_deduction_gap`) | separate gap, unchanged |
| attempts under a suspension (partial ordering) or inside an image build | they record nothing by rule |
| attempts made in a prefix or module recorded without keys; attempt keys an image left out | the existing gaps; a carried caller's delegation is unlinked |
| past the attempt-key limit | bounded memory |

Not a miss and not recorded, as today: an attempt that reached no lookup (§3.2 item 4).

## 7. Open points (resolved below)

1. **The downstream rule for an account that is not exactly zero on a failed key.**
   The recommendation is to fail closed (§3.1).
2. **`found` on an unresolved row** (§2.2 item 3) is optional. It helps the index and
   may conflict with a restore validation; PR 2's implementer should check before
   relying on it.
3. **#1354 ordering.** This design does not depend on #1354. If #1354 lands first, PR 1
   takes its policy-component convention and the numbers after it. The failed
   `DefaultArg` commit must then also respect #1354's withhold rule for dependent prior
   arguments: a dependent failed default is withheld like a dependent completed one.
4. I did not run the conformance suite or the verifier against the experiment build; the
   experiment only shows what the scopes hold. The cost figures for the new code are
   estimates from counts, not measurements.


## 8. Decisions

1. Downstream fails closed on a failed key whose account is not exactly zero,
   including an absent account.
2. `found` on an unresolved row: optional; PR 2 checks it against restore validation before relying on it.
3. #1354 lands first. PR 1 takes its policy-component convention and the next free numbers, and a dependent
   failed `DefaultArg` is withheld under #1354's rule like a dependent completed one.
4. Each PR measures its cost on a lib/Support-sized unit and runs the conformance suite and the verifier.
