# WP-4245 design study: a checkable completeness account for substitution keys

Design note for WP-4245 (stages WP-4245..WP-4247, WP-4248). Base: kiln main `d3d1d6964`.
Probe sources referenced by name are reproduced inline where they matter.

Contents: 0 findings from probing main · 1 the account · 2 region · 3 "not reached"
and the decision points · 4 delegations (the n8 answer) · 5 data structures, cost,
carriage · 6 failure modes · 7 tests, verifier, census · 8 staging · 9 open questions.

---

## 0. What probing main showed (read this first; it shapes the design)

The request's trichotomy (bound / not reached / unaccounted over the REF_DEPENDENT
entries written in the partial's template-id and NTTP types) is implementable, but
on its own it would report `unaccounted=0` for keys that still hide a by-name
binding. Five things the probes showed:

| # | probe | today on main | consequence |
|---|---|---|---|
| F1 | `PP<T, A1<T>>`, `PP<T, enable_if_t<T::k == 0>>`, `decltype(A3<T>().m)`, `A3<T>::m`, `typename A3<T>::template Z<int>::B0` | every alias-template-id in the arguments is re-expanded from its sugar at match time; the alias's own names get only `spec=<alias>` rows. No `expanded` keyed row is produced on any of these paths. | The alias's names are **not written in the partial**, so the literal region is empty and the literal account says "0 unaccounted". This is the n8 gap (WP-4248), and it is the `enable_if_t` idiom, i.e. most of libstdc++. Needs the *delegation* notion of §4. |
| F2 | `PP<T, C<T>>` (concept-id as a bool argument); `template <class T, Cc<typename T::X> auto P> struct PQ<T *, P>` (type-constraint in the head); `typename D2<T>::type` where `D2` has a default argument `typename U::X` | same shape as F1: rows are `spec=C`, `spec=PQ`, `spec=D2` (template-keyed, not per arguments) | Same class as F1: sub-substitutions with no specialization identity (satisfaction, default template argument). |
| F3 | `template <class T, template <typename T::X::template Z<int>::type *> class TT> struct PP<T, TT<nullptr>>` | the template template parameter's own parameter types are substituted by `check_deduced_template_template_args` **before** `key_scope_open` (`templ/order.rs` `deduce_partial`); rows are `spec=PP@…` | These names are in what the match substitutes. Region must include them; they are unaccounted until the check moves under the scope (the same move WP-4210 made for NTTP types). |
| F4 | `PP<T, requires { typename T::Nope; typename T::X; T::k; }>` matched with the value `false` | the match completes (the partial is selected) but **no key is committed**: the failed requirement's name poisons the scope (`written_specs.rs:478` etc.). | Violates §18.14.1 ("every match that completed has a key"). A requirement failure is not a failure of the match's substitution. Needs an UNRESOLVED keyed row instead of poison inside a requirement (§3.4). Separate bug row. |
| F5 | `requires { …; requires T::k == 0; }` in an argument | the nested requirement's `k` and `==` get no keyed row; two `spec-miss` lines keyed `spec=PQ@<primary>` | Misses are template-level; nothing ties them to the key. §2.4 attributes a miss to the open key scope. |

Smaller ones, all true positives the account will surface on day one:

- **Designators** (`decltype(Agg{.a = T::k})`, repro `r_designator`): the `designator`
  entry is REF_DEPENDENT, in the region, has no row and **no miss**. Unaccounted.
- **Member-pointer qualifier** (`int T::X::*`): the `nns 'X'` entry has no row; a
  template-id-level miss is noted.
- **Macro-spelled argument** (`PP<T *, void_t<DEP(T)>>` with `#define DEP(T) typename T::X`):
  `rows=0`, one miss at the partial's template-id. The WP-4193 bound is a `Loc`
  range and the entry is in a macro location space. (A whole template-id from a
  macro works.)
