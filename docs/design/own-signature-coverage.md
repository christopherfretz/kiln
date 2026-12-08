# Own-signature check coverage (WP-4707)

Reviewed at head `c294cc02f` (PR #1374). Line numbers are for that tree. Every claim marked
"probed" was run against that head (kiln verdict) and clang++-19 (applied edit); the cases,
the probe test and the results are in `probe/` next to this file (`results.txt`,
`probe_test.diff`, one `.cpp` per case).

## 1. Diagnosis

**Verdict: the per-name rules are default-deny, but the *enumeration* of names is default-allow.
That is the fail-open class, and it has a second, independent member that no macro is needed
for (section 4, F10).**

The check has two halves that are coupled only by assumption.

1. A walk over the elaborated signature (`check_sig_type`, `check_sig_expr`,
   `View::written_scan`). It is a *shape* whitelist. At every name-bearing leaf it holds the
   resolved entity and discharges nothing:
   - `namespace_declarator.rs:1180-1184`: `Builtin | TemplateTypeParm | Typedef | Record | Enum => Ok(())`
   - `namespace_declarator.rs:1436-1446`: `DeclRefExpr` checks its qualifier and arguments, not the declaration it names
   - `ns_lookup.rs:5121-5123`: `Typedef { .. } => false`, with the doc comment (`:5107`) "the typedef is
     checked as a name the signature writes"
2. A scan of written-reference rows that is the only place a binding is ever checked. Rows are
   found **by source interval**:
   - `ns_lookup.rs:4255-4259`: rows with raw `range.lo` in the raw `[full.lo, full.hi]`
     (index built from raw values at `:1456-1461`)
   - `namespace_declarator.rs:260`, `:541`: `written_refs_in(extent.full)` over
     expansion-mapped positions (`position.rs:84-107`)

Nothing checks that each leaf of (1) was discharged by a row of (2). A row the interval does
not contain is not "unverified", it is absent, and absence certifies. Each round found one more
way for a row to be outside an interval:

- File locations are below `1 << 31` and macro locations above (`kiln_source/src/loc.rs:8-9`).
  A raw file interval can never contain a macro-located row. F8 is therefore not about
  function-like macros declaring an alias. Probed: `#define TT T` + `using T2 = TT;` and
  `#define ID(t) t` + `using T2 = ID(T);` after the front both certify in every form
  (cases `b`, `c`); the plain `using T2 = T;` refuses (`c2`).
- F7 was the same loss on the driver side (interval collapsed to one expansion point). Its fix
  (`position.rs:100-101`, `namespace_declarator.rs:254-262`) refuses when an *endpoint* is a
  macro location. That treats the symptom at the endpoints, leaves the interior of the
  `View::stable` interval raw, and over-refuses (F9; probed `m`, `m2`).
- There are three interval implementations with three coordinate conventions: raw `u32` in
  `View` (`ns_lookup.rs:4255`, `:5665`, `:6144`, and the body/default-argument exclusions at
  `:3353-3406`), expansion-mapped TU order in `WrittenRefPositions`, and TU order on raw
  extents in `in_signature_span`/`in_default_arg` (`namespace_declarator.rs:989-1031`).
  `View` already carries one earlier patch for this (`macro_elaborated_signature`,
  `ns_lookup.rs:4404`: "Expanded tokens can live outside the written-reference interval").

The transitive step repeats the pattern per entity kind (`check_sig_entity_stable`,
`namespace_declarator.rs:386-424`): typedef → `View::stable`; variable → its own scan; alias
template and class-template defaults → identity-only walk; class or enumeration → `Ok`
unconditionally (`:399-401`). Each arm is a separate obligation and one of them (class/enum)
is wrong for value contexts (F10).

Two facts make a small fix possible:

- **Ownership of rows is already recorded independently of extents.** `WrittenRef::enclosing`
  is "stored, not derived from ranges" (`spec/ast.md` §18.3), assigned by the parser's claim
  over the rows recorded while the declaration was parsed, with `holders(id)` for declarator
  groups (§18.3.1, `written_refs.rs:5074`). Probed: for `ALIAS(T2, T)`, `using T2 = TT;` and
  `using T2 = ID(T);` the macro-located `T` row has holder `T2`. The information the scan
  needs exists; the scan does not use it.
- **An expansion-mapped inclusive interval is a superset.** Tokens of one declaration are
  contiguous in the preprocessed stream, and the expansion point is non-decreasing along the
  stream. So every row of declaration `d` satisfies
  `x(full.lo) <= x(row.lo) <= x(full.hi)` (`x` = `expansion_loc`, TU order, both ends
  inclusive). The current code uses a half-open interval and requires `lo < hi`
  (`position.rs:100`), which is why one-expansion declarations had to be refused.

## 2. Options

### A. Fix the enumeration: superset collection plus a coverage tripwire (recommended now)

One primitive, used by `View::stable_uncached` and by both driver scans:

- `rows_covering(d)`: rows with `x(row.lo)` in the inclusive `[x(full.lo), x(full.hi)]`,
  united with rows whose holder chain (`holders`, then lexical parents) reaches `d`. Either
  source alone is meant to be complete; the union costs nothing and covers a bug in one.
- **Exclusion needs proof, inclusion does not.** A row is skipped as "in the body" or "in a
  default argument" only when its expansion point is *strictly* inside
  `(x(body.lo), x(body.hi))` (same for the default argument). A row on a boundary is checked.
  A row may also be dropped when its holder chain proves it belongs to a different
  namespace-member declaration (two declarations from one expansion).
- **Coverage tripwire.** The semantic walk collects the entity of every name-bearing leaf it
  passes (`Typedef`, `Record`, `Enum`, template names, `DeclRefExpr`, NNS components). After
  the scan, each must have been the entity of at least one *checked* row, else
  `SignatureUnstable`. This is what makes a future attribution or location bug a refusal
  instead of a certificate. It is set-level, so it is a second line, not the proof.
- The F7 endpoint refusals are deleted; they are subsumed.

Properties:
- Correctness: fail-closed for row loss by the superset argument; the tripwire catches
  violations of the argument's premises. It does **not** address value semantics (F10); that
  needs the content rule in section 3.
- Over-refusal: F9 goes away (`NOINL void ...`, macro return type, macro body, `DEF(K, 4)`
  all become checkable). Macro-written *names* are checked like any other row where the rule
  can be evaluated at the expansion point, refused otherwise. Typedef'd parameter types are
  unaffected.
- Cost: `WrittenRefPositions` already exists (one sort per session). `View` needs the same
  index keyed by expansion point instead of raw `lo` (`View` has `sm`, `ns_lookup.rs:125`).
- Size: about 200 to 300 lines of product code, mostly deletion and one shared function.

### B. Semantic check by re-elaboration

Apply the counterfactual for real, elaborate the edited program with the real sema, and
compare the definition's entity and canonical signature through a declaration map. This is the
approach of `docs/design/ns-rename-reelaboration.md`. Its argument transfers: nothing in the
chain has a list of dependency paths (aliases, variables, macros, instantiations, layouts) to
keep complete, so M1, F1, F7, F8 and F10 are all covered with no case-specific code.

What does not transfer:
- The rename design re-elaborates *the same token stream* with symbols swapped, so every raw
  location is shared and the map is anchored by token. A paste changes the stream. The
  machinery that fits is the edited re-run (`spec/driver.md` "Exact-path edited re-run",
  `exact_path::run_exact_path`), with its overlay, drift checks and text-extent map.
- It needs one concrete edited program. A session without placements stands for a set of
  programs ("pasted anywhere in an opening") and has none.
- Cost is one front-end run per counterfactual per unit (seconds on a large unit), against
  microseconds per query now. It is amortized over all queries of a session, but the view
  queries exist precisely to avoid it.

So B is the right **fallback and oracle**, not the replacement: a refused query is what the
tool sends to the exact path, and a certified query is what a differential test should
compare against it. As a product path for this query it is weeks, not days.

### C. Dependency closure recorded at sema time

Record, per declaration, what its type depended on. Two scopes:

- **C-lite (written lookups):** store the row-id range the parser already computes for the
  claim (`written_ref_mark` at the declaration's start, row count at its end). That is the
  exact row set of the declaration, with no locations at all. About 8 bytes per
  namespace-member declaration and a snapshot format bump. It would replace the interval in
  option A and make the union and the superset argument unnecessary. Small; a good follow-up.
- **C-full (everything):** also record instantiation-time lookups and what constant
  evaluation read (layouts, variable values, function bodies). This is the only variant that
  covers F10-class dependencies by construction without re-elaboration. It touches the
  evaluator's hot path and its memory accounting. Not justified for this query alone.

### Comparison

| | fail-closed by construction | over-refusal on real code | cost per query | size |
|---|---|---|---|---|
| head `c294cc02f` | no (interval loss; class content) | macro-prefixed definitions refuse | low | 0 |
| A | for name binding: yes, with tripwire. Values: only with the content rule | low; macro-written names may refuse | low | small |
| B | yes | none (exact) | one front-end run per session | large |
| C-lite | same as A, simpler argument | same as A | low | small + format bump |
| C-full | yes | low | low | very large |

## 3. Recommendation for #1374

Do not land the head: `b`/`c` (F8's real extent) and F10 are HIGH by the false-certificate
rule and both are reachable with ordinary code. Do not redesign either. One more bounded
round, with the review asked to attack the *premises* below instead of hunting instances.

### Implementer brief (r5)

1. **Shared collection.** Add `rows_covering` as in option A. Use it in
   `View::stable_uncached` (`ns_lookup.rs:4255-4259`), `check_sig_written_refs`
   (`namespace_declarator.rs:260`) and `check_sig_var_stable_inner` (`:541`). Inclusive
   expansion-mapped interval, united with holder-attributed rows (use `holders`, so a group's
   shared decl-specifier rows are included for every declarator of the group).
2. **Proved exclusion only.** Rewrite the body and default-argument skips
   (`ns_lookup.rs:3353-3406` as used by `stable_uncached`; `namespace_declarator.rs:989-1031`)
   to the strict-interior rule on expansion points. Delete the endpoint refusals
   (`position.rs:100-101` macro part; `namespace_declarator.rs:254-262`). Keep the
   `lo`-after-`hi` refusal.
3. **Macro-located rows.** Evaluate the existing row rule at the row's expansion point. Where
   a rule needs an editable file position and has none, refuse only when the row's name is in
   the view's ΔNames, or ΔNames is unknown. State in the spec which of the two each call site
   does.
4. **Coverage tripwire** as in option A, in both the driver walk and `View::stable`.
5. **Content rule (F10).** In `check_sig_expr`, every expression node's type and every type
   operand (`sizeof`, `alignof`, casts) is desugared to its canonical type; each class or
   enumeration in it must have its *definition* before the edit front and not be touched by
   the counterfactual, else `SignatureUnstable`. Identity-only use (a parameter of type `W`,
   `W*`, `Box<W>`) keeps the current rule. Thread the same rule through the variable arm
   (initializers).
6. **Index completeness.** `WrittenRefPositions::new` drops rows whose mapped position is not
   a file location (`position.rs:87-90`). Count them; a non-zero count makes every
   `rows_covering` answer `None` (refuse) unless each dropped row is proved outside by holder.
7. Spec: replace the F7 sentence in `spec/ast.md` with the superset lemma, the proved-exclusion
   rule, the tripwire and the content rule. No other scope change.

### Tests that must pin each finding

All as rows of one matrix test (indirection kind × how the name is written), each row with the
kiln verdict in all five forms and the clang 19/22 link verdict on the applied edit:

- **M1:** existing direct `T` case and its directive variant (refuse); control with an
  unrelated pasted name (certify).
- **F1:** existing alias-template and class-default ADL cases (refuse); add the variable
  template ADL case `f` (refuses today; pin it).
- **F7:** existing `DEF(K, V)`, `KDEF`, macro-defined declarator (refuse).
- **F8:** `ALIAS(T2, T)`, `TD(T, T2)`, `using T2 = TT;`, `using T2 = ID(T);`, and the same
  four through a post-front variable type and a function-type typedef parameter
  (`using F = void(ID(T));`), all refuse; plain alias control refuses; each with a benign
  paste (`using U = long;`) certifies.
- **F9:** `NOINL void P::N::f(T)`, `VOID P::N::f(T)`, macro body, `DEF(K, 4)`,
  `int y = DFLT + P::E` certify under a benign paste, and refuse under the rebinding paste.
- **F10:** `sizeof(P::W)`, `alignof(P::W)`, `sizeof(P::E)` with `enum E : T`,
  `(P::E)-1 < (P::E)0 ? 4 : 8`, and `constexpr int K = sizeof(W);` (cases `d`, `d2`, `d3`,
  `e`, `h`, `q`) refuse; the same with `W` defined before the front certify.
- **Groups:** `typedef T T2, T3;` with `T3` in the signature, and `constexpr T J = 0, K0 = 0;`
  with `sizeof(P::K0)` (cases `j`, `k`) keep refusing.
- **Tripwire:** a unit test that removes one row from the collection (test hook) and expects
  `SignatureUnstable`.

Plus one audit test over `tests/conformance/written_refs/`: for every namespace-member
declaration, interval rows and holder rows are the same set; a difference fails the test and
names the row.

### Done means

- Every row above has the stated verdict at compat 19 and 22, and every refuse row is shown
  wrong by clang on the applied edit.
- No `to_raw()` comparison between a row position and an extent remains on a path reachable
  from `View::stable` or the driver signature check.
- No refusal keyed on "endpoint is a macro location" remains.
- The F4 chain test stays linear (the memo is unchanged).
- The spec states the lemma and its two premises (stream contiguity, monotone expansion
  points), so the next review attacks premises.

### Follow-up packages (not in #1374)

- C-lite row ranges, then delete the interval and the union.
- A differential harness: a generator over the matrix dimensions, with the edited re-run (or
  clang) as oracle and the property "certified implies same entity". Implemented in
  `crates/kiln_driver/tests/requal_diff.rs` (WP-4744).
- The same collection for `View`'s other two raw scans (section 4, F12).

## 4. What fails open next

- **F10 (probed, HIGH, no macro): identity is checked where content matters.** A class or
  enumeration after the front passes `check_sig_entity_stable` unconditionally
  (`namespace_declarator.rs:399-401`), and `sizeof`/`alignof`/casts pass `check_sig_expr`
  (`:1453-1463`). `struct W { T m; };` after the paste point with
  `void P::N::f(int (&a)[sizeof(P::W)])` certifies in all five forms; the applied edit
  defines `f(int(&)[8])` and fails to link. Same for `alignof`, `enum E : T` under `sizeof`
  or a cast, and through a post-front `constexpr int K = sizeof(W);`. A member typedef
  (`P::W::type`) and an enumerator value are refused correctly, so the hole is exactly the
  value-of-a-type path.
- **F11 (probed, HIGH): F8 is wider than filed.** Any macro-written name in a post-front
  alias or typedef, object-like macros included (`#define TT T`). A coarse rule keyed on
  "function-like macro declared the alias" would leave it open.
- **F12 (predicted, not probed): the other raw scans in `View`.** `ns_lookup.rs:5638-5666` and
  `:6144` use the same raw interval, and `in_function_body`/`in_default_arg`
  (`:3353-3406`) compare raw values, so a macro-located signature row can also be
  *misclassified as body* when `body.hi` is a macro location (raw order then spans every
  earlier macro location). These sit on the overload-set paths (`:5787`, `:6727`, `:6957`),
  so a post-front overload written `void f(ID(T));` is likely judged stable. This predates the
  PR; the usual outcome is a compile error in the edited program, not a silent rebind.
- **F13 (predicted regression of the fix): declarator groups.** In `typedef T T2, T3;` the
  `T` row is held by `T2` only (probed). A holder-only collection would certify `T3`. Use
  `holders`, keep the interval in the union, pin cases `j` and `k`.
- **F14 (predicted, LOW, over-refusal): macro-written names in the declarator's own
  signature refuse under any counterfactual** (`void P::N::f(ID(T) x)`, probed `g`, refuses
  even where the paste is unrelated). Step 3 of the brief decides it; without the ΔNames test
  this is the next F9.
- **Standing risk: the expression whitelist.** `check_sig_expr` certifies by node kind.
  Every admitted kind is an obligation about what its value can depend on; F10 is the first
  counterexample. Before admitting any further kind (calls, member access, construction),
  extend and pass the differential harness in `crates/kiln_driver/tests/requal_diff.rs`
  (WP-4744).
