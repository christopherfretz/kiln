# WP-5165: substitution evidence for Complete answers

## Summary

A general default-deny rule keyed on the **evidence class of the part**, not
on "entries without a covering part". With it the friend allowlist-by-extent
is not needed; the existing friend denylist stays as a floor.

- A static allowlist of friend *forms* is unsound: the same form is
  recorded in one context and not in another (H4). Only "did this
  instantiation leave a row" can express that.
- A rule keyed on "entries without a covering part" does not close the family: of the hole classes below only H2
  has no part. The others sit in `Members`, `Contract` or `Noexcept` parts.
- The friend family is not the only one: H5-H7 answer `complete rows=0` with
  no friend in sight. A friend-only fix leaves them open.

Root cause: `selection_coverage` answers Complete when it finds no negative
evidence (no uncovered predicate, miss or open key account). For a part with
no substitution key, zero rows is read as "nothing was selected", which holds
only if kiln substitutes that part wherever the language does. The tables
record "specialization S substituted part P" for keyed kinds only.

A naive "Complete needs a row" is useless: 801,203 of the 928,012 Complete
sites of the conformance corpus have zero rows (header templates the unit
never instantiates). The rule asks for a row only where the AST shows an
instantiation that had to read the entry.

## Holes

Line 1 of every unit is this prelude, so positions start at line 2:

    struct X { using type = int; constexpr X() {} }; constexpr int chk(X) { return 1; } constexpr long chk(long) { return 1; }

Flags: `kiln++ -std=c++26 -fsyntax-only -fkiln-written-ref-keys
-fkiln-decl-extents -fkiln-dump-selection-coverage`. "Mutant": the named
token replaced by an undeclared or non-viable name on that line only.

**H1. Contract of a non-defining friend declaration.**

    template<class T> struct A { friend void hc(T t) pre(chk(t)); };
    void hc(X t) pre(chk(t)) {}
    A<X> ax;

Now `2:54 complete part=Contract[0] rows=0`. kiln accepts `pre(nope(t))` on
line 2, also with `-c -fcontract-evaluation-semantic=enforce`: the predicate
is never substituted. Same with `post(r: ...)`, in a nested class
(`template<class T> struct O { struct N { friend void hn(T t) pre(chk(t)); }; };
O<X>::N n;` -> `2:65`), in a member class template, in a partial
specialization, and when a macro writes the declaration.
Expected `incomplete(uncovered(friend-template-decl))`.

**H2. Contract of a friend specialization: no part at all.**

    template<class T> void gc(T t) pre(chk(t)) {}
    template<class T> struct A { friend void gc<T>(T t) pre(chk(t)); };
    A<X> ax; void use() { gc(X{}); }

Now `3:57 complete rows=0`, although the name at `3:42` is already
`uncovered(friend-template-decl)`. kiln accepts the line-3 mutant. Corpus
unit `dcl.contract.func/dependent-friend-spec-contract.cpp` 11:31.
Expected `incomplete(uncovered(friend-template-decl))`.

**H3. Friend class template with a dependent qualifier (kiln ignores it).**

    struct H { template<class U> struct Xn; };
    template<class T> struct S { template<class U> friend class T::Xn; };
    S<H> s;

Now `3:64 complete part=Members[0] rows=0`. kiln drops the declaration with a
warning; g++ 14 looks `Xn` up in `H` for `S<H>` (rename `H::Xn`: g++ rejects,
kiln accepts). Same for `template<int M> friend struct Bq<sizeof(T)>::Z;`.
The corpus has both and answers Complete today:
`temp.friend/qualified-friend-class-template-dependent-qual.cpp` 12:38, 13:41
and `temp.friend/friend-template-qualifier-not-own.cpp` 15:49, 16:52 (plus
the `-19` twins). Expected `incomplete(uncovered(friend-template-decl))`.

**H4. Sub-entries of a friend specialization; recording depends on context.**

    template<class T> void g(T t) {}
    template<class T> struct A { friend void g<>(typename T::type); friend void g<>(typename T::type*); };
    A<X> ax;

`3:58 rows=0`, `3:93 rows=0`; with only the first friend the same entry has
rows=1. kiln rejects the `T::nope` mutant either way (it substitutes).
Likewise `friend void g<typename T::type>(typename T::type);`: argument and
parameter entries rows=0, name entry rows=1. All answer
`uncovered(friend-template-decl)` today, which is right. Allowlisting
"unqualified `f<>(...)` friend specializations" as a form turns them into
false Completes; only the name entry is reliably recorded.

**H5. Noexcept or contract of a block-scope function declaration (no friend).**

    template<class T> int fn(T t) { void bf3(T) noexcept(noexcept(chk(T{}))); return 0; }
    int u = fn(X{});

