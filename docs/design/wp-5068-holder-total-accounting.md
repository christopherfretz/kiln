# WP-5068 design review: holder-total read accounting for class members

Head reviewed: `fc922c02f945` (round 3). All line numbers below are on that head.
Every probe was run in two worlds (`W` taken over `sizeof(int)` and over `sizeof(long)`), with
`-fclang-compat=22` and `=19`; kiln and clang 19 agree on every value. A throwaway prototype of the
model was built to measure it (section 6); it was never run against the unit tests or the differential
verifier and is not a patch to apply.

## 1. Verdict

1. **Continue WP-5068 as round 4, on a different model.** Round 3 cannot land: besides F8, F10 and F11,
   the probes found 30 more reader keys that the downstream refactoring tooling would certify while
   their value flips (section 4). Fixing the reported shapes again would repeat rounds 1 to 3.
2. **The root cause is one missing invariant, holder totality** (section 2): a read made under an open
   holder may end as *nothing*. Charges are raised where a result is *computed* or at *listed reader
   sites*, not where a result is *consumed*. The order-dependent finding of the namespace-scope
   declaration-extent package (a generic lambda body that charges only when it is the unit's first read
   of a part) is the same invariant; this head has its own instance (probe `d1`/`o2`: the same key reads
   complete or charged depending on whether it was first substituted inside its class's instantiation).
3. **The model is five consumer-side rules at five choke points** (section 3): key conservation (K),
   lookup totality (L), member bit at the lookup (M), pattern bit at key open (P), base readers at the
   completion link (B), plus an order-independence rule (O) for every holder kind and a mechanical read
   audit (A). On the prototype, K+L+M+P close every probe except the base-reader family, which B closes.
4. **F9 as filed is a dump misreading, but the rule it attacks is unsound.** `alias:IO<SN<long>>` and
   `alias:SX2<long>::rd<char>` are rejected by a consumer on round 3: the `DefaultArg` key does record a
   delegation to `base-clause:SN<long>`; the dump prints `delegation=` only for failed keys. The
   kind-based exemption is still wrong where a key of such a kind runs a deduction (probe `f9e`, the
   libstdc++ `__and_` shape: 64 keys in `<bits/stdc++.h>`). Delete `row_owner_delegates`.
5. **F11 lands in round 4**, not as its own row: it is fixed at the same two key-close sites as F10.
6. **Cost, measured on libstdc++ `<bits/stdc++.h>` (C++20):** consumer-certified keys 7051 -> 6754
   (-297, -4.2 %); 184 of them are on four `std::__unicode::_Utf_iterator` specializations, 64 are the
   `__and_` shape. The earlier over-charge guard holds: `chrono::duration` member aliases 42 -> 42
   certified, `basic_string::_If_sv` 16 -> 14 (the two are `_If_sv<_Utf_iterator<...>>`). Without
   member-precise typedef bits (part of rule M) the same model costs -721: that part is not optional.
7. **WP-5074: repoint.** Do not enumerate base-choice readers. Charge at the one completion link
   (rule B), exempt only the member-lookup route (rule L charges exactly there), and drop its alias rule
   (`note_alias_read_under_extent`), which rule K subsumes for every key kind. The upper bound of rule B
   (no exemption) costs 0 certified keys in libstdc++ at C++20 and C++17.

## 2. Root cause

### 2.1 What the account promises and where it stops

The extent model made entity and member extents *total* holders for one event class, constant
evaluation ("every node kind is listed as transparent or charges"). For every other read class the
holder is not total: each read is attached at an enumerated site, and a path that is not on the list
ends as nothing, which reads as complete. Four read classes behave this way on this head.

| # | Read class | Where it is attached today | What falls through |
|---|---|---|---|
| a | Reliance on another key (a child key committed or reused while a holder is open) | Only when the holder is a key (a delegation or an attempt edge). Under an extent: `key_scope_delegate` returns when no recording key owns the frame (`written_keys.rs:12157`), `record_delegation_on_holder` is false for an extent (`:6204`), X4 charges only a scope that closes *without* a key (`close_attempt_key_with_omission`, `:2226`) | Every committed child of an extent: F10, F11, and 20 more probe keys (default argument, NTTP type, concept-id, constrained partial, failed-attempt partial, function signature, variable declared type) |
| b | A class's base-specifier choice | Member lookup, only when the name is found or the lookup is qualified (`lookup.rs:1668`); skipped by kind (`row_owner_delegates`, `:5546`); decided on the `BaseClause` key's own account only (`base_choice_missed`, `:5678`) | F8 (failed unqualified lookup); the kind rule through a deduction (`f9e`); a base chosen through an incomplete alias delegation (`g1`); every non-lookup reader of the base set (conversions, traits at a key, ADL, inherited conversion functions) |
| c | A member's own bit | Per reader kind: an Alias key at open (`link_member_alias_class`, `:5371`), a sibling named while a member extent is innermost (`note_sibling_named`, `:5477`), the class-wide bit at the completion link, which excuses a class that is being defined (`link_completion`, `:3792`) | A key first substituted while its class is being defined (`d1` SD2) |
| d | A pattern's definition-time reads | The class member pattern bit is read by class instantiation and by Alias keys only | `PartialMatch`, `DefaultArg`, `Satisfaction` keys of member templates (`f9c` N2::Pa); the triviality proof of a keyless delegation; namespace-scope templates have no bit (`f9d` G3) |

Each review round removed one row of one list (found lookups in r2, lookup forms in r3) and the next
round took the neighbouring row. The lists cannot be completed by review: `Decls::bases` alone has 165
read sites in 71 files.

### 2.2 The invariant

> **Holder totality (conservation of reads).** Every read made while a holder H is open ends as exactly
> one of: (1) a row or an edge that a consumer follows from H; (2) a charge on H; (3) a listed
> exemption with a proof that the read cannot change H's result. *Nothing* is not an outcome.
>
> An extent publishes one bit and no edges. So every edge-shaped read under an extent (a child key, a
> delegation, an attempt) must be resolved into that bit before the extent ends.

The existing text states the intent ("a key thus relies on other work only through a delegation it
records, an entity whose every evaluation was held by a key of that entity, or a proved part") but the
middle clause has no mechanism: nothing links a reader of the entity to "a key of that entity".
D2 has the same shape ("the class's own key holds that charge") and the same hole for readers.

### 2.3 Order dependence is the same invariant

A charge raised only where a result is *computed* is seen by whoever is the holder at that moment. A
later consumer of the memoized result reads nothing. That is rule 2.2 violated on the consumer side,
and it is what the namespace-scope package found for a generic lambda body.

This head, same mechanism (probes `d1` and `o2`, identical class):

- `using a = SD2<long>::rd<char>; using b = GetMine<SD2<long>>;` commits `alias:GetMine<SD2<long>>`
  during the instantiation of `SD2<long>` (the completion link excuses a class being defined): account
  0, certified, in both worlds.
- `using b = GetMine<SD2<long>>;` first: the same key has account 1.

Control (probe `o1`): for class-member readers of an exception specification, a member typedef and a
cached alias key, an earlier namespace-scope read of the same part changes nothing on this head, on
round 3 or on the prototype. So the order hole is not general here; it is confined to the sites that
charge at computation. Rule O (section 3.6) states the requirement for every holder kind.

### 2.4 Two measurement defects that hid this

- The dump prints `unaccounted=` (the key's own account) and `delegation=` only for failed keys. A
  reader cannot see from the dump whether a consumer would certify a key. F9 as filed is that error,
  and so is the opposite one: every fail-open in section 4 has `unaccounted=0` *and* no incomplete edge.
- The census ratchets own-account `complete=`. Rules that move a charge from an edge to the own account
  change it without changing any verdict, and a missing edge does not show at all.

Round 4 starts by printing and counting the consumer verdict (step 0 of the plan).

## 3. The model

Terms. *Certified(K)*: K's own account is 0, every delegation of K is certified (a missing target key
only when `is_delegation_trivial`), and every key attempted at place `Subst(K)` is certified. This is
what a consumer computes; `delegation_complete` (`:7942`) is its sema-side form. *Bit(E)*: E is in
`extent_miss` (or the transient `member_miss`).

### 3.1 Rule K: key conservation (closes F10, F11)

When a key C is relied on (its scope closes, or a committed key is reused, or a cache answers for it)
and the innermost holder is

- a key P: P records the edge (as today). New: the verifier asserts it (C is in P's delegation set or
  attempt edges, or Certified(C)).
- an extent E: E is charged unless Certified(C). A child that is not yet committed when it is relied on
  (a cycle, a cached expansion whose key commits later) is kept as a pending edge on E and resolved
  when E ends; unresolved means charged.
- one exemption: the `BaseClause` key of the class whose own extent E is (D2). Rule B accounts for it.

One choke point pair: `close_attempt_key_with_omission` and `close_deduction_key`, plus the
"no recording owner" exit of `key_scope_delegate`/`key_scope_delegate_to`. It applies to every key kind
and every extent kind (class, member, pattern member, function and variable specialization
declarations), so the shapes outside classes (`v1`, `b6c` RA) close with it.

Why "by construction": the three exits (edge, charge, certified) are decided in one function for
every child, whatever its kind and whoever opened it. A new key kind or a new substitution site cannot
skip it without skipping the key scope itself.

### 3.2 Rule L: lookup totality (closes F8, the kind rule, `g1`)

Every class-scope search step that leaves a class's own scope for its bases reads that class's
base-specifier choice: found or not, qualified or not, unqualified class-scope step included.

- `lookup_in_class_with` notes `st.through` unconditionally. Dependent bases skipped at definition are
  not entered, so they are not noted: no charge for two-phase lookups that never looked.
- A choice is missed iff the class's `BaseClause` key is not Certified (transitive, `g1`), or with no
  key the pattern's base-clause is impure (as today).
- "Delegated" is decided by a recorded edge, never by kind: the charge is skipped only when the scope
  that owns the row already holds the delegation to that class's `BaseClause` key. Otherwise charge.
- With rule K the separate marking of the member extents around the lookup (`floor..top`) is no longer
  needed for soundness: an incomplete child key charges its extent when it closes.

### 3.3 Rule M: member bit at the lookup, and member-precise typedef bits (closes `d1`; removes the class-wide over-charge)

- A class member lookup that finds a member whose own bit is set charges the innermost holder, at the
  lookup, whatever the state of the class (complete, being defined). Same queue as rule L.
- `note_sibling_named` (the instantiated-declaration route, `find_instantiated_decl`) loses its guard
  "only while a member extent is the innermost extent": it charges the innermost holder always.
- In return, a member typedef, alias or alias template of an implicit instantiation whose member extent
  missed sets *its own* bit and no longer the class's. These are exactly the kinds whose bit is already
  carried in `extent_miss`. A typedef name has no effect on layout, conversions or class-property
  traits; it is read by name lookup (rule M), by the instantiated-declaration route (rule M) and by
  enumeration (reflection `members_of`, a module image export). Enumerating readers read
  "class bit or any member bit"; keep a per-class flag for that.
- Every other member kind (field, function, static data member, nested class, enumerator, special
  member, conversion function) keeps charging the class bit: class-level facts read them without a
  lookup.

This is what makes rule K affordable: without it a class with one member that relies on an incomplete
key charges every completion reader of the class (measured: -721 instead of -297 certified keys).
It also removes an over-charge round 3 has (`clean2`: `GetGood`, `GetK`, `GetF` over a class with one
missed typedef are charged on round 3 and complete on the prototype).

### 3.4 Rule P: pattern bit at key open (closes `f9c`; 16 libstdc++ keys)

A key that substitutes a pattern reads that pattern's definition-time bit when it opens:
`link_member_alias_class` generalized from Alias keys to every kind, called from
`key_scope_open_with_region` and `key_scope_open_deduction`. The triviality proof of a keyless
delegation (`is_delegation_trivial`) holds only if the pattern's bit is clear. A template declared at
namespace scope has no bit on this head; that is the namespace-scope declaration-extent package's part
(`f9d` G3 stays open here and is handed over as a test).

### 3.5 Rule B: base readers at the completion link (WP-5074)

A class whose only miss is its own `BaseClause` key stays out of `extent_miss` (D2, unchanged). But
the completion link (`link_completion`) answers "missed" for a class whose base choice is missed
(rule L's definition), for every caller except the ones that only prepare a member lookup (a
nested-name-specifier, a member access): rule L charges those exactly. The exemption list is short,
each entry is followed by `lookup_in_class_with`, and a wrong omission from it is an over-charge, not
a fail-open. This polarity is the opposite of the pending proposal (list the readers that charge):
conversions, `__is_base_of`/`__is_convertible` at a key, ADL through an associated base's friend and
inherited conversion functions are all open today and none is on that list (`c3`, `c3n`, `i1`).

### 3.6 Rule O: order independence, for every holder kind

> The account of a holder is a function of what the holder consumed, never of what the unit had
> already computed. A memoized result carries its answer (a bit, or a key with an account); every
> consumer reads that answer where it takes the result, whether or not this consumption computed it.

| Holder kind | Results it consumes | Order-independent when |
|---|---|---|
| Key scope (all kinds) | child keys; alias and satisfaction caches; class completion; parts | a reused committed key and a cache hit take the same edge as a first substitution (K); a class being defined is not excused (M) |
| Class extent (declaration, completion) | member extents, child keys, base clause | K; B for its base choice |
| Member extent (instantiated) | child keys, sibling members, pattern bit | K; M without the "innermost" guard |
| Pattern member extent | definition-time lookups and child keys | K; L; its bit is read by every key over the pattern (P) |
| Function / variable specialization declaration extent | signature keys, declared type, constraints | K |
| On-demand part (X2: exception specification, default argument, default member initializer, body) | the part's memoized answer | the part's bit is read on a memo hit at every holder kind, not only when the part is first computed |
| Deduced-default attempt | as a key scope | as a key scope |
| Namespace-scope declaration extent, lambda body (other package) | parts, keys, classes | same rule: a non-dependent body read of an already computed part reads the part's bit |

Test form: an *order twin* for each row. The same reader once as the unit's first consumer of the
result and once after an unrelated earlier consumer; the accounts must be identical.

### 3.7 Rule A: the read audit (how unlisted paths are found without a reviewer)

Under `KILN_VERIFY_WRITTEN_REFS`, extend the existing debug-only `trait_read_audit` (which logs
`Ast::definition` during a trait evaluation) to every holder: log each class whose base list is read
through `Decls::bases` while a holder is open, and when the holder closes require, for each logged
class whose base choice is missed, that the holder noted a base-choice read or is charged. The same
for member bits at `find_instantiated_decl`. Run over the conformance tests and `<bits/stdc++.h>`.
Release builds are closed by rules K, L, M, P, B; the audit finds what those rules' choke points do
not see (direct field reads, completion-time derived facts).

### 3.8 Completeness argument

A member's value is produced by its declaration's substitution. It can depend on a missed read only
through something that substitution consumes. Exhaustively:

| Path | Covered by |
|---|---|
| 1. A constant evaluation in the member's own declaration | existing (extent totality for evaluations) |
| 2. A key substituted or reused in the declaration: alias, default argument, NTTP type, partial match (accepted or failed), satisfaction, deduction, variable initializer, constexpr body | K |
| 3. A keyless delegation judged trivial | P (triviality needs a clean pattern bit) |
| 4. A name found in the class's own scope: the found member's declaration | M |
| 5. A name found in, or not found through, a base: the base choice of each class entered | L |
| 6. A name found through a using-declaration: the using-declaration is a member (4), its own lookup is (5) | M, L (`h1`) |
| 7. An injected-class-name or a qualified name through an indirect base | L (`h1` SH1) |
| 8. The pattern's non-dependent reads (definition time), class template or member template | pattern member extents + P |
| 9. The enclosing class's own facts (nested member of a member template, member of a nested class) | the enclosing member's extent, read by M / P (`k1`, `d1` SD3, SD5) |
| 10. Another class's completion: layout, triviality, class-property traits | completion link (existing X3), reading class bits that K now sets |
| 11. Another class's base set without a lookup: derived-to-base conversion, `__is_base_of`, `__is_convertible`, ADL associated classes and base friends, inherited conversion functions, deduction against a base, structured bindings | B at the completion link; A for a path that reads bases with no completion request |
| 12. A function or variable specialization used in the declaration: its declaration extent, its parts | existing X2/X3, with K applied inside those extents (`b6c`, `v1`) |
| 13. A result computed earlier in the unit (any memo) | O |
| 14. A result imported from a PCH or a module image | bits carried in `extent_miss`; a key the image left out reads as not certified |

Known limits (state them in the spec):

- A key's account can grow after commit (`mark_subst_diverged`, a key an import drops). An extent that
  resolved the child as certified keeps its bit clear. Resolving at extent end narrows it; closing it
  needs a reverse map from a key to the entities that relied on it. Follow-up.
- Path 11 with no completion request is closed by the audit, not by construction.
- Namespace-scope template definition-time reads (`f9d`): other package.
- A child relied on while it is still open (recursion through the extent's own key) is charged. That
  is fail-closed and included in the measured numbers.

## 4. Probe results

Cell format: `account/verdict` in the `int` world, then the `long` world. `c1` means a consumer would
certify the key, `c0` that it would reject it (own account, delegations and `Subst` attempt edges,
recursively). Every value in the table flips between the worlds unless the row says clean. "r4" is
the prototype of K+L+M+P; "+B" adds the upper bound of rule B.

### 4.1 The round-3 findings

| Finding | Key | round 3 | r4 | Note |
|---|---|---|---|---|
| F8 | `alias:TQ<int>::rd<char>`, `alias:GetMq<TQ<int>>`, `alias:N1::rd<char>` | `0/c1 1/c0` | `1/c0 1/c0` | open only in the world where the lookup fails |
| F9 | `alias:IO<SN<long>>`, `alias:SX2<long>::rd<char>` | `0/c0 0/c0` | `0/c0 0/c0` | rejected through `default:IsOne -> base-clause:SN`; not a fail-open |
| F9 | `default:IsOne<SN<long>>#1` | `0/c0 0/c0` | `1/c0 1/c0` | own account moves, verdict does not |
| F9, real form (`f9e`) | `base-clause:And<SN<long>>`, `alias:AV<SN<long>>`, `alias:SA<long>::rd<char>` | `0/c1 0/c1` | `1/c0 1/c0` | `struct And : decltype(and_fn<B>(0))`, `and_fn` SFINAE on `B::value`: no edge |
| F10 | `alias:SU11<long>::rd<char>`, `alias:SU9<long>::rd<char>`, `alias:GetMine<SU9<long>>` | `0/c1 0/c1` | `1/c0 1/c0` | |
| F11 | `alias:NC::rd<char>`, `alias:GetMine<NC>` | `0/c1 0/c1` | `1/c0 1/c0` | |

### 4.2 New shapes, open on round 3

| Probe | Shape | Keys certified while flipping (round 3) | r4 | +B |
|---|---|---|---|---|
| `b2`, `b2b` | member typedef through a default template argument key (value, and identity only) | `SB2<long>::rd<char>`, `GetMine<SB2<long>>`, same for SB2b | closed | |
| `b3` | member typedef through an NTTP-type key | `SB3<long>::rd<char>`, `GetMine<SB3<long>>` | closed | |
| `b4`, `b4b` | concept-id; constrained partial specialization | `SB4...`, `SB4b...` (4 keys) | closed | |
| `b5` | partial specialization whose match reads the miss | `SB5<long>::rd<char>`, `GetMine<SB5<long>>` (long world) | closed | |
| `b6c` | alias key in a function template's signature, in a member and at namespace scope | `SB6c<long>::rd<char>`, `GetMine<SB6c<long>>`, `alias:RA<long>` | closed | |
| `fq` | qualified lookup *found* through a missed base inside a partial match / a concept (long world) | `SFq<long>::rd<char>`, `GetMine<SFq<long>>`, `SFr<long>::rd<char>` | closed | |
| `g1` | base chosen through an alias key that is itself incomplete | `GetQ<SQ<long>>`, `SG1<long>::rd<char>` | closed | |
| `h1` | `using SN<T>::v;` then `Pick<v == 1, ...>` | `SH3<long>::rd<char>` | closed | |
| `d1` | `GetMine<SD2>` inside SD2's own member | `SD2<long>::rd<char>`, `GetMine<SD2<long>>` | closed (M) | |
| `e1` | F11 inside a class template (definition-time `TA<long>`) | `SE1<int>::rd<char>`, `GetMine<SE1<int>>`, `SE2<int>::rd<char>` | closed | |
| `k1` | nested member of a member template reading `TA<T>` | `NM<long>::In<int>::rd<char>` | closed | |
| `l1` | static member function return type, field type, member class base clause | `LA`, `LB`, `LC` over `SL1<long>` | closed | |
| `m1` | default argument of a member alias template; member of a partial and of an explicit specialization | `SM1<long>::rd<char, ...>`, `SM2<long *>::rd<char>`, `SM3<int>::rd<char>` | closed | |
| `v1` | variable template declared type; function signature with a default-argument key, with a concept-id (outside classes) | `VA<long>`, `VB<long>`, `VC<long>` | closed | |
| `f9c` | partial specialization of a member template of a non-template class, unqualified `v` bound at definition through a missed base | `partial:N2::Pa<char, void>` | closed (P) | |
| `c3` | derived-to-base pointer conversion in overload resolution, inside a member | `SC3a<long>::rd<char>` | open | closed |
| `c3n` | the same, `__is_base_of`, `__is_convertible` through an inherited conversion function, at a namespace-scope key | `NA`, `NB`, `NE2` over `SN<long>` | open | closed |
| `i1` | ADL through an associated base's friend; inherited conversion function in an implicit conversion | `SI1<long>::rd<char>`, `IA<SN<long>>`, `IC<SN<long>>` | open | closed |
| `f9d` | default argument of a namespace-scope template with a non-dependent `SN<long>::v` | `alias:G3<char>`, `default:In3<char>#1` | open | open (other package) |

Charged correctly on round 3 already: `b6`, `b6b`, `b7`, `c3` b/c/d (traits and `sizeof` inside a
member), `c3n` ND, `h1` SH1 (injected-class-name through an indirect base) and SH2
(`using typename`), `d1` SD1/SD3/SD4/SD5/SD6, `k1` rd2/rd3, `l1` LD, `f9b` VO/FO.

### 4.3 Clean twins and order twins

| Probe | Key | round 3 | r4 | +B |
|---|---|---|---|---|
| `clean1` | `CL1<long>::rd`, `rd2`, `rd3`, `GetGood<CL1<long>>` (class with one alias-missed typedef) | `0/c1` | `0/c1` | `0/c1` |
| `clean1` | `GetOwn<SN<long>>` (own-scope member of a class with a missed base choice) | `0/c1` | `0/c1` | `1/c0`: the lookup exemption of rule B is needed |
| `clean2` | `GetGood`, `GetK`, `GetF` over `CL2<long>` (one directly missed typedef, unrelated members read) | `1/c0` over-charge | `0/c1` | `0/c1` |
| `o1` | 7 reader shapes, with and without an earlier read of the same part | identical | identical | |
| `d1` vs `o2` | `alias:GetMine<SD2<long>>` first substituted inside / outside the class | `0/c1` vs `1/c0` | `1/c0` vs `1/c0` | |

Requested attack shapes, mapped: failed lookup through a base after instantiation = F8 (unqualified)
and `fq` in the `int` world (qualified, charged); using-declarations = `h1`; injected-class-names =
`h1` SH1; friend lookup and ADL from a member = `i1`; nested members of member templates = `k1`.

## 5. Round-4 plan

Order matters: each step has its own tests and leaves the tree no more open than before.

**Step 0. Make the verdict visible** (`crates/kiln_ast/src/written_refs_subst.rs`).
- Dump: add `cert=0|1` to the key header (`:2202`) and print every linked delegation, not only those
  of failed keys (`dump_attempt_lines`, `:2298`).
- Census: add `certified=` per kind next to `complete=`; ratchet on it. Refresh the baselines.
- Tests assert `cert`, not `unaccounted`, for "must not be certified"; clean twins assert both.

**Step 1. Delete the kind rule** (`written_keys.rs`).
- Remove `row_owner_delegates` (`:5546`), the `delegated` field of `BaseChoiceRead` (`:614`) and its
  early return in `apply_base_choice_read` (`:5630`).
- Replace by an edge test: skip the own charge only when the recording scope's `delegation_set`
  already contains `(BaseClause, template, args, 0)` of that class. No walk to a deduction's caller.

**Step 2. Lookup totality.**
- `lookup.rs:1668`: call `note_base_choice_reads` unconditionally.
- `base_choice_missed` (`:5678`): own account 0 and any delegation not `delegation_complete` is
  missed. Do not memoize a "missed" answer that came from a not-yet-committed target.

**Step 3. Key conservation.**
- `close_attempt_key_with_omission` (`:2226`) and `close_deduction_key` (`:3867`): after the scope is
  recycled, if a key resulted (committed now or reused), the innermost holder is an extent, the scope
  was not a shadow replay and the key is not the `BaseClause` key of the extent's own class: charge
  the extent unless `delegation_complete`. Keep the existing X4 branch for keyless scopes.
- `key_scope_delegate` (`:12157`) and `key_scope_delegate_to` (`:12173`): on the "no recording owner"
  exit, if the innermost holder is an extent, push the delegation on a new `Extent::pending` list
  (`struct Extent`, `:582`).
- `end_extent` (`:4902`) and `end_member_extent_as` (`:5971`): before the pop, resolve `pending`; any
  delegation not complete sets `missed`.
- Memoize certification per committed key (a bit set, cleared by `mark_subst_diverged`).
- Verifier: at key commit, every child key closed under it is in its delegation set or attempt edges,
  or is certified.

**Step 4. Member bit at the lookup, member-precise typedef bits.**
- `lookup_in_class_with` (`lookup.rs:1654`): after a hit, if a found declaration's first declaration
  is in `member_miss` or `extent_miss`, queue a charge for the innermost holder (the base-choice queue,
  renamed; no member-extent range).
- `note_sibling_named` (`:5477`): drop the "member extent is innermost" guard.
- `end_inst_member_extent` (`:5438`): for a `TypeAlias`, `Typedef` or `TypeAliasTemplate` member, record
  the member bit and do not pass the miss to the class extent; set the class's "a member missed" flag.
- Enumerating readers (reflection member enumeration in the evaluator, image export of the class)
  read class bit or flag.
- `link_member_alias_class` keeps its declared-class branch.

**Step 5. Pattern bit at key open.**
- Move the body of `link_member_alias_class` into a helper taking the pattern declaration; call it
  from `key_scope_open_with_region` (`:1855`, record mode, every kind but `BaseClause`) and
  `key_scope_open_deduction` (`:1989`).
- `is_delegation_trivial` callers in sema: a pattern whose bit is set is not trivial.

**Delete:** `row_owner_delegates`; `BaseChoiceRead::delegated`; the `hit.is_some() || qualified`
condition; the `floor..top` member-extent marking in `apply_base_choice_read` once step 3 is in (keep
`reachable_extents` only if another caller needs it); the "known gap" paragraph of
`link_member_alias_class`'s comment.

**Not in round 4:** rule B (WP-5074, repointed); rule A (own row, after B); the reverse map for
post-commit growth (own row); namespace-scope template bits (`f9d`, other package).

**Tests** (conformance directory of the written-reference keys; each flip test in both worlds, each
with the listed clean twin that must stay certified):

| Test | Flip twin | Clean twin |
|---|---|---|
| failed unqualified lookup through a chosen base (F8: member alias template, helper alias, non-template class) | value flips, not certified in either world | same with a pure base |
| deduction run by a base-clause key (`f9e`) | `base-clause:And`, `AV`, `SA::rd` not certified | `And` over a class with a pure base |
| default argument / partial / concept reading through a chosen base (F9, `f9b`) | not certified (through the edge) | pure base: certified |
| alias key under a member extent, three forms (F10) | not certified | the alias is complete (`BoxT<T>`): certified |
| the same in a non-template class (F11) and at definition time in a class template (`e1`) | not certified | complete alias |
| default argument key, NTTP type key, concept-id, constrained partial, failed-attempt partial under a member extent (`b2` to `b5`) | not certified | each with a complete child key |
| alias key in a function signature; variable template declared type; signature default-argument key; signature concept-id (`b6c`, `v1`) | not certified | complete child |
| base chosen through an incomplete alias (`g1`) | not certified | complete alias |
| using-declaration then value read (`h1`) | not certified | pure base |
| key first substituted inside its class (`d1`) and outside (`o2`) | identical accounts, not certified | |
| nested member of member template; static member function return type; field type; member class base clause (`k1`, `l1`) | not certified | complete alias |
| member alias template default argument; member of a partial and of an explicit specialization (`m1`) | not certified | complete alias |
| member partial specialization with a definition-time unqualified name through a chosen base (`f9c`) | not certified | pure base |
| class with one missed typedef, unrelated members read (`clean1`, `clean2`) | | `rd`, `rd2`, `rd3`, `GetGood`, `GetK`, `GetF` certified |
| order twins for each holder kind of section 3.6 that exists on this branch | identical accounts with and without an earlier consumer | |
| libstdc++ guard (census): `chrono::duration` member aliases; `basic_string::_If_sv` over non-`_Utf_iterator` arguments | | certified count unchanged |

## 6. Cost and census expectations

Measured with the prototype on `#include <bits/stdc++.h>`, `-std=c++20`. "Own" is the census's
`complete=`; "certified" is the consumer verdict (step 0).

| Kind | Keys | Own, round 3 | Own, r4 | Certified, round 3 | Certified, r4 |
|---|---|---|---|---|---|
| alias | 1988 | 1881 | 1800 (-81) | 1758 | 1736 (-22) |
| base-clause | 1471 | 1406 | 1325 (-81) | 1347 | 1293 (-54) |
| default | 638 | 595 | 595 | 593 | 593 |
| deduce | 318 | 318 | 318 | 309 | 294 (-15) |
| partial | 1558 | 1557 | 1550 (-7) | 1373 | 1339 (-34) |
| sat | 2375 | 1914 | 1784 (-130) | 1222 | 1110 (-112) |
| var-init | 454 -> 382 | 454 | 382 (72 withheld) | 442 | 382 (-60) |
| constexpr-body | 7 | 7 | 7 | 7 | 7 |
| total certified | | | | 7051 | 6754 (-297) |

Each rule alone, on round 3 (certified keys lost):

| Rule | Lost | Where |
|---|---|---|
| L, unconditional notes (F8) | 0 | |
| M alone (member bit at lookup, typedef bits member-precise) | 0 | |
| Step 1, kind rule deleted | 64 | `base-clause:std::__and_` 38, `alias:std::_Require` 13, constructor deductions 13: the `f9e` shape |
| P | 16 | `sat` 14, `partial` 2 |
| K with M | 138 and 72 variable-initializer keys withheld | 134 of 138 and 50 of 72 name one of four `std::__unicode::_Utf_iterator` specializations |
| K without M | 498 and 128 withheld | every completion reader of a class with one member that relies on an incomplete key, for example `is_convertible_v<__normal_iterator<...>&, __normal_iterator<...>>` |
| B, upper bound, on top of r4 | 0 more | |

Reading of the K numbers (inferred from the key names, not checked key by key): `_Utf_iterator` has
constrained members; its instantiation relies on `Satisfaction` keys that are incomplete on round 3
already (1222 of 2375 are certified), so every class-level reader of those four classes
(`is_constructible_v`, `convertible_to`, iterator traits) is not provable. These are the fail-opens
the rule exists for, not over-charges. The lever to win them back is the `Satisfaction` account
itself (354 silent, 325 missed on round 3), not this package.

LLVM `lib/Support`: not measured (no LLVM tree is configured in the review environment and the
package did not refresh that baseline). Proxy: the same header set at `-std=c++17`, the dialect of
that suite, has no concepts: 2525 certified keys -> 2502 (-23: `base-clause` 15, `alias` 3, `deduce` 3,
`partial` 2, all the `__and_` shape), rule B adds 0. Expect the same order for `lib/Support`: tens of
keys, in `__and_`/`_Require` chains over `is_convertible` with class operands. Measure before landing.

Run time and memory were not measured. Expected: rule L adds one queue push per class-scope search
that leaves a candidate class's own scope; rule M two hash probes per found declaration while keys are
on; rule K one certification query per child key closed under an extent (memoized per key) and one
small vector per extent that receives a keyless delegation. The key-close path is hot: run the
performance harness on the constexpr and libstdc++ rows before landing.

Limits of these numbers: the prototype was not run under the verifier or the unit tests; the verdict
column does not include attempt edges at rows outside keys or `PLACE_INCOMPLETE`, so the round-3
certified counts are an upper bound.

## 7. spec/ast.md §18.14.11 text changes

1. **Add, before the extent rules, the invariant** (section 2.2 above, both paragraphs) and rule O
   (section 3.6, first paragraph and the table).

2. **Replace** "A scope that closes without a key after it recorded a charge charges its parent. A key
   thus relies on other work only through a delegation it records, an entity whose every evaluation was
   held by a key of that entity, or a proved part; ..." **with:**
   "A scope that closes without a key after it recorded a charge charges its parent. A scope that
   commits or reuses a key under an extent charges that extent unless the key is certified: its account
   is zero and every delegation and attempt edge it records is certified in turn (rule K). A keyed
   substitution relied on with no recording key owner is a pending edge of the innermost extent,
   resolved when the extent ends. The one exemption is the `BaseClause` key of the extent's own class.
   A key thus relies on other work only through an edge it records, an entity whose bit it reads, or a
   proved part; an extent only through its bit; ..."

3. **Replace** "When the search finds the name in a base, or a qualified search or member access finds
   nothing (...), each class it went through whose choice is missed charges the innermost open holder
   (H1 ...) and every open member extent the lookup sits in, up to an on-demand frame (X2) or a
   `lend_oven` boundary" **with:**
   "Whatever the search finds, and whatever its form (an unqualified name's class-scope step that finds
   nothing included: a choice that brought the name in would hide the outer declaration), each class it
   went through whose choice is missed charges the innermost open holder (H1). The member extents
   around a key are charged by rule K when that key closes."

4. **Replace** "A class's choice is missed when its committed `BaseClause` key has an unaccounted
   miss, or ..." **with** "A class's choice is missed when its committed `BaseClause` key is not
   certified (its own account, or a delegation it records, for example the alias that names the base),
   or ...".

5. **Replace** the sentence "A key of a kind that accounts for dependent values (...) that finds the
   name already delegates its row to the `BaseClause` keys of the naming class's base set (WP-4986),
   and is not charged again, nor through a deduction it runs, nor are the member extents around it:
   ..." **with:**
   "A key that already records the delegation to that class's `BaseClause` key is not charged again.
   This is decided by the recorded edge, never by the key's kind: a key that runs a deduction whose
   rows carry no such edge is charged."

6. **Replace** "Each member an instantiation declares is also a member extent: the substitution of the
   class's arguments into it, its pattern being in `extent_miss`, and a sibling member it names (through
   the instantiation's lookup of an instantiated declaration) whose own extent missed charge it." **with:**
   "... charge it. A member's own bit is read wherever the member is reached: a class member lookup
   that finds it and the lookup of an instantiated declaration charge the innermost holder, whatever
   the state of the class (rule M)."

7. **Replace** "The class's extent takes every member's miss as before." **with:**
   "The class's extent takes the miss of every member except a member typedef, alias or alias
   template of an implicit instantiation: such a member is read only by name (rule M) or by
   enumeration, so its miss sets its own bit and the class's member flag, which a reader that
   enumerates members reads together with the class's bit."

8. **Replace** "An implicit instantiation's class-wide bit is not linked: a member alias template that
   reads none of the missed members stays complete (...). Not covered (known gaps): ..." **with:**
   "Every key reads the definition-time bit of the pattern it substitutes when it opens (rule P), as
   an alias key does; a keyless delegation is trivial only if that bit is clear. Not covered: a
   template declared at namespace scope has no bit yet."

9. **Replace** the D2 sentence "so a reader of `KeyedBase<int>` whose `BaseClause` key is charged is
   still complete (D2: the class's own key holds that charge)" **with** (when rule B lands; until then
   list it under known gaps):
   "The class's own `BaseClause` key holds that charge and the class stays out of `extent_miss` (D2).
   A reader of the class's completion reads the base choice with it and is charged when the choice is
   missed, except a completion requested only to look a member up, which rule L charges exactly."

10. **Add to the known limits:** post-commit account growth of a child an extent resolved as certified;
    base readers with no completion request (found by the read audit); a child relied on while still
    open is charged.

11. **Dump and census paragraph:** document `cert=`, the unconditional `delegation=` lines and the
    census `certified=` column; the ratchet is on `certified`.

