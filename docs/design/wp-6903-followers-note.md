# Design ruling: followers under a selective namespace move (WP-6903, head 0a4517921c22)

Read, not built. Every statement about what the code answers is PREDICTED from reading unless it cites a
finding's measured repro. Files: `movement.rs` (M), `identity.rs` (I), `outcome_pairs.rs` (H), `stays.rs` (S).

## 0. The ruling in five lines

- Round 3 put three different relations into one `follows` and then treated all three as "refuse a split". That is
  the design error. The relations need three different answers, and none of them is a refusal.
- **PART** (one declaration, several declarations in the tree): naming any part names the declaration.
- **BOUND** (no program places it apart from its owner): it has no entry of its own. Listing it is accepted and
  changes nothing; it is where its owner is.
- **CARRIED** (text inside the owner, key of its own): not listed, it goes with its owner; listed, it is taken at
  its word (the merge base's `new`, F11's test; the same now for a stay).
- `FollowerWithoutOwner` is deleted. `InvalidStay` goes back to "not a member of a selected namespace".

## 1. The model

What decides the tie is how the KEY is made (I `push_identity_decl`, `step_function`, `step_written_name`):
a key writes `Ent { parent, moved }` with the declaration's OWN placement, and other entities (signature
types, a guide's template) with THEIR own placement. So a declaration listed apart from its owner gets a key
that mixes two placements. That key belongs to a program only when C++ lets the declaration live apart.