- **Pack probe leaves a row for an expansion that expands to nothing**:
  `void_t<F2<typename T::X, Ts>...>` with `Ts` empty has a keyed row for `X`
  (recorded by `expand_pattern_impl`'s probe before it meets the pack);
  `F2<Ts, typename T::X>...` has none. Row sets depend on operand order.
- **Correctness bug found on the way (not a written-refs issue; needs its own row):**
  `template <class T, class... Ts> struct PA<T, L<Ts...>, void_t<F2<typename T::X, Ts>...>>`
  does **not** match `PA<int, L<>>` in kiln (v == 0); clang 19 and g++ select the
  partial (the expansion is empty, the pattern is never substituted,
  [temp.variadic]/7). Cause: the probe fails on `int::X` before finding the pack
  (`(Err(e), None) => Err(e)` in `templ/pack.rs` `expand_pattern_impl`). Wrong
  partial selection, order-dependent. Repro `y_probe.cpp`:

  ```cpp
  template <class...> using void_t = void;
  template <class...> struct L {};
  template <class, class> struct F2 {};
  template <class T, class Q, class = void> struct PA { static constexpr int v = 0; };
  template <class T, class... Ts>
  struct PA<T, L<Ts...>, void_t<F2<typename T::X, Ts>...>> { static constexpr int v = 1; };
  static_assert(PA<int, L<>>::v == 1);   // clang, gcc: ok; kiln: fails
  ```

Confirmed as asked:

- A match that fails (substitution failure, comparison, constraints) commits no key
  (`deduce_partial` closes with `r.is_some()`; probe `t_fail`), so "remaining entries
  after a SFINAE failure that rejects the partial" never need classifying.
- `||`/`&&` inside an argument expression are **not** short-circuited by
  substitution (all operands get rows); only constraint normal forms short-circuit,
  which is `Satisfaction` territory.
- A discarded `if constexpr` branch inside a lambda in an argument gets no rows
  (correct, needs a positive mark). A non-generic lambda body is substituted
  eagerly (rows); a generic lambda's body is rebuilt and its still-dependent
  names get `SUBST_DEPENDENT` rows (already "bound" in the request's sense).
- Member partials: names depending only on the enclosing class's parameters are
  bound when the class is instantiated (`spec=Outer<n::S>`), not by the match.
  The account needs an "outer-bound" state for them (§2.3).
- Entry ids are in recording order and the entries of one template-id (including
  lambda bodies and their locals inside it) are one contiguous id run, also when
  macro-spelled. The region should be id spans, not `Loc` ranges.

---

## 1. The account

For a committed key K, three components. K is *complete* when all three are zero.

1. **Region component** (static side, the request's definition): every region entry
   (§2) is exactly one of
   - `bound`: ≥1 qualifying keyed row (§6.1), `SUBST_DEPENDENT` included;
   - `outer`: member partials only: bound by the instantiation of the enclosing
     class that produced the member partial (§2.3);
   - `not-reached`: a decision point of §3 positively marked it;
   - `cut`: written in a requirement whose substitution was abandoned at a
     *recorded* failure (§3.4) — reported separately, see Q2;
   - `unaccounted`: anything else.
2. **Miss component** (dynamic side): the number of concrete resolutions performed
   while K's scope was the row target that could not place a row (today's
   `SpecMiss`, WP-4192's contract). They count as unaccounted on K, with the
   partial's `spec-target` entry as the anchor when the entry is unknown.
3. **Delegation component**: the sub-substitutions without a specialization
   identity that K's substitution ran (alias expansion, default template argument,
   satisfaction check/concept-id; §4). Each is `linked` when a committed key of
   that identity exists, else unaccounted.

Why 2 and 3 are needed: the region component only catches a recording site that
is silent *for an entry written in D*. F1/F2 are bindings through names written
elsewhere; F5 and the macro case are sites that know they failed. With all three,
the spec sentence becomes true in the sense the consumer needs:

> A committed `PartialMatch` key with no unaccounted entry has, for every dependent
> name written in what the match substitutes, the declaration it bound, the fact
> that it is still dependent, or the fact that the substitution did not reach it;
> and for every alias template, default template argument and satisfaction check
> the match ran, a key of its own with the same guarantee.

(If Q2 is answered "strict", drop `cut` and those entries are unaccounted.)

The stored number: `unaccounted(K) = region-unaccounted + misses + unlinked delegations`,
saturating `u16` in `SubstKey`'s two padding bytes (offsets 2–3; the struct stays
24 bytes), with `0xFFFF` reserved for **no account** (region unknown: the partial
came from a source recorded without the table, §5.4). `foreign` (§6.2) and `cut`
are separate counters, not part of `unaccounted`.

---

## 2. The region

### 2.1 Representation: entry-id spans recorded at parse time

`WrittenRefs` gains (keys on only) a region table:

```rust
// kiln_ast::written_refs
pub struct RegionSpan { pub lo: u32, pub hi: u32, pub part: RegionPart /* u8 */, pub index: u16 }
pub enum RegionPart { Args = 0, NttpType = 1, TtpParams = 2 }   // non-exhaustive
subst.regions: FxHashMap<DeclId /* written declaration, first decl */, (u32 start, u16 len)>
subst.region_spans: Vec<RegionSpan>          // 12 bytes each
```

`[lo, hi)` are raw `WrittenRefId` indices taken with `written_refs.len()` before and
after the parser parses the construct. A region entry is an entry in a span with
`REF_DEPENDENT` set. The read API yields them lazily:
`WrittenRefs::subst_region(key) -> impl Iterator<Item = (WrittenRefId, RegionPart, u16)>`
(resolving a member partial to its written pattern, §2.3), and
`subst_region_spans(decl) -> &[RegionSpan]`.

Why id spans rather than the WP-4193 `Loc` bound (`templ.partial_arg_ends`):

- macro-spelled arguments are in the span (the `DEP(T)` case above is not inside the
  `Loc` bound today), as are arguments containing an `#include`/`#embed` (the `Loc`
  bound refuses those);
- a lambda's body and locals written inside an argument have other `enclosing`
  declarations but are in the id run;
- no source manager query at close; carriage is two integers.

Precondition (debug-asserted when the `Loc` bound exists, and a unit test): entries
are appended in recording order, a tentative scan records nothing (§18.5), nothing
else records main-table entries while an argument list is being parsed
(instantiation adds none), and late-parsed bodies of a local class inside a lambda
inside the list are replayed before the list ends.

### 2.2 PartialMatch: which spans

For a class or variable template partial specialization D as written:

| part | span | recorded by | substituted by |
|---|---|---|---|
| `Args` | from just before the first template argument of D's declarator template-id to just after its last (the `spec-target` entry, recorded after the arguments, is outside or harmless: it is never DEPENDENT). One span for the whole list; `index` 0. (Per-argument spans, `index` = written argument, are a cheap refinement that lets the dump name the root slot; optional.) | `templ/spec.rs` (`note_partial_arg_range` call site, ~772) and `templ/var.rs` (~834); the two marks come from the parser's template-id parse | `partial_args_match_in` |
| `NttpType` | per non-type template parameter of D's own (innermost) template-head: its decl-specifier-seq and declarator, `index` = parameter position; recorded only when the span holds a DEPENDENT entry | the template-parameter parse | `check_deduced_partial_nttp_types` (WP-4210) |
| `TtpParams` | per template template parameter of D's head: its own template-parameter-list; recorded only when it holds a DEPENDENT entry | the template-parameter parse | `check_deduced_template_template_args` — **currently before the scope opens (F3)** |

Not in the region, by definition:

- D's requires-clause and the type-constraints of its parameters: they belong to the
  `Satisfaction` key of D's associated constraints, which the match *delegates* to
  (§4). A constrained-placeholder NTTP (`C<typename T::X> auto P`) has its
  `NttpType` span recorded; at the `TypeView::Auto` skip in
  `check_deduced_partial_nttp_types` the span is marked not-reached with reason
  `Constraint` (the delegation carries it).
- D's body, base list, and the qualifier of an out-of-line member partial
  (`template <class U> template <class T> struct Outer<U>::PP<T *>`: `Outer<U>::` is
  before the span); the outer template-heads of such a definition.
- Names written in the primary template (its parameter types and defaults), which
  the final `check_template_args(p.template, &out, …)` conversion in
  `partial_args_match_in` can substitute: rows from there are `foreign` (§6.2).

Per case asked:

- **NTTP types**: `NttpType` spans. Two shortcuts in `check_deduced_partial_nttp_types`
  do *not* substitute and must **not** mark: `!is_instantiation_dependent_type`
  (the span has no DEPENDENT entry if the predicate is right; if it has one, it is
  correctly unaccounted) and the `UNEXPANDED_PACK` branch that only calls
  `value_fits_param_type` (a kiln shortcut, not a rule of the language: unaccounted
  until it substitutes).
- **Packs**: nothing special in the region; expansions are a not-reached matter (§3.1).
- **Alias templates in arguments**: the alias-template-id's *arguments* are written in
  D and are in the span. The alias's own type-id is not; it is a delegation (§4).
  The region therefore contains, for `PP<T, A1<T>>`, no dependent entry, and the key
  has one delegation `alias:A1<n::S>`. **n8 is unaccounted (1, delegation) until
  that key exists.**
- **Default template arguments** of templates named in the arguments
  (`typename D2<T>::type` with `D2<U, V = typename U::X>`): not in D's region; a
  `DefaultArg` delegation. (A partial specialization has no default arguments of
  its own.)
- **Lambdas in arguments**: body, captures, parameter types and locals are in the
  `Args` span. Default arguments and the noexcept-specifier of the call operator
  and a trailing requires-clause are substituted lazily or never: decision points
  (§3.5).
- **requires-expressions in arguments**: in the span; requirement order is a
  decision structure (§3.4).
- **decltype / sizeof / alignof / noexcept operands**: ordinary region entries;
  unevaluated operands are fully substituted (repros `wa2b_*`, `r_alignof_in_bound`,
  `r_noexcept_operand` confirm rows).
- **Macro-expanded arguments**: in the span by construction. (Their rows are missing
  today; with spans available `partial_arg_scope` can take the occurrence from the
  span's entries instead of a `Loc` limit — a follow-up that removes the miss.)
- **PCH/BMI-imported partials**: the spans are carried (§5.4). A partial from a
  producer without the table has no region: its keys get `0xFFFF` ("no account").

### 2.3 Member partials and partials of member templates

Key.template is the member partial M of a class specialization
(`Outer<n::S>::PP<T, …>`), instantiated from the written W. `region(M) = region(W)`
(walk `Ast::instantiated_from` while `partial_spec_info` holds, as
`written_partial_pattern` does). The instantiation of `Outer<n::S>` already
substituted W's arguments and head once: names that depend only on `U` were bound
then, with `specs()` rows keyed `spec=Outer<n::S>` (probe `f_member`:
`typename U::X` → `spec=Outer<n::S>`, `typename T::X` → keyed row).

State `outer` needs positive evidence, cheaply (`specs_of(entry)` is a linear scan
of all rows, unusable at close). When the class instantiation creates M (the site
that substitutes W's arguments/head for M; keys on only):

```
let before = written_refs.spec_len_raw();
… substitute W's argument list and head …
outer_bound[M] = sorted, deduped { r.entry : r in specs[before..], entry in region(W) spans }
```

Stored as a run in a `u32` pool (`subst.outer_bound: FxHashMap<DeclId, (u32, u32)>`),
only when non-empty. At close of a key of M, a region entry without a keyed row
that is in `outer_bound[M]` is `outer`. An entry the class instantiation resolved
silently is in neither set → unaccounted (fail-closed). An entry the class
instantiation could not place has a `SpecMiss` keyed by the class specialization
(existing contract) and is unaccounted on the key too. Nested classes: the run is
captured per M whatever the depth, since each level's instantiation re-creates M.

A partial of a member template of a class template, written in the class or out of
line, is the same case. A partial of a member template of a *non-template* class is
an ordinary D.

### 2.4 The miss component

`note_written_spec_miss` / `finish_missing_spec_row` (`written_specs.rs`) already
decide "concrete resolution, row not placeable". Add: when `written_key_owner()`
gives a scope in `Record` mode (not silenced), `scope.misses += 1` (saturating) in
addition to the template-level `SpecMiss`. This is what ties F5 and the macro case
to *the key* instead of to the template. Exempt as today: failed substitution,
discarded trial (`in_written_resolution_trial`).

### 2.5 Sketch for the other kinds

Same mechanics, different spans; all recorded at the declaration's parse:

| kind | region of `template` | notes |
|---|---|---|
| `Satisfaction` of a concept | the concept's constraint-expression | atoms are the unit of not-reached (§3.6); parameter mapping substitution is where rows come from |
| `Satisfaction` of a constrained declaration | each type-constraint of its template-head (span per parameter), the head's requires-clause, the trailing requires-clause; for a partial specialization the same of its head | for a member of a class template specialization "as itself": the written member's spans, with the `outer` rule of §2.3 |
| `DefaultArg` | the default template argument after `=` of `SubstKey::parameter()` (per §18.9.1 the occurrence that wrote it, on whichever redeclaration) | one span |
| `Alias` | the alias-declaration's defining-type-id; plus NTTP-type/TTP spans of its head if a use substitutes them when converting arguments (to be checked against `alias_template_type`) | rows here are never `expanded`; the alias's entries are its own |

`unaccounted` uses the same three components for every kind. For an `Unsatisfied`
`Satisfaction` key the atoms after the deciding one are not-reached and the
deciding atom's failed names carry UNRESOLVED rows (already the case per §18.14.2).

---

## 3. "Not reached": positive marks only

Rule: an entry is not-reached only if a decision point executed
`key_scope_not_reached(...)` for it while K's scope was the owner. Silence is
unaccounted. Two marking primitives feed one per-scope list:

- **M-entry** (single entry): used by the empty-expansion sweep (§3.1), which
  already visits every recording site of the skipped pattern.
- **M-span** (entry-id interval): used where a whole written construct is skipped
  and the node has identity (statement, requirement). The interval comes from a
  parse-time side table (§3.3).

Marks are honoured only from the scope's own substitution: `written_key_owner()`
(the same walk that attributes rows: lambda substitution, binding initializer and
requirement instantiation frames are transparent; any real instantiation or
alias frame stops it) must give K's scope, and it must be in `Record` mode. So a
nested instantiation that happens to skip an interned type equal to one of D's
cannot mark D's entries. Precedence at close: `bound` > `outer` > `not-reached` >
`cut` > `unaccounted` (an entry reached in one pack element and skipped in a
construct elsewhere is bound).

### 3.1 Empty pack expansion — `templ/pack.rs` `Substituter::sweep_empty`

Single choke point for every expansion that expands to nothing (type lists,
template arguments, call/init lists, base lists, folds via `fold`,
`check_deduced_partial_nttp_types`' NTTP packs). It already calls
`key_scope_suspend()` and re-runs the pattern closure in "sweep" mode, discarding
results. Change: make that suspension a distinguished kind,

```rust
key_scopes.suspend: Vec<(u32 below, usize depth, SuspendKind)>   // Trial | EmptySweep
```

and in `Sema::written_row_keys(w, node)` (10 call sites, all recording sites go
through it; plus `note_keyed_still_dependent`), when the owner scope exists, is in
`Record` mode, and is silenced by an `EmptySweep` suspension (not by an outer
`Trial`), push `w` as an M-entry instead of returning a row target. No new visitor:
the same sites that would have produced the rows produce the marks, including
through member-partial rebuilds (they find `w` through the carried pattern node).

Limits, all fail-closed: a sweep that aborts on a failure inside the pattern leaves
the rest unmarked; an entry whose site is silent is unmarked.

Two companion fixes (both visible in `y_probe`):

1. **Discard probe rows.** `expand_pattern_impl` runs the probe with the scope
   recording. When the probe found a pack (`found.is_some()`), truncate the scope's
   row buffer to its length before the probe (elements re-record; "kept once"
   de-duplicates). Otherwise an empty expansion keeps rows for names the standard
   never substitutes and row sets depend on operand order.
2. **The probe-failure bug** (§0): when the probe fails before finding a pack and
   the pattern has an unexpanded pack that is empty under the arguments, the
   expansion is empty, not a failure. Separate correctness row; mentioned here
   because the fix changes which keys exist.

`fold` (`templ/pack.rs:681`): the pattern operand goes through the expansion above;
`fold_applied_none` already gives the operator entry a `(builtin)` row (probe
`d_shortcircuit`: `&&` has a row for `L<>`; `k` and `==` are not reached). The
optional init operand is always substituted.

`size_of_pack`, `pack_indexing_expr/type`: the operand is a pack name (never
DEPENDENT, §18.5); the index expression is substituted. No mark needed.
`pack_indexing` selects one element after expanding the pack: if the implementation
substitutes only the selected element of a pattern with names, that is a decision
point (M-entry via the same sweep trick or unaccounted); to be checked when the
census shows `pack-index` roles.

Partially substituted expansions (`Expansion::Unexpanded`, `retain`/`keep`): the
pattern is rebuilt once and its names are still dependent → `SUBST_DEPENDENT` rows
(bound). Nothing to mark.

### 3.2 Discarded statement — `templ/subst/stmts.rs` (~L789–L812, the `if constexpr` arm)

The closure `empty(me, at)` builds the empty compound for the branch not taken and
already pushes its source range to `Substituter::discarded`. Add
`me.sema.key_scope_not_reached_node(SkipNode::Stmt(branch))` (M-span). Only
reachable from a region through a lambda body (or a statement-expression) written
in an argument. A `consteval if` in a template pattern is not decided by
substitution (both branches are substituted). `template for` over an empty
expansion: route through §3.1 if its body is expanded by `expand_pattern`,
otherwise add an M-span at its zero-iteration exit (check `stmts.rs`).

Also `stmts.rs` ~L828 ("the `else` branch of a statement whose `then` branch failed
is not instantiated", WP-826) is an error path: an error was diagnosed, the key is
not committed. No mark.

### 3.3 The interval side table for M-span

Parse-time, keys on, only while the parser is inside a region construct (a depth
counter set by the partial's template-id / template-head parse; later by the other
kinds' regions), so it stays tiny:

```rust
pub enum SkipNode { Stmt(StmtId), Requirement(ExprId /* requires-expr */, u16 /* index */),
                    LambdaDefaultArg(DeclId /* param */), LambdaNoexcept(DeclId), LambdaRequires(DeclId),
                    Atom(ExprId) /* Satisfaction, later */ }
subst.skip_spans: FxHashMap<SkipNode, (u32 lo, u32 hi)>
```

Recorded where the parser finishes the construct (mark before, `len()` after), only
if non-empty. **Carry on rebuild:** a member partial's arguments are rebuilt by the
class instantiation, giving new `StmtId`/`ExprId`s; the three rebuild sites (an
`if constexpr` whose condition stays dependent, `requires_expr`'s
dependent/pending return and `defer_requires`, the lambda rebuild in
`subst/lambda.rs`) copy the interval to the new node, exactly as
`note_keyed_still_dependent` carries pattern nodes. A missing carry means the mark
finds no interval → entries stay unaccounted (fail-closed). A debug counter
(`skip_node_without_span`) makes the gap visible in the census.

Alternative considered: a pattern walker that enumerates pattern nodes of the
skipped construct and looks up `pattern_entry(node)` (no parser change, no carry;
`expr_packs`/`type_packs` in `pack.rs` show the shape). Sound too, but its
completeness mirrors every recording site and types need occurrence resolution by
`Loc` range, which breaks with macros. Keep as the fallback if the parser plumbing
is resisted.

### 3.4 requires-expression — `templ/concepts/requires.rs` `Substituter::requires_expr`

- Loop over `items` with `break` when `self.requirement(...)` returns `None`
  (L195–L200): requirements `i+1..n` are not substituted → M-span
  `Requirement(e, j)` for each `j > i`.
- `requires_params` failing (`ok == false` before the loop): all requirements are
  not reached → M-span for each.
- The deferral return (L207–L211, `defer_requires`): the requirements after the
  first one left dependent are kept as pattern and substituted later, outside this
  scope → mark them not-reached with reason `Deferred`. (Their later substitution
  through `deferred_requires_expr` runs under whatever frame is current then; if K
  is closed, rows go to `specs()`/misses as usual.)
- **The failing requirement i itself.** Today its failing name *poisons* the scope
  (F4), so a completed match loses its key. Change: in a
  `RequirementInstantiation` frame (and the nested-requirement constraint
  substitution reached from one), a name that resolves to nothing records a keyed
  row with `UNRESOLVED` (as a `Satisfaction` key's rows may, §18.14.2) and does not
  poison. §18.14.2's last sentence is amended: "…a committed key of the kinds other
  than `Satisfaction` has an unresolved row only for a name written in a
  requirement of a requires-expression."
  The other entries of requirement i that have no row are after (or beside) the
  failure in substitution order, but the abort is an `Err` unwinding through
  arbitrary `?`s; no site can positively mark them. They are classified **`cut`**:
  "in a requirement that has an UNRESOLVED row or a recorded failure
  (`Requirement(e, i)` marked *failed* by the `None` return)". `cut` is not
  `not-reached` (we do not claim it) and not silently fine: it is its own counter.
  A silent site hiding in a failed requirement is caught wherever the same
  requirement succeeds (silence is a property of the site, not of the arguments);
  the census reports `cut` by role.
- Nested requirement (`Requirement::Nested`, `req_subst_constraint`, L490 ff.):
  today a constraint-substitution frame that does not reach the scope → F5's
  misses. Make the nested requirement's constraint substitution transparent for a
  scope whose requirement instantiation it is part of (the frame walk in
  `written_key_owner` already has the "continue outward to the satisfaction check
  of the same entity" rule; add "…or to the requirement instantiation that
  encloses it"). `sat_nested_with_locals` (atoms checked one by one after a
  failure) runs satisfaction: a delegation (§4), or `cut` for that requirement.
- Return-type-requirement (`return_type_requirement`): a type-constraint check →
  delegation to `Satisfaction` of the concept-id.
- `replay_requires_access` adds no names.

### 3.5 Lambdas — `templ/subst/lambda.rs`

The body of a lambda in an argument is substituted when the closure type is
rebuilt (rows; generic → `SUBST_DEPENDENT`). What is *not* substituted then, each a
decision point to hook where the code skips it (`Deferred` reason, M-span):

- default arguments of the call operator's parameters ([temp.inst]/11–12: only when
  used) — `LambdaDefaultArg(param)`;
- the noexcept-specifier when its instantiation is deferred ([temp.inst]/15) —
  `LambdaNoexcept(call_op)`; if kiln substitutes it eagerly for lambdas, no hook;
- a trailing requires-clause / constrained parameters of the lambda (checked at the
  call; `lambda.rs` ~L533 "deferred constraints") — `LambdaRequires(call_op)`, and
  when checked inside the scope, a delegation.

The implementer confirms each by reading the three sites; if a part turns out to be
substituted eagerly, its entries have rows and no hook is added. Anything not
hooked stays unaccounted — the census tells.

An "unevaluated lambda" is not a skip: `decltype([]{…})` substitutes the body.

### 3.6 Short-circuit in constraint contexts (Satisfaction, later)

Not reachable from `PartialMatch` rows (the match's constraint check records under
no `PartialMatch` scope, §18.14.3). For the `Satisfaction` stage, the decision
points are in `templ/concepts/sat.rs`: the conjunction/disjunction walk that stops
at the deciding operand (remaining atoms: M-span `Atom(expr)`), an atom whose
parameter mapping fails (the atom is the deciding failure: UNRESOLVED row + `cut`
for the rest of the atom), a fold-expanded constraint over an empty pack (§3.1),
and an atom answered from the cache (its rows are replayed at the atom's position,
§18.14.4, so it is reached, not skipped). Inside an *expression* (`a || b` as an
NTTP argument) there is no short-circuit in substitution; evaluation
short-circuits but binds no name.

### 3.7 Deferred overload sets (§18.14.3 "kept once")

An overload set rebuilt under the scope and resolved later patches its buffered
row; "if the scope closed meanwhile the keyed half is dropped". For the account:
at close, a buffered row that is still *pending* (it has a `subst_pending` patch
registered: `WrittenRefs::take_subst_pending` would find it) is **not** a
qualifying row; its entry is unaccounted unless another qualifying row exists. On a
committed `PartialMatch` key this should not occur (operands are unevaluated and
calls are resolved while the deduction frame is up); the verifier asserts the
pending map holds no entry of a scope at its close, and the census counts
`pending` separately so a nonzero is visible.

### 3.8 Not decision points (documented so nobody adds a mark)

- SFINAE failure rejecting the match: key not committed (confirmed).
- Partial ordering and `partial_args_match(..., ordering = true)`: `Trial`
  suspension; records nothing, marks nothing.
- `Skip` scopes (identity committed or open further out): no rows, no marks; the
  committed key's account is that of its first completed run, like its rows.
- Image builds (`image_builds != 0`): `Skip`; the image's key carries its own count.

---

## 4. Delegations (alias, default argument, satisfaction) — the n8 answer

**Model.** Alias expansion, default-template-argument substitution and satisfaction
are substitutions of *another* template's pattern with concrete arguments. Their
names are not written in D; today their rows are template-keyed `specs()` rows
(`spec=A1`), merged over all uses, which is exactly why the keyed table has kinds
for them. The account must not flatten them into D's key:

- Flattening (emit the alias's rows under the `PartialMatch` key with `expanded`)
  cannot be checked per use. `PP<T, A1<T>, A1<T *>>` expands `A1` twice; "the
  alias entry has ≥1 row under K" says nothing about the second expansion — a false
  `bound` (§6.1).
- Linking is compositional: K records that it ran `alias:A1<n::S>`; that key has
  its own region (§2.5) and account.

**Mechanism.** One call, `Sema::key_scope_delegate(kind, template, args, extra)`,
at the *entry* of the three functions §18.14.3 names — `alias_template_type`
(`templ/class.rs`), `default_template_arg_in` (`templ/args.rs`), `satisfy`
(`templ/concepts/sat.rs`) — **before any memo/cache lookup** (an alias
specialization reused, a cached satisfaction answer and a cached atom push no frame
and would otherwise be silent), when the arguments are concrete. If
`written_key_owner()` gives a recording scope, the identity is pushed (deduped)
onto `scope.delegations`. With keys off or no scope open: one test of the empty
scope stack. When the later stages open scopes of those kinds, `key_scope_open`
itself performs the delegate step for its outer owner.

`partial_constraints_ok` (the match's own constraint check) delegates
`Satisfaction(partial, deduced)` explicitly: the scope is open, but no frame owns
it at that point.

**At close**: each delegation is `linked` if
`subst_key_of(kind, template, args, extra)` is committed (note: the child may have
been committed earlier in the unit — fine, the identity is the link), else it
counts 1 unaccounted. Until stages 2–4 of §18.14 open those kinds, *every*
delegation is unaccounted: the census number for libstdc++ will be dominated by
`alias` (enable_if_t, void_t is `void` and has no dependent name — see below) and
`sat`. That is the honest state: those bindings are invisible per key today.

Refinement that removes the trivially-complete cases immediately: a delegation to
a template whose region has **no DEPENDENT entry** (`template <class...> using
void_t = void;`, `template <class T> using id = T;`, a concept `= true`) is
`linked-trivial`: nothing can bind by name there. This needs the delegate's region
spans (recorded for alias type-ids / default arguments / constraint-expressions
from PR 1 on, cheap) and makes `void_t`, `type_identity_t`, `__void_t` clean.

**Persisted (stage 3)**: `subst_links(key) -> &[SubstIdentity]` (16 bytes each, or
`SubstKeyId` once all linked) so a reader can walk the closure. PR 1 only counts.

**What about `expanded` rows?** They stay as specified (§18.14.2) for the case
where D's pattern holds an alias's expansion with no sugar; none of the probed
forms produces one on main (F1). Under the account an `expanded` row is outside
the region and is counted in `expanded`, never as `bound`; a path that produces
them is still required to delegate, or its coverage is unknown. WP-4248's fix
should therefore be "open `Alias` scopes (stage 4 of §18.14) and delegate", not
"emit expanded rows under the partial key". If WP-4248 has already chosen the
flattened form, see Q1.

**Real instantiations are not delegations.** `F<typename T::X>::value`,
`vt<typename T::X>`, `dv<T>()` name specializations that are declarations: their
names are covered by `specs()` rows keyed by that specialization, and a reader
reaches the specialization from the row (`entity`, `naming`) or the root. The
account does not chase them. (A nested partial match run by such an instantiation
has its own `PartialMatch` key.) Failed overload candidates' substitutions are not
recorded anywhere (§18.9.3) — out of scope here, see Q5.

---

## 5. Data structures, cost, carriage

### 5.1 Transient (per open scope, `kiln_sema::written_keys::KeyScope`)

```rust
not_reached: Vec<(u32, u32)>,      // entry-id intervals; an M-entry is (w, w+1); pooled like `rows`
failed_reqs: Vec<(u32, u32)>,      // intervals of requirements that failed (for `cut`); pooled
delegations: Vec<SubstIdentity>,   // deduped linear (tiny); pooled
misses: u16,
rows_mark_stack: (reuses Substituter-local u32 for the probe truncation, not in the scope)
```

`KeyScopes.suspend` elements grow by one byte (kind). All of it exists only when a
scope exists, i.e. keys on.

### 5.2 Close: O(region + rows + marks)

```
R = region_entries(written pattern of key.template)   // memoized per written D: sorted Vec<u32>
                                                       // of DEPENDENT entries in its spans, built
                                                       // on the first close that needs it
bits_bound, bits_nr, bits_cut = scratch bitsets of |R| (pooled Vec<u64>)
for row in scope.rows:
    if !qualifying(row): continue                       // §6.1
    match R.binary_search(row.entry):
        Ok(i)  => bits_bound.set(i)
        Err(_) => if row.flags & SUBST_EXPANDED != 0 { expanded += 1 }
                  else if in_spans(row.entry) { /* non-dependent entry looked up again: fine */ }
                  else { foreign += 1 }
for (lo, hi) in scope.not_reached: set bits_nr over R ∩ [lo, hi)       // two binary searches
for (lo, hi) in scope.failed_reqs: set bits_cut over R ∩ [lo, hi)
outer = outer_bound[key.template] (member partials)                    // merge walk, both sorted
unacc_region = |R| - popcount(bound | outer | nr | cut)
unaccounted  = sat16(unacc_region + scope.misses + unlinked(scope.delegations))
```

Memoizing `R` per written partial makes repeated matches of one partial (the common
case: thousands of `enable_if`/`is_same` matches) cost O(rows log |R|) each, and
most partials have |R| ≤ 4. No hashing on the path. A partial never matched never
builds `R`.

### 5.3 Committed

- `SubstKey` gets `unaccounted: u16` in its padding (size test unchanged: 24).
  `SubstKey::unaccounted() -> Option<u16>` (`None` for `0xFFFF` = no account).
- Stage 2: `WrittenRefs::subst_unaccounted(key) -> &[WrittenRefId]`: the region
  entries classified unaccounted (real region entries only; misses and delegations
  are reported by count), stored as runs in a `u32`
  pool with `FxHashMap<SubstKeyId, (u32, u32)>` **only for keys with a non-empty
  list**. At the target (0 everywhere) this is empty: zero bytes per key.
  `not-reached` needs no storage: it is `region − rows − outer − cut − unaccounted`,
  which a reader derives; `subst_account(key) -> SubstAccount { region, bound, outer,
  not_reached, cut, unaccounted_entries, misses, delegations, unlinked, foreign,
  expanded }` computes it on demand from the tables (needs `cut` stored: 1 more
  `u16`-pair side map only when non-zero).
- Per written partial: spans (12 B each, typically 1–2), lazily `R` (4 B per
  dependent entry). Per member partial instantiation: `outer_bound` run when
  non-empty. Skip-span table: 12–16 B per skippable construct inside a region (rare
  for partials).
- Memory report: fold into `written_refs.subst`; add rows `written_refs.subst.regions`
  (count: spans) and `written_refs.subst.unaccounted` (count: sum; no bytes) shown
  only with keys on, like `not_completed`.

### 5.4 Zero cost off, tiny on

- Keys off: no span is recorded (the parser-side marks are `if keys_on` around two
  `len()` reads per partial), `key_scope_open` returns `None`, every new hook is
  behind `key_scopes.scopes.is_empty()` (already the first test of
  `written_key_owner`) or `subst_keys_on()`. `subst_mem() == (0, 0)` stays true and
  stays unit-tested. `SubstKey` and `InstFrame` do not grow.
- Keys on, hot template path: nothing per substituted node. Costs are per
  *decision* (empty expansion: one push per recording site visited by the sweep
  that already runs; discarded branch: one map lookup), per *delegation* (one
  push after an empty-stack test) and per *close* (§5.2). The constexpr evaluator
  is not touched at all.

### 5.5 Dump

```
keys  key=partial:PE@18:40<n::S, L<>, void> rows=0 unaccounted=0
keys  key=partial:PP@18:27<n::S, void> rows=0 unaccounted=1
keys  key=<…> rows=<n> unaccounted=<k>[ foreign=<f>][ cut=<c>]      // optional parts only when non-zero
keys  key=<…> rows=<n> unaccounted=?                                  // no account (0xFFFF)
```

Stage 2 adds, after the root lines, one line per unaccounted item, sorted:
`keys  key=<…> unaccounted <line>:<col> <role> '<name>'`,
`keys  key=<…> unaccounted miss`, `keys  key=<…> unaccounted alias:A1@16:26<n::S>`.
With keys off the dump is unchanged (existing guarantee).

### 5.6 PCH snapshot and module image

- **PCH** (`pch_snapshot.rs`, `FORMAT_VERSION` 240 → 241): `SubstKey` is `Snap`
  already — the count rides in the struct for free once the padding is a named
  field. The section gains: `regions` + `region_spans`, `outer_bound` (+ pool),
  `skip_spans`, and from stage 2 the unaccounted-entry runs. Restore validation
  (each `Invalid`): spans `lo ≤ hi ≤ entries.len()`, region declarations are
  declarations, an unaccounted run's entries are in the key's region, a count of 0 with a
  non-empty run is invalid. A prefix
  made with the table but an older writer cannot occur (version bump). A prefix
  made *without* keys: `Unrecorded::PrefixKeys` as today; its partials have no
  regions (regions are recorded only with keys on, §5.4), so a match in the main
  file of a prefix partial recorded without keys has no region → key committed
  with `0xFFFF`. `subst_keys_complete()` is already false in that configuration.
  `templ.partial_arg_ends` stays as is (it serves the occurrence rule, keys or not).
- **BMI** (`bmi_image/refs.rs`, `IMAGE_VERSION` 133 → 134): the key record gains
  the `u16`; the `refs` section gains region spans per carried partial (as two
  mapped entry references — the importer merges the unit's entries, so the span is
  re-derived as [map(lo), map(hi−1)+1) and **validated contiguous**: if the merge
  does not preserve the run, the region is dropped and keys of that partial matched
  by the importer get `0xFFFF`; see Q6), `outer_bound` for carried member partial
  instantiations, skip spans of carried regions, and stage 2's runs under the
  existing rule "a key is carried with its rows and its root, or not at all" —
  extended to "…and its account". A key left out is already counted
  (`ModuleKeysLeftOut`).
- The sub-switch stays outside a PCH's identity and inside an implicit module's
  cache key, as now.

---

## 6. Failure modes

### 6.1 Qualifying rows, and how a false `bound` is prevented

A buffered row makes its entry `bound` only if it is one of: entity present;
`SPEC_BUILTIN`; `SUBST_DEPENDENT`; `UNRESOLVED` on an entry inside a requirement
(§3.4). Not qualifying: a pending overload row (§3.7); any row with no entity and
none of those flags (verifier error: such a row should not exist).

Sources of a row "for a different instantiation":

- *Another key's rows*: impossible by construction — rows live in the scope's
  private buffer and a row is pushed only when `written_key_owner()` gives that
  scope (nested instantiations, alias frames and other keys' scopes stop the walk).
  The verifier re-checks from the committed table: every row of K has an entry in
  K's region spans, or is `expanded`, or is counted `foreign`.
- *Probe rows of an empty expansion*: fixed by truncating the buffer (§3.1).
- *One entry, several reaches* (pack elements, a type written once and reached
  twice): the account is per entry, not per reach. A reach that could not place
  its row is a miss on the key (§2.4), so a *noisy* partial failure is counted; a
  site silent on one reach but not another is the residual blind spot. Stated in
  the spec as a limit. (Making it exact needs a reach counter per entry per scope —
  one `u8` per region entry in the scratch bitset's place, comparing reaches noted
  at `written_row_keys` with rows pushed. Cheap; propose as a debug-build verifier
  check first.)
- *Flattened alias rows* (`expanded`): never `bound` (§4).
- *`Skip` scopes and re-runs*: they record nothing; K's account is its first
  completed run's, consistent with its rows.
- *Member partial*: an `outer` classification needs a row recorded during the
  creation of this M, not any `specs()` row of the entry (another class
  specialization's row does not count).

### 6.2 Rows outside the region

- `expanded` (flag set): counted `expanded`.
- In the spans but on a non-DEPENDENT entry (a member qualifier looked up again,
  §18.9.1): in-span, counted nowhere.
- Otherwise `foreign`. Known source: the final `check_template_args(p.template, …)`
  in `partial_args_match_in`, which can substitute the *primary's* parameter types
  and defaults under the deduction frame. Target: `foreign == 0`, by delegating
  (`DefaultArg`) or by moving that conversion out from under the frame that owns
  the scope. Until then the dump shows `foreign=<f>`; a foreign row is a real
  binding the reader should use, with no completeness claim around it.

### 6.3 Typo correction, recovered errors

A corrected or recovered name is an error path: `diags.error_count()` moved since
the open, so the key is not committed. Inside SFINAE no correction runs. Recovery
expressions are `UNRESOLVED` not `DEPENDENT` (§18.2), so they are never region
entries. An entry flipped DEPENDENT→UNRESOLVED by `written_call_failed` at the
definition is not a region entry (`R` is built lazily, after the declaration is
complete, so it sees final flags; assert in debug that no flag of a span entry
changes after `R` is built).

### 6.4 Truncation / rollback

`WrittenRefs::truncate` already drops whole keys that have a row of a dropped
entry. Extend: drop region spans, `R`, `outer_bound`, skip spans and unaccounted
runs whose `lo`/entries are ≥ the mark; drop a key whose *region* loses an entry
(a key with zero rows but a region in the dropped range must go too — today it
would survive; debug assertion "no key is committed inside a tentative parse that
is rolled back past its template" already covers the real cases).

### 6.5 Saturation and "no account"

`u16` saturates at `0xFFFE`. `0xFFFF` = no account. A reader treats both as "not
complete". Stage 2's list is exact regardless of saturation.

---

## 7. Tests, verifier, census

### 7.1 Differential verifier (the WP-4215 pattern: `KILN_VERIFY_WRITTEN_REFS`, `drv_verify_written_refs`)

At end of TU with keys on and the env switch set, recompute every committed key's
account **from the committed tables only** (independent of the close path):

1. Region from spans; rows from `subst_rows(key)`; `outer` from one pass of
   `specs_by_entry()` restricted to rows whose `spec` is an enclosing
   specialization of `key.template` (independent of the captured `outer_bound`).
2. Assert: stored count == recomputed `unaccounted` (stage 1: recomputation treats
   stored not-reached/cut as given; stage 2: exact identity with the stored list).
3. Assert the invariants: every row's entry in region spans, or `expanded`, or
   counted foreign; no non-qualifying row; a key with `unaccounted == 0` has no
   `SpecMiss` whose location lies in its region's source extent (cross-check of the
   miss component against the template-level misses); no entry is both `bound` and
   listed unaccounted; a not-reached entry has no row under that key (after the
   probe-row fix); every `outer` entry has a `specs()` row.
4. **Positive control for silent sites** (the property the request is after):
   for every region entry of a key with `unaccounted == 0` classified
   `not-reached`, its interval/mark must come from a decision whose kind is
   recorded in a debug-only side list; the verifier prints kinds per role.

Run by `cargo xtask test --written-refs-verify` (existing flag family) over
`tests/conformance/`, and wired into the libstdc++/libc++ header sweeps below.
An `error: written-refs verifier: key <…>: <what>` is a test failure.

### 7.2 Census tool

`cargo xtask written-refs census [--std c++20|c++23] <inputs…>` (new xtask module
next to `libstdcxx/` and `libcxx/`): compiles each input with
`-fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-ref-census` (a hidden
driver flag that prints one machine-readable line per key instead of the full
dump: kind, counts, and per unaccounted item its role and reason) and aggregates:

```
kind=partial keys=<n> complete=<n> no-account=<n>
  unaccounted by role:   designator 12  nns 3  type 0  expr 0  operator 0 …
  unaccounted by reason: silent 15  miss 4  delegation:alias 18234  delegation:sat 912  delegation:default 77  ttp-head 3  pending 0
  not-reached by reason: empty-expansion …  discarded …  requirement-remainder …  deferred …  constraint …
  cut by role: …      foreign: …      expanded: …
```

Inputs: every compiling file of `tests/conformance/`, a one-line TU including
`<bits/stdc++.h>` (libstdc++), and the libc++ umbrella set the libcxx runner
already uses, each at C++20 and C++23. Output committed as a tracked baseline
(`tests/written_refs_census/*.txt`); CI fails when a number *rises*. Target: 0 in
every `unaccounted` cell; the delegation cells fall to 0 as stages 2–4 of §18.14
land.

### 7.3 Unit and conformance tests

- `kiln_ast/src/written_refs_subst.rs`: `SubstKey` still 24 bytes; count round trip;
  `0xFFFF`; regions/spans API; truncation drops regions and a zero-row key whose
  region is truncated; keys off allocates nothing (existing test extended).
- `kiln_sema/src/written_keys.rs`: the close classification driven directly
  (bound/outer/not-reached/cut/unaccounted precedence; misses; delegations linked,
  unlinked, trivial; an `EmptySweep` suspension marks, a `Trial` suspension does
  not; a mark from a non-owner frame is ignored; probe truncation).
- `written_refs_carry.rs`, `bmi_image/refs.rs`, `kiln_driver/tests/written_refs_carry.rs`,
  `pch_snapshot.rs`: round trips and each new validation; a prefix without keys →
  `unaccounted=?` on main-file keys of prefix partials.
- New `tests/conformance/written_refs/subst-account-*.cpp`: the 20 `kr267r` repros
  (reduced-from-real-code wording only) plus the probes of §0: alias
  (`unaccounted=1` now, 0 after the Alias stage), concept-id, default argument,
  type-constraint head, TTP head, requires false / remainder / nested, lambda with
  discarded branch, generic lambda, empty expansion both operand orders, fold over
  an empty pack, member partial (both `Outer<…>`), macro-spelled argument,
  designator, member-pointer qualifier, variable template partial, a failed match
  (no key), PCH and module-image variants.
- **Existing tests that change**: every golden with a `keys  key=… rows=<n>` line
  gains ` unaccounted=<k>` — the 46 `subst-partial-*` files and any other golden
  with keys on (mechanical; regenerate and review the non-zero ones by hand). The
  `spec=` lines of the whole corpus must be unchanged (§18.14.8's rule: this is a
  keyed-table-only change). The probe-row fix removes keyed rows from goldens that
  have an empty expansion with a non-pack name before the pack (list them in the
  PR per §18.14.8). The F4 fix adds keys (and UNRESOLVED rows) where a match
  completed through a false requires-expression.

---

## 8. Staging

| PR | content | value | size (non-test / test) |
|---|---|---|---|
| **1. Count + census** | region spans for `Args`/`NttpType`/`TtpParams` recorded at parse (keys on); lazily memoized `R`; close computes `unaccounted = no-row region entries + misses + delegations` with **no** not-reached marks except the empty-expansion M-entry via the `EmptySweep` suspension (it is ~30 lines and removes the dominant false positive); probe-row truncation; `key_scope_delegate` at the three entries + `partial_constraints_ok`, with `linked-trivial`; `outer_bound` capture for member partials; `u16` in `SubstKey`; dump ` unaccounted=<k>`; PCH 241 / image 134 carriage of count + regions + outer_bound; verifier checks 1–3; `xtask written-refs census` + baselines; spec §18.14 text. | The reader gets a sound per-key verdict immediately (over-reports: discarded branches, requirement remainders, deferred lambda parts count as unaccounted — rare in partial arguments). The census gives the real work list by role/reason. | ~900–1200 / ~1500 (goldens excluded) |
| **2. Entry list + remaining marks** | `subst_unaccounted(key) -> &[WrittenRefId]`, `subst_account(key)`; dump item lines; skip-span table + carry; M-span hooks: discarded statement, requirement remainder/deferral, lambda deferred parts, constrained-auto head; `cut` + F4 fix (UNRESOLVED row instead of poison in a requirement; nested requirement transparent); verifier check 4; carriage of runs and skip spans (PCH 242 / image 135). | exact classes; the request's API. | ~700–900 / ~900 |
| **3. Drive the census to 0 for PartialMatch-own causes** (separate small rows, parallelizable) | (a) designator rows; (b) member-pointer qualifier rows; (c) TTP head check under the scope (F3); (d) macro-spelled occurrence via region spans; (e) `UNEXPANDED_PACK` NTTP shortcut; (f) `foreign` from the primary-conversion; (g) the pack-probe matching bug of §0 (correctness, independent, should not wait). | census `silent`/`miss`/`ttp-head`/`foreign` → 0 | 100–300 each |
| **4. Alias keys (§18.14 stage 4) = WP-4248** | open `Alias` scopes in `alias_template_type`, region = defining-type-id, links persisted (`subst_links`). | `delegation:alias` → 0; n8 clean | ~600–800 |
| **5. DefaultArg, then Satisfaction keys** with the same account (§2.5, §3.6) | | remaining delegation cells → 0 | 500 / 1500+ (Satisfaction is the big one) |

PR 1 is the smallest PR that delivers value and is also the measurement that tells
whether PRs 3a–f are the whole list. If PR 1 must shrink further: drop
`outer_bound` (member-partial entries bound by the class show as unaccounted) and
BMI carriage of regions (importer-run matches get `?`); both are sound.

---

## 9. Decisions (resolved with the downstream consumer, 12-03)

The consumer fails closed on any non-zero or unknown count: over-reporting costs
coverage, under-reporting is a wrong answer.

- **D1 (alias delegation): yes, with conditions.** (a) The partial key carries an
  explicit delegation *record* naming the alias key (`alias:A1<n::S>`); the join is
  by record, never inferred. (b) The alias key's own account is complete for that
  argument set (rows for every name its type-id binds, its own unaccounted count).
  (c) Until that key exists the delegation counts as unaccounted. Delegation
  replaces flattened `expanded` rows.
- **D2 (`cut`): yes, with a condition.** The name whose substitution failed must
  itself carry a row (UNRESOLVED) or a miss; `cut` covers only the names after the
  failure point ([expr.prim.req]: substitution stops at the first failure).
- **D3: yes, preferred.** A committed key carries UNRESOLVED rows for names inside a
  requirement; committing no key (F4, WP-4254) is the defect.
- **D4: yes.** One `unaccounted` number; stage-2 item lines tell kinds apart.
- **D5: yes.** The account stops at real specializations (their own
  `specs()`/`spec_misses()`). Failed overload candidates record nothing, **but the
  call's resolution itself must carry a row or a miss.**
- **D6: yes.** `unaccounted=?` is "not complete"; never refuse to commit the key.
- **D7: yes, with a condition.** `outer` is accounted only if the key names the
  enclosing class specialization as a record, so the join to `specs()` is by id.
- **D8: NOT per-entry only.** An entry reached exactly once may use the per-entry
  rule. An entry reached more than once (pack expansions over several elements,
  re-substitution) needs **rows == reaches from stage 1**, else it counts as
  unaccounted (`typename Ts::X...` with a silent second element must not read as
  bound). This moves reach counting (§6.1) into PR 1.
- **D9: yes.** Stage-1 over-reporting is acceptable; under-reporting never is.

Bug order requested: WP-4253 (wrong partial selection) first, then WP-4254, then
WP-4258 (operand-order-dependent row sets); WP-4255/4256/4257 follow the stages.
