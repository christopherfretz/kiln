# WP-4032 stage 0: elaborated-type-specifiers and preprocessor state in the namespace view

Design review of PR #1084 after three failing review rounds. Basis: PR head `daeef6f93` and the round-3 probes;
spec/ast.md §4.3.1; `crates/kiln_ast/src/ns_lookup.rs`. Clause names are the working draft's. Nothing lands from
this note.

## 0. Verdict
- **Round 4 is a reshape, not a fourth patch.** The rule in `names_tag_from` proves "the tag lands where P had it"
  one route at a time, at one point (the destination's first opening), from evidence found by source-location
  interval. Each of those three choices has leaked.
- **Shape: (a), made exact by an induction over translation order, plus two supporting lemmas.** One invariant (§1),
  one find-or-declare rule for moved text (§2), its dual for kept text (§3), evidence recorded where sema decides
  (§4), and a same-tokens rule for the preprocessor (§5).
- **Preprocessor state: (ii), kiln checks.** (i) is rejected by the client. (iii) is too coarse to serve even as a
  floor (§5.4). (ii) costs one small index and a scan of the moved text.
- **Two findings beyond the round-3 list**, both run at the PR head (§3, §4):
  1. The kept side is unguarded. Four probes give wrong answers at both placements (KD1-KD4).
  2. A macro invocation anywhere in a moved declaration, a function body included, makes every lookup in the
     destination of a name that is a tag anywhere in the unit refuse (MB1). An `assert` in a moved body is enough.
     The generator cannot see this cost; real code will.

## 1. The invariant
**Tag-set invariant.** For every name `n` a query reads, at every placement, the namespace-scope classes and
enumerations named `n` in P′ are exactly the view's model: P's, minus the removed ones, plus the added ones, each in
the namespace the model says.

A query that reads a name for which the invariant is not proved refuses. This is one view-level predicate,
`tag_name_stable(n)`, consulted at the entry of a lookup of `n` and by `row_rule` for a row naming `n`. It replaces
the per-(added declaration, destination) test in `carried_left`.

A namespace-scope tag comes into existence in exactly four ways:
1. A declaration of its own (`struct S;`, a class-specifier, an opaque-enum-declaration). These are table entries.
   The client lists them; the view models them (`add`, `remove`, conflict test).
2. An elaborated-type-specifier that is not itself a declaration: lookup finds a type, or it declares the tag in the
   nearest enclosing namespace or block ([basic.lookup.elab], [dcl.type.elab], [basic.scope.pdecl]/7). **This is the
   only way whose outcome depends on what is visible at the point.** §2 covers the moved ones, §3 the kept ones.
3. A friend declaration. Hidden until redeclared; the existing friend rules own it (attack item 9).
4. Text the parser never saw at the declaration's location (macro expansion, inclusion). §5 reduces it to 1-3.

*Proof sketch.* Read P′ in translation order. Assume the invariant fails for `n` and take the first token at which
P′'s tags named `n` differ from the model. Declarations of kind 1 are modelled, so the token is an elaborated use,
in moved text or in kept text. Before it, P′ agrees with the model, so the set its lookup can find is bounded above
by the model's end-of-unit set for the scopes it searches (more text only adds declarations; using-directives only
add namespaces). §2 and §3 give, for each use, conditions under which every outcome that bound allows leaves the tag
set equal to the model. So there is no first deviation. ∎

The induction is what the per-route rule lacked: the upper bound is read from the model the view already has
(`scope_entities`, `sole_on_chain`: placement-free), not from positions.

## 2. Moved text: find-or-declare (rule L-tag)
For an elaborated use `u` of name `n` owned by an added declaration `d` (§4), destination `t`, whose target scope
would be a namespace (not inside a function or lambda body). `E` is the entity `u` named in P; there always is one.
"Type" means class, enumeration, typedef, alias, class or alias template, or a using-declaration naming one; a
non-type is ignored by this lookup. One of two arms must hold.

- **F (finds something at every placement).** Some type named `n` has a declaration `r` such that:
  - `r` survives: it is not in `remove`, **and no declaration that carries it is in `remove`** (`tag_carriers(r)`
    known and none removed), and it is ordinary (not a friend, not block `extern`);
  - `r` precedes every admissible placement: before `max(first opening of t, floor)`;
  - `r`'s namespace is `t`, encloses `t`, or lies in the inline namespace set of one of those, through real
    namespaces the view does not re-home. No using-directive or using-declaration route.

  Then lookup at every placement is non-empty, so nothing is declared. Lookup is monotone: an inner or added
  declaration can change *which* type is found, never make it empty. Any type suffices for the tag set; stage 0
  may restrict the witness to `E`.
