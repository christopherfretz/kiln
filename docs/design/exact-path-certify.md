# WP-3994 exact path: design review after four review rounds

Status: design note; nothing lands from it. Basis: PR #1076 at `3b44657aa` plus the round-4 probes;
spec/ast.md §4.3.2-§4.3.3, spec/driver.md "Exact-path edited re-run", `kiln_ast::exact_map`,
`kiln_ast::exact_map_equiv`, `kiln_driver::exact_path`, `kiln_pp::lookups`. Read, not built: every
cost figure below that is not quoted from the PR's benchmark table is an estimate, and two
completeness expectations (§2.3) are predictions to be measured in stage 1.

## 0. Verdict

**Repoint, with one structural change. Do not finish the PR with targeted H1/H2 patches.**

- The parts are reusable: edit validation, shift arithmetic, positional candidate matching, the
  owner/role matching of implicit declarations, the deny-by-default comparator, the configuration
  check. About four fifths of the code stays.
- The control structure is the defect. `DeclMap::build` is a pipeline of proposers. Equivalence is
  consulted *while proposing*, against a `forward` map that is still growing and is later mutated by
  evictions, and only for moved declarations. Nothing ever checks the finished map. Each review
  round found a pair that no pass had been told to distrust (rounds 1-3: moved; round 4: kept; L1:
  pairs accepted before an eviction). A patch for H1 adds one more pass with the same property.
- The sound shape is **propose, then certify**: any number of heuristic proposers produce a
  candidate relation; one checker certifies every pair against the *final* relation; a pair that
  fails is removed and the certification repeats until a full sweep removes nothing. Soundness then
  rests on the checker alone (one file, exhaustive matches), not on which pass handled which
  declaration. This is option (a) of the question list.
- Input drift (H2) is a separate, smaller repoint: compare what the two runs *observed* (the header
  lookup log that `kiln_pp` already records, misses included), not the intersection of loaded files.

Options (b) and (c) are rejected as the basis and kept as follow-ups; reasons in §2.4.

## 1. The invariant

Two relations, both partial injections from P declarations to P′ declarations:

- **R, the correspondence** (internal). Every declaration the checker can anchor and certify.
- **forward** (the client's map) = R restricted to the declarations the contract allows to be
  mapped. A declaration that the contract lists unmapped for a naming reason (`MacroExpansion`,
  `ExtentChangedByEdit` of a scope whose header is intact) may still be in R, so that declarations
  *referring* to it can be certified. Until stage 3, R = forward.

**Invariant I. For every pair (d, d′) in R:**

- **I-anchor.** (d, d′) is a candidate, and candidates are defined without semantics:
  - kept: same file instance (same position in the inclusion sequence), d′'s extent is d's extent
    shifted through the replacements, same kind and name, and the bytes of the two extents are
    equal; within one file instance R preserves source order;
  - moved (named by the client): d′'s extent is the pasted range, same kind and name; interiors by
    rigid shift inside a mapped moved block;
  - implicit: unique role under an owner pair that is in R; the translation unit; unique builtins.
  Each P declaration has **at most one** candidate. Two candidates for one side is `Ambiguous`.
- **I-owner.** owner(d′) = R(owner(d)), except for the client's explicitly moved declarations.
- **I-sig.** Sig(d) and Sig(d′) (§3) are structurally equal, where every entity reference e in
  Sig(d) faces a reference e′ in Sig(d′) such that some redeclaration of e is in R with an image in
  e′'s redeclaration group, or e and e′ are instantiations/specialization members whose template and
  canonical arguments correspond recursively. Anything the comparator has no rule for is unequal.
- **I-entity.** At redeclaration-group level R is a partial injection both ways: the mapped
  redeclarations of one P entity land in one P′ entity, and one P′ entity receives from one P entity.

**R is the greatest relation inside the candidate set that satisfies I.**

### 1.1 Proof sketch

1. *Candidates are functional.* I-anchor uses positions, bytes, kinds, names and roles only, so the
   candidate set C is fixed before any semantic check and each d has at most one d′. Refinement can
   therefore only delete pairs; no pair is ever replaced by another.
2. *The local check is monotone.* I-owner and I-sig read R only positively ("this pair is in R");
   absence denies. So F(R) = { p in R : I-owner and I-sig hold for p under R } is monotone, the
   greatest fixed point below C exists, is unique, and is reached by deleting failing pairs in any
   order. Determinism does not depend on iteration order.
3. *I-entity is stratified.* It is not monotone (deleting a pair can repair a group), so it runs
   only on a local fixed point: every pair of every violating group is deleted (poisoned), then the
   local fixed point is recomputed. Local-fixpoint-then-poison is a deterministic procedure and R
   only shrinks, so it terminates.
4. *The last sweep is the certificate.* A sweep recomputes every check with a fresh memo. The
   procedure ends with a sweep and an entity pass that delete nothing, so every surviving pair has
   been checked against exactly the relation that is returned. L1 cannot occur: there is no accepted
   proof that predates an eviction.
5. *No wrong pair survives.* Call (d, d′) wrong if d′ is not at d's place, or declares something
   whose signature differs from d's under the correspondence. A wrong place contradicts I-anchor. A
   differing signature has a finite witness: a path of references from (d, d′) ending at a
   constructor mismatch, an anchor mismatch or an uncorresponded entity. Every step of the path is a
   pair in R (otherwise the local check at the previous step fails), and the last step fails its own
   local check. Both contradict the fixed point. Cycles (`struct A { B* b; }; struct B { A* a; };`
   moved together) are accepted because the fixed point is greatest: they have no finite witness.
6. *What the proof assumes.* (i) The comparator's rules are right and its matches are exhaustive
   (the trusted base; compiler-enforced `match` without wildcard arms over `DeclKind`, `TypeView`,
   `ExprKind`, `ArgView`, `Nns`). (ii) The shift arithmetic is right; the byte-equality and
   order-preservation clauses make an error there a visible refusal, not a wrong pair. (iii) P′ is
   P plus the edit (§4). (iv) Sig covers what "the same declaration" means (§3).

### 1.2 Algorithm and cost

```
C  := proposers (today's passes 0, 1A, 1B, 1C, 2, without their equivalence calls)
R  := C
loop:
  loop: sweep R in P DeclId order with a fresh memo; delete each failing pair at once
        until a sweep deletes nothing
  poison I-entity violations; if none: break
forward := R minus contract-unmapped classes;  unmapped gets a reason for every other P declaration
```

- A sweep in declaration order with immediate deletion handles every backward reference in the same
  sweep (C++ declares before use). Forward references (redeclaration groups, complete-class
  contexts) cost one more sweep. Expected: 2 sweeps (work + certificate), 3 with poisoning.
- Per sweep: one comparator call per pair; types memoized in a dense `Vec<u32>` indexed by P type
  id (canonical types are interned per `Ast`, so each distinct type is compared once per sweep).
  Linear in declarations + distinct type nodes + signature expression nodes.
- Candidate generation: sort both extent tables by (file instance, start, end) and merge. This
  removes the per-key clones of today's index and the O(decls x moves) scan (M1): moved blocks are a
  sorted interval list, looked up by binary search.
- Estimates against the PR's own table (P′ parse + map, wall): `<vector> <string> <map>` 34,422
  declarations, 230 ms; `<bits/stdc++.h>` 153,310 declarations, 1,104 ms. A sweep is expected at
  0.2-0.5 us per declaration, so 2-3 sweeps are 20-50 ms at 34k and 100-250 ms at 153k
  declarations: at most about a fifth of the run, usually less than a tenth. Memory: R and its
  inverse as dense `u32` vectors (1.2 MB at 153k), type memo 4 bytes per P type, no dependency
  graph. The public `BTreeMap` views are built once at the end.
- If a measured TU needs many sweeps, the fallback is one optimistic sweep that records
  pair-to-entity dependency edges and a reverse-edge cascade (linear worst case, about 4-8 edges
  per declaration). Not needed for soundness; do not build it first.

## 2. Why this shape and not the others

### 2.1 H1 under the invariant
`struct T{}; namespace N { struct T{}; void g(T); void g(::T); } namespace M{}`, move `N::T` to
`M`. Candidates: both `g`s by position, `N::T` to `M::T` by the paste. Sweep: the first `g` has
parameter type `N::T`, whose image is `M::T`; its candidate has `::T`. I-sig fails, the pair is
deleted, reason `SignatureChanged`. The second `g` certifies. I-entity then holds. The
single-function variant is the same deletion.

### 2.2 Text is not meaning, and the sweep covers that too
A kept declaration's bytes are unchanged but its tokens' meaning can change without any name
rebinding: `char a[__LINE__]` after lines shift, `__COUNTER__`, a `#define` carried inside moved
text, `sizeof` of an edited type in an array bound, a `decltype` whose overload resolution now
picks another function, a typedef two steps away. All of these change a canonical type or a
signature expression, so I-sig deletes the pair. No rule about *why* meaning changed is needed.

### 2.3 Completeness risk (to be measured, not assumed)
Certifying every pair makes unmapped referents contagious: a declaration whose signature mentions
an uncorresponded entity is unmapped. Two predictions from reading the rules, unverified:
- a namespace whose header comes from a macro is `MacroExpansion`, hence libstdc++'s
  `std::__cxx11` and everything in it (`basic_string`) would be out of R, and every user
  declaration with `std::string` in its signature would become unmapped;
- a class with an interior edit is `ExtentChangedByEdit`, and its users would follow.
The PR's table already shows 42% unmapped on the libstdc++-heavy file. Stage 1 must report the
mapped fraction and a reason histogram before and after; stage 3 (R wider than forward) is the
remedy and is part of the package, not an optional extra.

### 2.4 Options (b) and (c)
- **(b) check only declarations that write a changed name.** Rejected as a soundness basis. It
  needs a completeness proof of "names whose binding can change" over every lookup form, plus the
  non-name channels of §2.2. The view's own design work recorded that "a signature that writes no
  changed name is stable without the type test" is unsound, with a counterexample. The exact path
  exists because those proofs are hard; it must not depend on them. It also buys little: the full
  sweep is a small fraction of a run that already re-parses the unit. Admissible later only as an
  optimization whose skipped set is asserted equal to the full sweep in CI.
- **(c) compare per-written-reference resolutions.** Rejected as the identity mechanism: declared
  types are not all written (`auto`, deduced returns, implicit members, typedef chains,
  instantiations), and reference counts in a standard-library unit are an order of magnitude above
  declaration counts. It is the right tool for *definitions* (§3, tier 3) and is proposed as a
  separate opt-in report, after checking that the written-reference records cover the PR's base.

## 3. What "equivalent" covers

Principle: **d maps to d′ iff d′ sits at d's place and could be a redeclaration of d's entity as
carried through R.** The client asks "which P declaration is this P′ lookup result"; that is a
question about entity identity and declared interface. What an edit did to a *definition* is the
subject of the client's own queries, not part of identity.

- **Tier 1, required (identity).** Everything redeclarations must agree on: kind; name; owner;
  declared type after deduction (parameter and return types, cv/ref qualifiers, exception
  specification as part of the type, variadic); `static`/`explicit`/`constexpr`/`consteval`/
  `inline`/storage and linkage bits; template head (parameter kinds, packs, NTTP types,
  type-constraints, requires-clause); trailing requires-clause; primary template and canonical
  arguments of explicit and partial specializations; alias and typedef targets; namespace-alias
  target; using-declaration target set (as a bijection through R) and qualifier; using-directive
  nominee; enum fixed underlying type and scopedness; friend target; deduction-guide signature;
  `abi_tag`. Dependent signature expressions compare structurally with entity references through
  R. A type deduced in one program and undeduced in the other is unequal.
- **Tier 2, included because it is structural and cheap.** The base-specifier list of a class
  definition (type through R, access, `virtual`), `final`. Reason: it decides the class's member
  lookup and conversions, involves no expression semantics, and costs one list walk. A changed
  base list gives `SignatureChanged`.
- **Tier 3, out, with the documented reason "definition content is not identity".** Function
  bodies; variable and member initializers; enumerator values; default function and template
  arguments; the operand of a non-dependent `noexcept`/`explicit` beyond its value; contract
  assertions; attributes that do not alter type or mangled identity. Their *effects* on other
  declarations are still caught where they reach a signature (an enumerator in an array bound, a
  default template argument in a written `X<>`, a deduced return type). The follow-up for clients
  that need it is the per-reference change report of §2.4 (c).

L4 as filed (bases, initializers, bodies ignored) is therefore split: bases become tier 2;
initializers and bodies stay out by rule, stated in the spec next to the mapping rules.

## 4. Input drift

### 4.1 Principle
Both runs really happen, so nothing needs to be *replayed*: it is enough to compare what each run
**observed**, and to take every digest from the bytes the run actually read (never from a second
read of the disk). A lookup's result is a function of its key, the search list and the file
system; `kiln_pp::lookups::LookupLog` already records each distinct key with its result, **misses
included**, for `#include`, `#include_next`, `#import`, `__has_include[_next]`, `#embed`,
`__has_embed`, absolute names and module probes. It exists for precompiled-prefix validation and
is switched on by `FrontEndOptions::record_lookups`.

### 4.2 The check (P′ is refused with `InputDrift` unless all hold)
- **D1 lookups.** `LookupLog(P) == LookupLog(P′)` as sets of (key, result), including the dropped
  directory list. Include shadowing changes a result's directory; a `__has_include` or
  `__has_embed` flip changes `Missing` to found or back; a new probe adds a key. All three r4
  probes fail D1.
- **D2 loaded files, symmetric.** The sets of loaded source files are equal by resolved path and
  identity. An unedited file has identical bytes; an edited file is exactly P + edit. A file loaded
  in only one run is drift. (Today only the intersection is compared.)
- **D3 consulted resources, symmetric.** Same set, same size and digest (`#embed`, `__has_embed`).
- **D4 module files.** Same set; digest of the bytes the loader read, recorded by the loader at
  load time in both runs. Today's check re-reads the path afterwards, which is a window.
- **D5 clock.** P′ gets P's `__DATE__`/`__TIME__` instant from `ExactPathConfig`; if either run
  expanded `__TIMESTAMP__` of an edited file, refuse.
- **D6 the edit itself.** Removed or inserted text that contains a preprocessing directive is
  refused (`InvalidMove`). First version: an edit that changes the lookup set is thereby refused
  too. Lifting this (edits that add an `#include`) is a follow-up that needs per-directive origins.
- **Pre-flight (optimization only).** `LookupLog::check` of P's log against P′'s overlay file
  system before parsing gives a refusal in milliseconds. It cannot see P′'s new lookups, so it
  never replaces D1.

Defence in depth: with §1 in place, drift that changes a signature can no longer produce a wrong
*pair* (`f(int)` to `f(long)` fails I-sig). Drift remains a contract breach of "P′ is P plus the
edit", which is why it is still an error and not an unmapped reason.

### 4.3 Hooks and cost
- `kiln_pp::resolver::HeaderSearch::record_lookups` and `kiln_pp::lookups::LookupLog`: no change
  expected beyond exposing set equality with a first-difference report for the error detail.
- `kiln_pp::modules` (`loaded_bmi_files`): record `(path, size, digest)` at load.
- `kiln_pp::expand` (date/time builtins): a "was expanded" flag and an injected instant.
- `kiln_driver::exact_path`: `ExactPathConfig::from_front_end` captures the log, the loaded-file
  set and the instant; `check_input_drift` becomes D1-D5; `kiln_source` is untouched.
- Cost: recording is one hash insert per distinct lookup (thousands per unit); comparison is linear
  in the log; D2 is the existing byte comparison over one more set. Expected below 1% of a run.

## 5. Contract impact

Needs the client's agreement:

1. **Condition 1 becomes "candidate, then certified".** A kept declaration, in an unedited header
   too, is mapped only if its signature also corresponds. The brief's text ("mapped by identity:
   same file, same extent, same kind and name") describes the candidate. Effect: fewer mappings,
   never different ones.
2. **Two new unmapped reasons** in the closed enum: `SignatureChanged` (the declaration is at its
   place but no longer declares the corresponding thing; for a refactoring client this is a
   finding, not a gap) and `ReferentUnmapped` (its signature depends on an entity with no
   correspondence). If declined, they fold into `NoCounterpart` and `OwnerUnmapped`, losing that
   distinction.
3. **Statement of what "mapped" certifies** (§3): place, entity and declared interface, plus
   bases; not definition content. This is stronger than the brief's test criterion (kind, name,
   owner path) but it is a boundary the client should confirm.