Now `2:63 complete part=Noexcept[0] rows=0`. kiln accepts `nope(T{})`,
clang 22 rejects it (it substitutes the declaration with the body); if the
body uses `bf3`, kiln records rows=1. With `void bf4(T u) pre(chk(u));`
instead: `2:51 complete part=Contract[0] rows=0`, kiln accepts the mutant.
Expected `incomplete(uncovered(unsubstituted-part))`, as for H6 and H7.

**H6. Contract of a lambda in a template: never substituted, even when called.**

    template<class T> int fn(T t) { auto l = [](T u) pre(chk(u)) { return 0; }; return l(t); }
    int u = fn(X{});

Now `2:54 complete part=Contract[0] rows=0`. kiln accepts `pre(nope(u))`,
also in `-c` with the enforce semantic; outside a template it is rejected.
Same for `post`, a generic lambda, a lambda in a member function.

**H7. Contract of a function with no definition in the unit, called.**

    template<class T> void ft(T u) pre(chk(u));
    void use() { ft(X{}); }

Now `2:36 complete part=Contract[0] rows=0`; same for `template<class T>
struct A { void mc(T u) pre(chk(u)); }; A<X> ax; void use() { ax.mc(X{}); }`
(`2:47`). kiln accepts both mutants in every mode tried (`spec/contracts.md`:
instantiated only under a client check). Medium confidence that a conforming
compiler substitutes at the call; no oracle on this host.

## Checked and sound (must stay Complete)

About 100 isolated forms went through the mutation oracle (rows>0: kiln and
clang 22 both reject the mutant; rows=0: both accept).

- Plain unqualified friend function declarations: every signature entry,
  including types before the `friend` keyword (`typename T::type friend
  d3(A);`), trailing return, lambdas and attribute arguments, is `Members`
  with one row per class instantiation. `friend B<typename T::type>;` too.
- Hidden friend definitions: body, default arguments, noexcept,
  requires-clause and contract get rows when used, none when unused.
- Noexcept of a plain friend declaration: rows=1 when compared with another
  declaration (either order) or when the friend is called.
- 45 class-member and 55 function-body forms outside friends: no hole in a
  `Members`- or `Body`-innermost entry; zero-row lazy answers (unused default
  arguments, noexcept, NSDMI, scoped-enum enumerators, nested class and
  generic-lambda bodies) are honest by the clang oracle.

## Is a friend allowlist by source extent sound?

Only with all of these, and H4 remains:

1. The extent is the whole member-declaration, not "from `friend`":
   decl-specifiers, attributes and template-heads precede the keyword.
2. Late-parsed pieces (contract, noexcept, default argument, body) are
   matched by owner: they are recorded after the class body, with their own
   part or none (H1, H2), outside the declaration's entry-id range.
3. Positions are same-file expansion locations and the decl-extents table is
   optional: refuse when an entry cannot be placed.
4. Trust is per entry and per instantiation, which a form list cannot give.

The evidence rule needs no extent matching: a friend entry is `Members`-
innermost (clause 2) or owned by the friend-declared function (clause 4).

## Closed invariant, feasibility, cost

Invariant: *Complete is claimed only on evidence that fits the part's
evidence class; an (owner, part) pair outside a closed table needs a row from
every instantiation that had to read it.*

Feasible with what exists (`PatternPart`, `Ast::instantiated_from`,
`specs()`). Dump-only prototype over 10,477 conformance units:

- `Members`: 35,755 Complete sites; 9,208 in a class with a complete
  instantiation; 9,124 (99.1%) have a row from every instantiation. The other
  84: 8 are H3 (true positives); about 22 are empty pack expansions
  (`using Ms::fn...;`, a fold in a `static_assert`), honest zeros that become
  refusals; 54 are rows keyed to a member class or anonymous union of the
  instantiation (one libstdc++ site in 53 units), kept Complete by "S or a
  member of S". Cost: about 0.06% of Complete `Members` sites.
- `Contract`: 23 Complete sites, 3 with zero rows. No part: 125, 15 with zero.
- Not feasible as a blanket rule for lazy parts of ordinary functions: a
  witness check flagged 71,235 zero-row `Body`/`ConstexprBody`/`Noexcept`/
  `Constraint`/`Explicit` sites (7.7% of all Complete answers) with no hole
  among the forms tested: discarded statements, unneeded noexcept, unused
  generic lambdas. They stay on a table of trusted pairs. Closing them for
  good needs an instantiation-side record ("S substituted part P"): a
  follow-up package.

## Proposed rule text (spec/ast.md §18.18, after the Complete gap table)