- **D (declares, or finds its own).** All of:
  - the model places `E` in `t`: every declaration of `E` is added to `t`, alone or with its carrier;
  - **upper bound:** `E` is the only type named `n` in the model on `t`'s whole chain: `t`, each enclosing
    namespace, their inline sets, and the complete using-directive closure of each, at the end of the unit. This is
    `sole_on_chain` restricted to types;
  - no class enclosing `u` inside the moved text has a base class (a base could supply `n`).

  Then at every placement `u` finds nothing and declares `t::n`, or finds an earlier pasted declaration of the same
  `t::n`. Either way P′ has exactly the model's `t::n`.
- Otherwise `n` is unstable: `-layout:elaborated-tag`. A new namespace as destination has no known first opening: F
  cannot hold there in stage 0 (as today); D can.

**E1 uses the same predicate.** The signature question ("does `u` name the same entity at every placement") is:
upper bound, and (F with witness `E`, or D). `row_rule`'s `frozen` test has H1's flaw by reading: it tests the first
declaration against the edit front and never asks whether that declaration's carrier is removed. One function, two
callers.

| hole | closed by |
|---|---|
| r1 existing destinations | both arms are per destination, real or new |
| r2 directive routes ignore position | F admits no directive route; D counts every directive as live |
| r2 hidden friend first | F needs an ordinary `r` |
| r2 macro-spelled tags, H2 included text | §4 evidence and §5 rule PP1 |
| H1 carrier of the early declaration moves away | F's "no carrier removed" |
| H3 outer same-name tag appears before a later opening | D's upper bound (`::Fresh` is on the chain) |

## 3. Kept text: the dual (rule L-kept), a live hole
Kept elaborated uses are re-read against a changed world. Run at the PR head, kiln as P′ oracle, KD1 and KD3
confirmed with clang 19. The view answers; P′ differs:

| probe | unit; move | view | P′ |
|---|---|---|---|
| KD1 | `struct Plain; namespace T{} namespace N{ void h(struct Plain*); }`; `::Plain` to `T` | `N::Plain`: nothing | `N::Plain` exists |
| KD2 | `void g(struct Plain*); namespace W{} namespace N{ void h(struct Plain*); }`; `g` to `W` | same | same |
| KD3 | `namespace T{} namespace S{ struct Plain; } namespace T{ namespace N{ void h(struct Plain*); } }`; `S::Plain` to `T` | `T::N::Plain` exists | early paste: it does not |
| KD4 | `namespace T{ struct Plain; void h(struct Plain*); } namespace W{}`; `T::Plain` to `W` | `T::Plain`: nothing | `T::Plain` exists |

Rule, for a kept use `u` of `n` in namespace `s` with a namespace target scope:
- **`u` found a type in P.** Stable when a declaration that made it visible at `u` survives (F's test for `r`, with
  "precedes `u`"), and so does any using-directive on its route. Lookup stays non-empty. Otherwise (the type is
  moved away or leaves with a carrier) `n` is unstable.