4. **P must be run with the lookup log on**; otherwise a new `ExactPathError::LookupLogDisabled`,
   parallel to `DeclExtentsDisabled`.
5. **New refusals:** an edit whose removed or inserted text contains a directive; an edit that
   changes the set of header lookups; a file loaded in only one run.
6. **Mapped fraction will move** (down after stage 1, up after stage 3). Report the measured
   numbers to the client with each stage.

Unchanged: totality (every P declaration mapped or unmapped with a reason); the annotated lookup
helper and its result types; determinism (strengthened: the result is a unique fixed point); parallel
safety and reclamation (no global state is added; all tables are per run); PCH refusal;
configuration equivalence. Wall time rises by the sweep cost of §1.2. Optional later offer, client's
call: report certified macro-made declarations as mapped instead of `MacroExpansion`.

## 6. Staged plan

Stages 1 and 2 touch different crates and can run in parallel after stage 0. Each is one review.

**Stage 0: the hole-finder (tests only).** An independent oracle and a generator, so that review
stops being the only detector.
- Oracle: for each mapped pair, print P's signature with every entity rendered as its image's
  qualified name and extent, print P′'s signature natively, compare strings. It shares no code with
  the comparator (it uses the type printer).
- Generator: small units built from overload sets, same-named types in nested and sibling
  namespaces, aliases, using-declarations and directives; every single-declaration move at both
  extreme placements. The r4 probes join as expected failures.