> **Substitution evidence.** Complete is never the answer to missing
> evidence. Each member entry of the group is classified by its innermost
> part (with no part: by its site owner) into one evidence class.
>
> 1. *Keyed.* The part belongs to a substitution kind (§18.14.11) of its
>    owner. Evidence is the closed key account (clauses A and B).
> 2. *Eager.* The part is `Members`, or the entry has no part and its site
>    owner is a class. Evidence: for every complete implicit instantiation S
>    of the owning class pattern in the unit (a class that is not itself a
>    pattern and whose `instantiated_from` chain reaches the pattern), the
>    entry has a row whose specialization is S or a member of S. A missing S
>    answers `Incomplete(Uncovered(UnsubstitutedPart))`, or
>    `FriendTemplateDecl` inside a friend declaration. No such S is evidence
>    that nothing was selected.
> 3. *Lazy, trusted.* The (owner, part) pair is in the table below. kiln
>    substitutes the whole part whenever an instantiation needs it and
>    records a row or a miss; zero rows stand.
> 4. *Lazy, untrusted.* Every other pair, and every no-part entry whose site
>    owner is neither a class nor a non-static data member. Evidence as in 2,
>    against the nearest enclosing instantiable pattern E: the class holding
>    a friend declaration; the function holding a block-scope declaration or
>    a lambda; the function itself when it has no definition in the unit. A
>    row is required for every complete instantiation (class) or instantiated
>    definition (function) of E; for a declared-only function, for every
>    specialization of it.
>
> Owners: F = function (template) at namespace or class scope, or member
> function, constructor, destructor or conversion function (template) of a
> templated class; H = friend function (template) *defined* in the class;
> L = lambda; K = member function of a local class; V = variable template or
> static data member; D = non-static data member.
>
> | part | trusted owners |
> |---|---|
> | `Body`, `ConstexprBody`, `FunctionDefault`, `DefaultArg` | F, H, L, K |
> | `Noexcept`, `Constraint`, `Explicit` | F, H, L, K |
> | `Contract` | F with a definition in the unit, H, K |
> | `VarInit` | V |
> | no part | D (default member initializer) |
>
> Not trusted, for example: any part of a friend declaration that is not a
> definition; `Noexcept` and `Contract` of a block-scope function
> declaration; `Contract` of a lambda or of a function with no definition in
> the unit; a no-part entry owned by a function. A pair enters the table only
> with a conformance unit that shows its rows. The friend predicates of the
> gap table stay; they only add `FriendTemplateDecl` and are checked first.

## Where it goes (`crates/kiln_ast/src/written_refs_selcov.rs`)

- `Uncovered`: add `UnsubstitutedPart` (dump name `unsubstituted-part`);
  census and `dump_selection_coverage` (2069) follow.
- `selection_coverage_index` (1189): add `class_insts` and `fn_insts`
  (pattern first-declaration -> instantiations), one pass over
  `ast.decls.ids()` walking `instantiated_from` chains. Skip declarations
  that are themselves patterns: the prototype counted partially substituted
  member templates and got 46 false refusals on one libstdc++ site.
- New `fn evidence_gap(&self, ast, ix, id, part) -> Option<Uncovered>` for
  clauses 2 and 4, called from `uncovered_kind` (1742) after the
  `uncovered_decl` `find_map` and before the `check_clauses` block.
- Index build loop (1349-1379): next to the `member_friend` / `decl_attr`
  holder marks, `or_insert` the evidence gap into `uncovered_holders`.
- `uncovered_decl` (1963) and `is_uncovered_friend_site` /
  `entry_matches_friend_decl` (858-951) stay unchanged; no allowlist branch.
- Tests in `crates/kiln_driver/tests/selection_coverage.rs`: H1-H7 (never
  `complete`), the sound list (stays `complete`), two-instantiation variants.

Minimum if the friend allowlist is kept instead: make it
row-evidenced (clause 2 for friend entries), classify late parts by owner,
and add H5-H7 as named refusals. The extent-matching risks remain.

## Side findings (not coverage answers)

- Compiler bug: the contract of a lambda inside a template is dropped (H6);
  `pre(nope(u))` compiles with the enforce semantic. Needs its own package;
  once fixed, (L, `Contract`) can join the table.
- Verify fault on valid code (clang 22 accepts it: a local class
  in a function template befriends a block-scope function declared with
  `typename T::type`): `KILN_VERIFY_WRITTEN_REFS=1` fails at 5:42 "dependent
  site of a redeclared entity lacks a part". Coverage answers fail closed.

## Limits

- No second compiler with contracts on this host: H1, H2, H5 (contract), H6
  and H7 rest on "kiln accepts the mutant"; H3 on g++ 14, H5 (noexcept) on
  clang 22.
- Clause 2 is as complete as `instantiated_from`; a path with no link
  degrades to today's answer (none was found for a lambda's call operator).
- Corpus numbers: debug-build prototype, naive key matching; instantiations
  carried by a prefix or module image were not measured.