- **`u` declared the tag in P.** Unstable when the view adds a type named `n` to a namespace `u`'s lookup searches
  (`s`'s chain, inline sets, directive closure) and `u` is at or after the edit front. Before the front nothing
  changes (R0).
- Cost: one pass over the kept uses named `n` per queried name, cached per view; none for a name the view does not
  change.

Also for stage 0: `tag_apart` answers when one declaration of a tag leaves with a removed carrier while another
stays. The entity is then reported with a declaration P′ does not have (round-3 P1d). Refuse whenever a carried
declaration leaves; modelling the shorter list is a later widening.

## 4. Evidence: record the decision, do not rediscover it
Today the uses are rediscovered from written-reference rows inside the extent's raw location interval, with a side
set of keyword-free spellings and a macro index for what the interval cannot see: three approximations of one fact
sema has. MB1 is the price: a macro invocation in the extent means "any tag of this name in the unit", so with
`#define CHECK(x) ...; struct Other {}; namespace S { void f() { CHECK(1); } }`, `f` moved to `T`, the lookup
`T::Other` refuses.

**Elaborated-use table** (transient, like the current evidence; not in the PCH or module formats). One row at the
single point where sema decides find-or-declare for an unqualified elaborated-type-specifier that is not a
declaration, definition or friend: `{ site, name, outcome: Found(entity) | Declared(entity), target: Namespace |
Block }`.
- `site` is the name token's file location, or for a token made by a macro the file location of the outermost
  invocation. Ownership by a moved extent is `site` inside the extent's file range, which is exact once PP1 holds
  (§5). `Block` rows are dropped: they never reach a namespace.
- Indexed by name (for §3 and the per-name predicate) and by site (for §2 and for the names an added declaration can
  disturb: its own, its carried ones, and its owned uses').
- Complete by construction: no dependence on reference roles, spelling proofs or macro spans. The plain-name side
  set and the "macro-touched extent means any tag" fallback go away. An AST without the table (carried from an
  image) keeps today's coarse fallback.

## 5. Preprocessor state (M1, H2): rule L-pp, choice (ii)
The paste is text. The view may reason from P's tokens only if the pasted text preprocesses to the same tokens at
every placement, and the kept text is not disturbed.

### 5.1 Rule
For each added declaration with extent `X`, original position `o`, destination `t`:
- **PP1, plain run.** `X` starts and ends at file locations of one file instance. `X` contains no preprocessing
  directive (so no inclusion, no conditional, no `#define`). Every top-level macro invocation that overlaps `X` lies
  wholly inside it. Else `NotPlainText`.
- **PP2, same state.** Let `N(X)` be: the raw identifiers of `X`; for every macro expanded under `X` at any depth,
  its name and the identifiers of its replacement list; the identifiers among the resulting tokens (this covers `##`
  results). For each name in `N(X)`, its macro state (undefined, or a definition compared by parameter list and
  replacement list, [cpp.replace]/2) at every placement point of `t` at or after the floor equals its state at `o`.
  Else `MacroStateDiffers(name)`. States are compared, not event counts: an identical redefinition is harmless.
- **PP3, position builtins.** `__COUNTER__` expanded under `X`: refuse (it also shifts kept text). `__LINE__`,
  `__FILE__` and the like expanded outside a function body: refuse. Inside a body they yield a literal of the same
  kind and no lookup reads it.
- Order is translation order (the include stack), not raw location order: a header entered between two main-file
  points has higher locations than both.

### 5.2 Proof sketch
*Kept text.* `X` holds no directive and (PP3) no counter, so deleting or pasting it changes no macro definition,
guard, `#pragma once` or conditional outcome. Kept tokens are P's, up to the values of `__LINE__`, which are values;
the stability tables already refuse values in signatures. *Pasted text.* By induction on expansion steps, every
identifier the preprocessor examines while reading `X` is in `N(X)`: a raw token, a replacement-list token of a
macro already expanded, or a paste result that is then either expanded (its name is recorded) or output. Equal state
on `N(X)` gives equal steps, so equal tokens. PP1 keeps the neighbours out: `X` ends its own declaration. H2 is PP1.
Pragma state (`pack`, visibility, diagnostics) is not checked: it changes no lookup.

### 5.3 What it needs, and cost
- A macro event index on the finished unit, beside the macro-invocation index: per name, its definitions and their
  ends (`#undef`, redefinition, `push_macro`/`pop_macro`) in translation order. The preprocessing record has this
  when it is on. Recommendation: keep a minimal log whenever the extent and written-reference tables are on, so no
  new client option is needed.
- Per view: one raw scan of each moved extent (`N(X)` cached per declaration), then per name a binary search of its
  events against the destination's openings. Linear in the moved text.

### 5.4 Refusal cost, and why not (iii)
Crude text scan of the 214 LLVM 19.1.7 main files of the earlier tally (lib/Support, lib/IR): 40 have a
`#define`/`#undef` after their first code line, 31 an `#include` there (the `.def` idiom). In those 40, 614 of 7,556
declaration-sized chunks (8%) write a name whose state changes somewhere in the file, in 17 files; most are
`DEBUG_TYPE` and the `HANDLE_*` families. That is roughly 1.5% of all chunks if the other files are of similar size, before counting names reached through
macro bodies (`LLVM_DEBUG` reads `DEBUG_TYPE`), against a stage target of 2.4% total. (iii) is therefore not a
usable floor. (ii) refuses only when the state at a placement inside an opening of `t` really differs: with a floor
in the main file that should be a small fraction of (iii)'s figure; it is not measured, so report it with the stage numbers. **Without a floor (ii) refuses a lot,
correctly:** a body that uses `assert` cannot be pasted into an opening that precedes `<cassert>`. The floor becomes
more valuable, not less.

### 5.5 Contract changes to ask the client for
1. New closed refusal reasons: `NotPlainText`, `MacroStateDiffers(name)`, `PositionBuiltin`, `MacroStateUnknown` (no
   index). The error enum grows.
2. Clarification C-C: a placement is a point between two member declarations in the file text of an opening, in live
   text (not in a skipped conditional group, not inside a macro invocation). kiln cannot see the point.
   Certification on the exact path catches a violation, as for the floor. Alternative if declined: refuse
   destinations with a skipped group in an admissible opening (cost unmeasured, likely high in sources with `#ifndef
   NDEBUG` blocks).
3. Clarification C-D: the pasted text is the extent's file text, comments and whitespace aside.
4. Only if the index is derived from the preprocessing record instead of a minimal log: that record becomes a
   precondition for any view that adds a declaration.

## 6. Carriers, included text, cost
- **Carriers (H1):** one extra condition ("survives"), stated once, used by F, §3 and E1. **Included text (H2):**
  free from PP1. **M1:** PP2.
- **Refusal cost of the reshape** (no harness run): F is today's rule plus the carrier test; §3 fires only when a
  tag that kept text names with a keyword is moved; dropping the macro fallback (§4) is a large gain on real code.
  The coarse candidate (F without D) is sound but refuses every declaration moved with the tag it declares
  (`typedef struct Opaque *Ref;` shapes), so D is kept.

## 7. Round-4 plan
Two PRs. **A (this PR, reshaped):** §1-§4 and PP1. **B (own row, before the floor stage lands):** PP2, PP3, the
event index, the new reasons. M1 predates this PR; H2 does not wait for B.

Harness, in A: every probe of rounds 1-3 and KD1-KD4, MB1 as permanent tests; `moved_sources` can spell a tag moved
with its carrier (drop an add whose extent lies inside another's), which K2 needed by hand; placements at the start
and end of **every** admissible opening, since both tags and macro state are piecewise constant per opening;
generator gadgets for moved text holding an elaborated use, a moved carrier, an outer same-name tag, and a kept use
of a moved tag, each gated by count.

Review attack list for round 4:
1. D with a same-name **typedef, alias or class template** on the chain, and with a non-type (`struct stat` beside
   `stat()`), which must still answer.
2. F with the witness in an inline namespace opened after the destination, an unnamed or re-homed namespace, an
   `extern "C++"`/`export` block.
3. Carriers of every kind (function, variable, typedef, alias, template parameter default, class member) removed or
   moved; first declaration carried and a later definition staying.
4. E1 through the shared predicate: `frozen` with a carried first declaration.
5. D inside a class with a base, a dependent base, a nested class; a use in a default argument, `noexcept`,
   requires-clause, lambda in a default argument, template argument.
6. Kept dual: the use before and after the edit front; in the destination, a nested namespace, behind a
   using-directive; tag removed directly, by carrier, re-added elsewhere.
7. Evidence: use spelled by an object-like macro, a function-like argument, a nested macro, as first or last token;
   an extent that is one of two declarations of a single invocation.
8. PP1/PP2: `#include`, `#if`, `#pragma` in the extent; macro defined later, undefined earlier, redefined
   identically or differently in a header entered between; `push_macro`; a name reached only through a replacement
   list or a `##` paste; `__LINE__` in a signature and in a body.
9. Friends: `friend struct Plain;` in a moved class making a hidden tag that a paste then reveals.
10. Two destinations in one view whose uses interact; session reuse replaying the refusal.

Moves to the widening stages: directive and using-declaration routes for F; F for a new namespace once C-A gives its
earliest opening; modelling carried declarations instead of refusing; balanced conditional directives inside a moved
block (already a client follow-up); a per-add placement window, which would shrink PP2's range; position builtins in
signatures.

## 8. Not verified
- The three rules are designed by reading and by the probes named; none is prototyped.
- KD1-KD4 and MB1 ran at the PR head only. The PR does not touch the kept-side code, so main very likely fails
  KD1-KD4 too. MB1's fallback is new in the PR.
- The E1 `frozen` flaw (attack item 4) is from reading; no failing probe was constructed.
- §5.4's LLVM figures are a regular-expression scan of file text, not a harness run. The refusal rates of (ii) and
  of C-C's alternative are estimates.