- Attack list: does the oracle flag H1 on the current head; does it stay quiet on the PR's
  existing passing tests; hand-swap two pairs in a built map and confirm oracle and
  `verify_invariants` both object.

**Stage 1: certify every pair (`kiln_ast`).** §1 with R = forward; reasons of §5.2; candidate
merge and interval lookup (M1); `verify_invariants` checks I in full and runs in every test.
- Attack list:
  - H1, both variants; the reverse move (`::T` into `N`, a kept `g(T)` in `N` rebinds);
  - rebinding through a using-directive, a using-declaration, a namespace alias, an inline
    namespace;
  - transitive change with no changed name written: `using U = T; void h(U);`
  - return type, NTTP type, constrained parameter (concept rebinds), trailing requires-clause;
  - variable type, enum underlying type, `char a[sizeof(T)]`, `char a[__LINE__]` below a move;
  - `decltype(f(0))` in a kept signature when the move changes the overload chosen;
  - explicit and partial specializations whose arguments rebind; deduction guides; friends;
  - a using-declaration whose target set gains or loses an overload;
  - implicit copy constructor whose parameter constness changes with a member's type;
  - two P entities merging into one P′ entity, and one P entity splitting in two;
  - `void f(); void f();` with the first deleted, and with the two swapped by the edit;
  - a header included twice; a declaration evicted by collision after a dependent was accepted;
  - mutually referring classes moved together (must map) and a mutual rebinding (must not);
  - a signature naming a macro-made or edited type (`ReferentUnmapped`, never mapped);
  - nesting deeper than the comparator's depth cap (unmapped, never mapped);
  - body-only, initializer-only and default-argument-only changes stay mapped (tier 3 is a rule);
  - sweep order reversed under a test hook gives the identical map; K moves scale linearly;
  - mapped fraction and reason histogram on the four benchmark units, before and after.