| # | Follower (DeclKind) | Owner, and the query | Tie | In `follows` today |
|---|---|---|---|---|
| 1 | `Binding` | the unnamed decomposition `Var`: `decls.binding_decomp` | PART | yes, right |
| 2 | `IndirectField` at namespace scope | the unnamed object: FIRST of `indirect_field_chain` (sema `decl.rs:16721` builds `[obj, .., leaf]`) | PART | arm WRONG: returns the LEAF `Field` (F12's unselectable owner). Placement still arrives (leaf, anonymous record), the owner is the wrong one |
| 3 | the unnamed object `Var` of a namespace-scope anonymous union | its anonymous record (`types.as_record` of its type, `is_anonymous_record`, same semantic parent) | PART | MISSING: `new([record])` leaves the object behind, `new([object])` leaves record and members behind |
| 4 | unnamed tag and its linkage typedef; template and pattern; redeclarations; using-shadow | `canonical_selection` | PART | yes (canonical); the `UsingShadow` arm is only reached from `owners_of` with a raw id |
| 5 | `CXXDeductionGuide` / `FunctionTemplate` of one, user-written | the template in its name: `DeclNameView::DeductionGuide(t)` | BOUND | yes, right |
| 6 | the same, IMPLICIT (constructor, copy, aggregate, alias synthesis; `DeclFlags::IMPLICIT`, `templ/ctad.rs`) | same | BOUND | yes |
| 7 | friend `Function` / `FunctionTemplate` DEFINED (body, `= default`, `= delete`) in a class that is templated: the pattern friend, and each instantiated declaration | `defined_friend_owner` | BOUND | yes |
| 8 | friend `Function` / `FunctionTemplate` DEFINED in a class with no template around it | `defined_friend_owner` | CARRIED | yes |
| 9 | block `extern` variable / function | host(s): `block_host` | CARRIED, a split refused (`ConflictingSelection`, as on main) | own path (`place_block_externs`), unchanged |
| 10 | explicit, partial, implicit specialization | `specialization_owner` | BOUND, with main's own errors | yes, unchanged |
| 11 | class member, enumerator, out-of-class member definition | semantic parent (`nested()`) | not selectable at all | yes |
| 12 | friend function or class DECLARED in a class with a declaration at namespace scope too | none | independent | right (S `a_friend_declaration_only...`) |
| 13 | friend DECLARED only in class(es), no declaration at namespace scope | the class holding the declarations | should be CARRIED | MISSING, on main too (section 7 Q2) |
| 14 | closure type at namespace scope | `closure_owner` | BOUND by its key already (`push_identity_closure` writes the owner with the owner's placement) | not in `follows`; listing it is harmless (predicted) |

Further arms that are wrong: `K::ClassTemplate | K::CXXRecord => nested().or_else(defined_friend_owner)` and
the record clause of `written_definition` are unreachable in a well-formed program ([class.friend]: a friend
declaration cannot define a class; a class defined at namespace scope has a namespace as lexical context).
Delete both (candidates for F15's equivalent mutants). And `validate_destinations` asks `is_moved(owner)`
where it must ask `is_moved(d)` (section 6).

What C++ says, per tie:

- PART. `auto [a, b] = e;` is one declaration ([dcl.struct.bind]); `static union { int i; };` is one
  ([class.union.anon]). No edit moves `a` and leaves `b`. Neither a binding, an indirect field nor the unnamed
  variable has a key (I line 630: not in the keyed kinds; S pair `move-stay-introductions` shows
  `Unkeyable(UnnamedClass)` / `InternalLinkage` rows), so their placement only feeds the destination check of
  their NAMES (F14) and the placement of what hangs below them.
- BOUND. A guide "shall inhabit the scope to which the class template belongs" ([temp.deduct.guide]/3); kiln
  rejects another scope, also the enclosing namespace of an inline namespace (`check_guide_scope`). A guide's
  key holds its namespace under its own placement AND its template under the template's: listed apart, the
  key is `to::<guide of from::W>`, which no program has (this is what the merge base answered). A friend
  defined in a class template is a member of that class's namespace ([class.friend]/6-7, [temp.friend]) and
  its key embeds the lexical class with the FRIEND's placement (`step_function`, `friend_owner`): listed
  apart, again a key of no program. An instantiated declaration is implicit.
- CARRIED. A friend defined in a class is a member of the innermost enclosing namespace ([namespace.memdef]/3)
  and its key is `ns::name(signature)`, with no trace of the class when the class is not templated
  (`friend_owner` byte 0). An editing tool CAN write it apart: by taking the definition out of the class.

**F11's test** (`block_name_follows_friend_and_its_defining_class`, on main) stands for exactly this
post-edit program (its `get_only`): `namespace legacy { struct S {}; } namespace acme { int get(legacy::S) {
extern int counter; return counter; } } int call() { return acme::get(legacy::S{}); }`. The friend was lifted
out of the class and written as an ordinary function of `acme`; the class stayed, without the friend. Its
asserted keys are RIGHT: `get` is `acme::get(legacy::S)` (`_ZN4acme3getEN6legacy1SE`), the block extern is
`acme::counter` ([basic.link]/6: the host's namespace). The test proves it itself: it parses the post-edit
program independently (`overlay`) and compares key bytes. So "the follower alone moves" is a real program
for tie 8, and by the same edit read the other way, so is "the follower alone stays".

## 2. The rule

One sentence for all three forms: **a selection says, for each declaration that has a place of its own,
which side it is on; a PART names its declaration; a BOUND declaration has no side of its own; a CARRIED
declaration is on its owner's side unless it is listed itself.** A default is a statement too (`new`: not
listed means stays; `with_stays`: not a stay means moves).

Why not the alternatives:

- (a) REFUSE (the head). Refuses what main accepted with correct keys (F11), refuses lists of nameless or
  implicit declarations (F12, F13), and for tie 8 refuses a selection that has a truthful answer.
- (b) pure silent closure for every follower. For tie 8 either reading turns F11's test red: "ignored" keeps
  `get` in `legacy`, "promotes the owner" gives `acme::get(acme::S)`; both are false for the lifted program.
- (c) literal `new` as at the merge base, relation only in `with_stays`. The merge base's literal `new`
  gives keys of no program for ties 5 to 7, and two forms would answer one selection differently.

Why BOUND is "accepted and ignored" and not refused: in every well-formed post-edit program the follower is
where its owner is, so the map with the entry deleted is exactly as true as the list is about the owner; a
refusal would cost a unit and protect against nothing the owner's entry does not already decide. It is also
the only answer that makes implicit declarations (tie 6, instantiated friends) harmless for an enumerating
caller without a second rule for "implicit".

Why CARRIED is literal also as a stay (round 1's F1 is NOT reopened): the map does not move text, it states
where entities are; this unit already pins that a list is taken at its word and a list that misdescribes the
edit gives `unit different` (pair `move-stay-class-violated`). A caller that lists a hidden friend as a stay
says the edit wrote it at namespace scope in the old namespace; that program exists (pair 2 below).

### The table (`ns` = the namespace `from`, selected whole in the `with_stays` columns; F follower, O owner)

| Follower | `new([F])` | `new([O])` | `with_stays([ns], stays=[F])` | `with_stays([ns], stays=[O])` |
|---|---|---|---|---|
| 1 binding `a` (O = the decomposition) | = `new([O])`: the declaration moves; no keys; names `a`, `b` checked at the destination | same | the declaration stays (all bindings) | same |
| 2,3 union member `i`, object, record | = `new([record])`: record, object, fields, indirect fields move; no keys; names checked | same | all of it stays | same |
| 5 user guide | Ok, entry ignored: nothing moves on its account, all keys as without it (merge base: key of no program; head: refused) | guide moves: `to::` guide of `to::W` | Ok, ignored: guide moves with `W` (head: `InvalidStay`) | guide stays with `W` |
| 6 implicit guide | as 5; never needed in a list | as 5 | as 5 | as 5 |
| 7 friend defined in a templated class, pattern or instantiated | Ok, ignored | moves with `C` | Ok, ignored: moves with `C` | stays with `C` |
| 8 friend defined in a plain class | Ok, literal: `to::get(from::S)`, its block externs and locals with it (merge base, F11) | moves with `S`: `to::get(to::S)` | Ok, literal: `from::get(to::S)` (head: `InvalidStay`) | stays with `S`: keys unchanged |
| 9 block extern | `ConflictingSelection` when the host does not move (main) | moves with the host | `ConflictingSelection` (S, kept) | stays with the host |
| 10 specialization | `SpecializationWithoutTemplate` (main) | moves | `StayIsSpecialization`; `retained_specializations` as on main | stays |
| 11 class member | `InvalidSelection` (main) | moves | `InvalidStay` | stays |
| 12 friend declared in class, also at namespace scope | independent: moves alone | does not move with `S` | stays alone | moves although `S` stays |

Mixed lists: PART on both sides (`moved=[ns, b]`, `stays=[a]` of one declaration) is `ConflictingSelection(a)`,
truthful: one declaration cannot do both. BOUND on the other side than its owner is ignored on both sides.
CARRIED on the other side than its owner is literal (`moved=[ns, hid]`, `stays=[S]`: `to::hid(from::S)`).
Nothing depends on order: PART and BOUND are decided per declaration before any set is consulted.

## 3. The errors

- `InvalidSelection(d)`: unchanged (index, not under `from`, not at namespace level). Checked BEFORE the tie.
- `InvalidStay(d)`: only "not a member of a selected namespace" (outside it, or a class member). The second
  meaning ("would split a declaration from its owner") is deleted with the second loop of `add_stays`.
- `StayInUnnamedNamespace`, `StayIsSpecialization`, `InvalidRetainedSpecialization`,
  `SpecializationWithoutTemplate`: unchanged from the merge base, same triggers.
- `ConflictingSelection(d)`: one entity AFTER PART normalization listed to move and to stay; part of a
  staying namespace moved; a block-extern chain split. `d` is the caller's input id, as now.
- `FollowerWithoutOwner`: DELETED, with its arm in `specialization_owners.rs` and its changelog bullet.
- No error names an owner any more, so F12's question has no instance left. Where the tree needs a
  representative of a PART group it is always a namespace-level declaration `new` accepts (the decomposition
  `Var`, the anonymous record), never a `Field`.
- A caller that wants to know what a declaration hangs on has `DeclIdentityMove::owners_of(ast, d)[0]`
  (public already): a namespace means "has a place of its own".

## 4. The harness (H)

The panics of F12/F13 are refusals the pair did not expect; under the rule those lists are not refused. What
remains to change, all in THIS unit:

1. Enumeration (`Members::of`, used for a namespace taken apart and for `held`): list only declarations with
   a place of their own: skip `d` when `owners_of(ast, d)` gives a first owner that is not a namespace or the
   translation unit, and skip `DeclFlags::IMPLICIT`. Needed for tie 8: an enumerated hidden friend of a
   stayed class would be LITERAL and move away from its class (the merge base's `unit different` in F13's
   second repro). For ties 1 to 7 the skip is only tidiness.
2. Names written in `move a -> b: X, ...` and `stay X` (`Members::named`): passed as they are. That is where a
   pair says "this friend alone" (tie 8), names a binding (tie 1) or a union member (tie 2).
3. `stay X`: the "name one overload" assert counts only declarations with a place of their own (a guide may
   be found under its template's name: Q7).
4. `unit refused <Reason>`: compare `<Reason>` with the variant name of the error's `Debug` text (up to the
   first `(`, ` ` or `{`) instead of the closed `matches!` list. Then every refusal the rule produces by
   design can stand in an `expect` file, and an unexpected one still fails the pair in `side()` (right).

Unit on top (WP-6917): keeps its own change (`there.is_empty()` selects the namespace whole), drops its extra
`matches!` arm when it merges item 4 (a kind such as `Clash` can stay as an optional second word), and owns
the pairs with an existing destination (26 to 30 below). Its `merge_members` already asks `is_moved(m)`, so a
CARRIED stay does not arrive and a BOUND follower arrives with its owner (predicted).

## 5. Attack pairs and tests (answers PREDICTED under the rule; `L` = legacy, `A` = acme)

Friends, tie 8 and 7:
1. F11: `namespace L { struct S { friend int get(S) { extern int counter; return counter; } }; } int call() { return get(L::S{}); }`, `new([get])`: Ok, `get` = `A::get(L::S)`, `counter` = `A::counter`. The test on main, untouched, green.
2. Same program, `with_stays([L], stays=[get])`: Ok, `get` = `L::get(A::S)`, `counter` = `L::counter`, `S` = `A::S`. Check as F11 does, against an independent parse of `namespace A { struct S {}; } namespace L { int get(A::S) { extern int counter; return counter; } }`.
3. Same, `stays=[S]`, `[S, get]`, `[get, S]`: all keys unchanged. `moved=[L, get], stays=[S]`: Ok, `A::get(L::S)` (head: refused). `moved=[L, get], stays=[get]`: `ConflictingSelection(get)`.
4. Outcome pair for 2 where the after file LEFT the friend in the moved class, `expect`: `move L -> A`, `stay get`: `unit different`, `removed L::get(A::S)`, `added A::get(A::S)`. Documents "taken at its word" beside `move-stay-class-violated`.
5. `struct S { int x; friend bool operator==(const S&, const S&) = default; friend int del(S) = delete; };` `new([S])`: both move (S test kept). `stays=[del]`: Ok literal. `new([del])`: Ok, `A::del(L::S)`.
6. `template<class T> friend int gen(S, T) { return 2; }` in plain `S`: as 1 to 3 (Q6: key equality with the lifted template).
7. `struct S { struct Inner { friend int nested(Inner) { return 3; } }; };` `stays=[nested]`: literal. `stays=[S]`: `nested` stays (friend, `Inner`, `S`). `stays=[Inner]`: `InvalidStay`.
8. `template<class T> struct C { friend int inside(C) { return 5; } template<class U> friend int both(C, U) { return 6; } };` with `int use(L::C<int> c) { return inside(c) + both(c, 0); }`: for the pattern friends and every instantiated declaration `d`: `stays=[d]` Ok and `declaration_key(d)` equals the key under the plain rename; `new([d])` Ok and every key equals the key without a map; `stays=[C]` keeps them.
9. The same class with `C<int> object;` and NO call (body never instantiated): every `inside` declaration must still be BOUND to `C` (Q1; the head's tests cover only `= default` / `= delete` for the unused case).
10. `struct S { friend int outside(S); }; int outside(S) { return 4; }`: independent in all four columns (S tests kept). `struct S { friend class Other; }; struct Other {};` likewise.
11. `struct S { friend int only(S); }; int use(S s) { return only(s); }`, `new([S])`: tie 13, Q2 (today `L::only(A::S)`, a key of no program, predicted).
12. A friend class or class template DEFINED in a friend declaration: ill-formed, no pair; assert only that the dead arm is gone and the mutants stay dead.

Guides, ties 5 and 6:
13. `template<class T> struct W { W(T); }; W(int) -> W<long>; template<class T> W(T*) -> W<T>;` `stays=[W]`: guides stay (round 2's F8 stays cured). `stays=[g]`: Ok, `g` has the renamed key. `new([g])`: Ok, identity keys. `new([W])`: guides move. `stays=[g, W]`, `[W, g]`: as `[W]`.
14. F13 first repro (`namespace A { inline int seen() { return 0; } } namespace L { template<class T> struct W { W(T) {} }; inline int f() { return 1; } } int use() { L::W w(1); return L::f(); }`, `move L -> A`, `stay W`): no refusal; verdict as measured (reviewer: equal; dd857: unknown, NotCovered only). API: `new([implicit guide template, f])` is the plan of `new([f])`.
15. F13 second repro (`struct S { friend int hid(S) { return 1; } };`, `stay S`, existing destination): the enumeration skips `hid`, it stays with `S`; no refusal, not `different`.
16. `namespace lib { template<class T> struct W { W(T); }; } namespace L { template<class T> using Al = lib::W<T>; inline int g() { Al a(1); return 0; } }`, whole move and `move L -> A: Al, g`: no refusal (Q5: which template the synthesized guide names and where it lives).
17. A guide written in another namespace than its template, or in the enclosing namespace of an inline one: ill-formed (kiln: `sema_deduction_guide_wrong_scope`). No pair; it is the reason for BOUND.

Bindings and anonymous unions, ties 1 to 3:
18. F12 first repro, `move L -> A: P, source, a, b, f`: no refusal. API: `new([a])`, `new([b])`, `new([decomposition])` give the same `is_moved` for `a`, `b` and the decomposition.
19. F14's mutant program (`namespace A::pkg { int a; } namespace L::pkg { struct P { int x; int y; }; P source{1, 2}; auto [a, b] = source; }`): `new([decomposition])`, `new([a])` AND `new([b])`: `DestinationCollision { incoming: binding a, existing: A::pkg::a }`. Kills the Binding arm and the `validate_destinations` mutant, and shows order independence.
20. `with_stays([L], stays=[a])`: `b` and the decomposition stay. `moved=[L, b], stays=[a]`: `ConflictingSelection(a)`.
21. Tuple-like: `struct T { int v; template<std::size_t> int get() const { return v; } };` with `std::tuple_size<L::T>` / `tuple_element` specialized in `std`, and a variant with a free `get` in `L` found by ADL; `inline T t{1}; auto [m] = t;` whole move and `move L -> A: T, get, t, m`: no refusal (Q3: the holding variable).
22. F12 second repro, `move L -> A: i, f`: no refusal. API: `new([i])`, `new([g])`, `new([record])`, `new([object])` give one plan; `new([i, leaf Field])`: `InvalidSelection(Field)` (a class member, as on main).
23. `namespace A { int g; } namespace L { static union { int i; float g; }; }`, `new([i])`: `DestinationCollision { incoming: indirect field g, existing: A::g }`. Kills the IndirectField arm.
24. `namespace L { static union { struct { int x; int y; }; long all; }; }` (anonymous struct, an extension): `new([x])` = `new([all])`; `stays=[x]` keeps the whole union.

Specializations and nesting:
25. `namespace L { template<class T> struct W {}; } template<> struct L::W<int> { int k; };` `new([W])`: `W<int>` and `k` move. `new([W<int>])`: `SpecializationWithoutTemplate`. `stays=[W<int>]`: `StayIsSpecialization`. All as on main.
26. `namespace L { inline namespace v1 { template<class T> struct W { W(T); }; W(int) -> W<long>; struct S { friend int hid(S) { return 1; } }; } }` `with_stays([L], stays=[S])`: `hid` stays; `stays=[W]`: guide stays; `stays=[hid]`: `L::v1::hid(A::v1::S)`; `stays=[guide]`: ignored.

Existing destination (WP-6917):
27. `namespace A { int hid; } namespace L { struct S { friend int hid(S) { return 1; } }; inline int f() { return 1; } }`, whole move: `DestinationCollision` (incoming `hid`, arriving with `S`). With `stays=[hid]`: no collision, `hid` = `L::hid(A::S)` (needs `is_moved(d)`; kills that mutant). With `stays=[S]`: no collision.
28. F13's first pair with the namespace selected whole and `stays=[W]`: guides do not arrive; same verdict as 14.
29. `namespace A { int a; } namespace L { struct P { int x; int y; }; inline P source{1, 2}; auto [a, b] = source; }` whole move: `DestinationCollision` on `a`; with `stay a`: none.
30. The way back of 15 and 28 (the harness lists members, `there` non-empty): followers of what was `there` are skipped; no refusal.

## 6. Steps from 0a4517921c22 (two pushes)

Push 1, code and API tests (M, S, `specialization_owners.rs`, `spec/ast.md`, changelog):

1. `follows` stays the ONE closed function and `placement_parent = follows.or(identity_parent)` stays. It
   returns the tie with the owner: `fn follows(ast, d) -> Option<(DeclId, Tie)>`, `enum Tie { Part, Bound,
   Carried, Member }`. Arms: specialization -> `Bound`; guide -> `Bound`; `defined_friend_owner` -> `Carried`
   when neither the lexical class nor any class around it out to the namespace has `described_template`,
   `spec_info` or `partial_spec_info`, else `Bound` (always `Bound` from `instantiated_friend_definition`);
   `Binding` -> `(binding_decomp, Part)`; `IndirectField` -> `(first of indirect_field_chain, Part)`; `Var` ->
   `nested()` or, for an anonymous object, `(its anonymous record, Part)`; `nested()` -> `Member`. The record
   arm loses `defined_friend_owner`; `written_definition` loses its record clause.
2. New `fn listed(ast, id) -> DeclId`: for a namespace-level `id`, follow `Part` ties (bounded by
   `MAX_DEPTH`, canonical at each step) to the declaration; otherwise `id`.
3. `Selection::prepare` (moved loop) and `add_stay`: validate exactly as now, then `id = listed(id)`; then,
   if `follows(id)` is `Bound` and `specialization_owner(id)` is none, `continue` (no entry); else insert.
4. REVERT round 3: the `FollowerWithoutOwner` variant and its doc lines; the hunk in `with_stays` (back to
   the merge base's check: only a specialization whose owner stays gives `SpecializationWithoutTemplate`;
   `staying_owner` becomes `staying_specialization_owner` over `specialization_owner` again, and
   `specializations_without_template` loses its added filter); the 5 lines in `specialization_owners.rs`;
   `split_move` in S; the third changelog bullet.
5. DELETE the second loop of `add_stays` (round 2's cure, generalized in round 3) and the second half of
   `InvalidStay`'s doc.
6. `validate_destinations`: for a declaration not in `moved`, keep "has a `follows` owner" and replace
   `is_moved(owner)` by `is_moved(d)` (a CARRIED declaration listed as a stay does not arrive).
7. KEEP from round 3: `follows` as the single source for placement, the guide arm, `written_definition` for
   functions (`= default`, `= delete`), `validate_destinations` reading `follows`, the pair
   `move-member-retained`, the harness test on the inverse.
8. S: `checked` exempts a declaration that is itself listed (canonical id in `moved` or `stays`): a CARRIED
   one is apart from its owner by design. Tests for pairs 2, 3, 5 to 9, 13, 18 to 20, 22 to 26.

Existing tests whose expectation changes, and why that is right:

- `block_name_follows_friend_and_its_defining_class`: green again, not edited (it was the finding).
- `a_friend_defined_in_a_class_cannot_stay_without_its_class` (rename it): `hid`, `gen`, `nested`:
  `plan(&[friend])` is Ok, the friend keeps its original key while its class has the renamed one (tie 8).
  `inside`, `both`: Ok, the friend has the renamed key (tie 7, entry ignored).
- `defaulted_and_deleted_friends_follow_the_class_before_any_use`: `stay(&[d])` is Ok and literal; the
  comparison with the parse of the moved program stays as it is.
- `guides_follow_the_class_template`: `stay(&[d])` is Ok with the renamed key, also for the defaulted friend
  of the class template `C`; `new([d])` is Ok with identity keys.
- `a_friend_declaration_only_is_independent_of_its_host`: the two instantiated friends: Ok, renamed key.
- `assert_exhaustive_one_to_one`: loses its `FollowerWithoutOwner` arm; `new([d])` for every `d` is now Ok,
  `InvalidSelection`, `SpecializationWithoutTemplate`, a destination error or `Unkeyable`, as at the merge base.

Push 2, harness and pairs (H, `tests/outcome/`): section 4 items 1 to 4; pairs 4, 14, 15, 18, 22 with the
verdicts the build measures (rows read by hand before they are written down); the mutant run again (the
Binding arm, the IndirectField arm, `validate_destinations`, F15's four) with each survivor named in the PR.

Spec (`spec/ast.md`, the two paragraphs this unit added) and PR text, kiln's rule and measured examples only:

- "A structured binding names its declaration, a member of a namespace-scope anonymous union names that
  union: listing one selects the whole declaration."
- "A deduction guide, and a friend defined in a class template, are where their template or class is. An
  entry for one of them is accepted and has no effect."
- "A friend defined in a class that is not templated moves or stays with the class when it is not listed.
  Listed, it is placed as listed. Measured: in `struct S { friend int get(S) { ... } };`, moving `get` alone
  gives the key of `acme::get(legacy::S)` as an independent parse of that program has it; [the stay example,
  once pair 2 is measured]."
- "A list is taken at its word: [pair 4's rows]."
- No sentence about what an edit "can" do in general, no list of "the forms that changed", no since-when.
  The changelog says what `new` and `with_stays` return for the examples that were run.

## 7. What I could not decide by reading

1. Is a friend with a BODY in a class template, instantiated but never called (pair 9), found by
   `defined_friend_owner`? `ast.definition(d)` may be none and `instantiated_friend_definition` only takes
   function templates. If it is not found it is independent today, and moving `C` leaves it behind.
2. Tie 13 (pair 11): what key does `only` get under `new([S])`, and does any row (the caller `use`) carry it,
   so that the pair comes out `different` against the true post-edit program? If yes it is a false different
   that main has too; rule then: all declarations lexically in one class = CARRIED by it, in classes on both
   sides = `ConflictingSelection`. My advice: its own package unless the pair shows it on ordinary code.
3. Tuple-like bindings: is the holding variable (`decls.binding_var`) a namespace-level declaration, does
   `Members::of` list it, and does anything tie it to the decomposition? If not it needs a `Part` arm.
4. The anonymous object of a namespace-scope union: is its name empty, does `types.as_record` of its type
   give the record `is_anonymous_record` accepts, and is that record's semantic parent the namespace?
5. Alias-template CTAD: which template does the synthesized guide's name hold (the alias or the class
   template), and which context does it get? If it names a template outside the moving namespace while it
   lives inside, its key keeps the old namespace when the alias moves (only matters if a row carries it).
6. Do the keys of a lifted friend TEMPLATE (pair 6), a lifted `= delete` friend and a lifted defaulted
   `operator==` (C++23: befriended by a qualified name, defaulted in the other namespace) equal the keys the
   map gives, byte for byte, as F11 shows for a body? If the defaulted one cannot be written, say so in the
   spec sentence instead of claiming it.
7. Does `Members::named(from, "W")` also return `W`'s guides (their name text may start with `W(`), and does
   the "name one overload" assert then fire for `stay W` with two guides?
8. A namespace-scope closure in an enumerated member list: does listing it change any key or any
   block-extern placement (predicted no: its key takes the owner's placement)?
9. F13's two pairs: `unit equal`, or `unit unknown` with NotCovered rows only?
10. Not for a build, for a tooling client: when its tool lists a friend defined in a plain class without the class,
    did its edit lift the friend out? If its tool never does that, it should drop such entries (or ask
    `owners_of`) before the call; the map will otherwise answer `different`, as pair 4 shows.