**Stage 2: drift (`kiln_driver`, `kiln_pp`).** §4.
- Attack list:
  - the four r4 probes and hit-to-miss; shadowing through `#include_next`; a new file beside the
    includer for a quoted include; a forced include (`-include`) shadowed;
  - a hard link or symlink giving the same inode under another name;
  - a file P only probed that disappears; a module file appearing in a prebuilt path; a module
    file swapped between the check and the load;
  - `#embed` with `limit`/`offset`; `__has_embed` of an empty versus a non-empty resource;
  - an overlay that removes an unedited file, or adds a directory entry that defeats a miss cache;
  - case-insensitive name collisions; a changed response file or environment variable;
  - `__DATE__`, `__TIME__`, `__TIMESTAMP__`;
  - an edit that adds an `#include`, and a moved declaration with a directive inside (both refused);
  - P run without the lookup log (error, not a silent pass).

**Stage 3: R wider than forward, tier 2 (`kiln_ast`).** Restores completeness without widening the
client's map.
- Macro-made declarations in kept text: candidate by (file instance, shifted expansion site,
  ordinal among that site's declarations in creation order, kind, name), equal counts on both
  sides, then the same sweep. Externally still `MacroExpansion`.
- A class or other braced scope with an interior edit: candidate by its intact header and shifted
  closing brace. Externally still `ExtentChangedByEdit`.
- Base lists and `final` enter Sig.
- Attack list:
  - `#define D(T) void f(T); void f(T*)` invoked twice on one line; nested expansions;
  - an expansion whose content depends on a macro the moved text redefines; a count mismatch;
  - a macro-made namespace reopened later; an edit inside a class's base clause (must deny);
  - an edited member of a class template; a base that rebinds (`SignatureChanged`);
  - `std::string` in a kept and in a moved signature now maps;
  - forward never contains a contract-unmapped declaration;
  - the stage 0 oracle over R, not only over forward.

**Follow-up rows (not this package):** the per-reference definition change report (§2.4 c); edits
that add or remove inclusion directives; the reverse-edge cascade if sweeps exceed three on a real
unit; a skip of the unedited prefix guarded by a CI differential; offering certified macro-made
declarations as mapped.
