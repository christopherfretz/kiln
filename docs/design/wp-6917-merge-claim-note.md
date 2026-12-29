# What the merge check claims, and what it may refuse

Subject: the check that `DeclIdentityMove::new` runs when a planned namespace move lands in a namespace that already has
members (`validate_destinations` in `crates/kiln_sema/src/bmi_ast/inst/identity/movement.rs`), read at the unit's head
c971e5f8818b. Nothing was built or run here: a statement about behaviour is PREDICTED (read from the code) or MEASURED (a
program that was run, a pinned test, or the pinned grid table at that head).

Measured after this note was written, and different from it: point 4 of section 2 says that a specialization which goes to
another template gives a difference, never an equal. The edited unit can hold the old key too, for an implicit
instantiation of the old template. So one refusal was added, `SpecializationMayRebind`: an explicit specialization does not
merge beside another function template of its name. `spec/ast.md` (18.12.9) has the program, and `claim.rs` the tests. The
kind that this note calls `Redundant` became `OneEntity`, which also covers two declarations of one function, variable or
class.

## The ruling in five lines

1. The claim is the narrow one: for an accepted plan whose edited unit (the image) parses without error, an equal key is
   never wrong, and a key differs only where the image's parse binds a name or a declaration otherwise than the source's did.
2. No false equal was found under that claim; the argument (section 2) rests on what a key contains, and the grid measures it.
3. The check compares only declarations that would be DIRECT members of one namespace. Every refusal that came from a name
   reached through an inline namespace, an unnamed namespace or a using-directive goes: about 1,200 grid cells become accepts.
4. What stays refused: two entities that would become one or cannot coexist as direct members (`Clash`, `Redundant`), a path
   whose namespace the image would open somewhere else (`DestinationAmbiguous`), and an `inline` that no reopening can add.
5. One further pass, and the unit gets smaller: delete the indirect arms, follow the parser's own rule for the path, let the
   grid assert the claim in every cell, and rewrite the spec paragraph to state the claim with its exclusion.

## 1. The claim

A tooling client plans the move, writes the image itself and ALWAYS parses it. It asked for one thing: when the image parses,
the keys it computed under the move can be trusted. Three readings were on the table: (A) keys only, which costs nothing
new and shrinks the check; (B) (A) plus "the merged declarations are well-formed together", which repeats every
declaration-level rule of the language outside the parser and refuses wherever it gets one wrong; (C) (B) plus use sites,
a second lookup and overload resolution over the unit. The ruling is (A), stated so that a pair check can keep it:

> For a plan that `new` accepts: if the image parses without error in this front end, then (1) no two declarations under the
> move share a key, and a key under the move that equals a key of the image belongs to the same declaration there; and (2) a
> declaration under the move has the image's key whenever the image's parse binds it as the source's parse did: the same
> entities for the names in its signature, the same template for a specialization, the same namespace for its path.

Half (1) is the guarantee. It is what a client cannot find out by itself: an equal key for another entity looks like success.
Half (2) is the aim, and its failures are visible: where the image's parse binds otherwise, the key under the move DIFFERS
from the image's key, and a client that compares the two sets sees a key without a partner: a fail-closed difference, not
refused, not mapped. "Every key equals the image's key or has no value", by the letter, would need reading (C) (decision 4).

Not claimed, and to be written into the spec as the exclusion:

- that the image is well-formed (an accepted plan may have an image that does not parse; the client's parse reports it);
- what any USE of a name means in the image: a call, an expression or a type name in a body, an initializer or a default
  argument; whether a call became ambiguous, found another callee, or a name became hidden;
- what an unqualified dependent name finds when a template is instantiated (the key holds the name only);
- properties that no key holds: which function a class befriends, which using-declaration a set came through.

## 2. Is there a false equal? None found; why

A false equal is: plan accepted, image parses, a key under the move equals an image key, and the two are not the same
declaration (or two declarations under the move share one key). The argument, from the key encoder (`identity.rs`; PREDICTED):

1. A key holds: kind, linkage, module, the parent entity, the written name, and by kind the template head (parameters,
   constraints, requires-clause) and for a function the parameter types and trailing requires-clause. The namespace part is
   the whole path BY NAME, inline namespaces included; a member of an unnamed namespace has no key.
2. So two distinct entities with equal keys under the move share path, name, kind and signature. The move maps paths
   one-to-one, so one of the two arrives and the other is already a member of the landing namespace ITSELF: not of an inline
   namespace inside it (another path), not of a namespace named by a using-directive (another path), not of an unnamed
   namespace (no key). The direct comparison sees exactly these pairs, hidden friends and block-scope externs included
   (MEASURED: the pinned test with `namespace legacy { int f(); } namespace acme { struct H { friend int f(); }; }` clashes).
3. A direct pair is accepted only when the two differ in kind (a class beside a function or a variable, a typedef-name
   beside the class it names) or in overload signature. Both are in the key. Every other direct pair is refused.
4. A specialization's key is its template's whole key plus the arguments. One that belongs to another template in the image
   has another key there: a difference, never an equal. MEASURED: `template<> void f(int *)` moved beside a more specialized
   `template<class T> void f(T *)` has, in the edited parse only, the key of `acme::f<int>(int *)`. PREDICTED the same when
   the two templates differ only in a requires-clause (it is in the template's key). Class and variable templates cannot overload.
5. A resolved name in a signature is written as the key of the entity it denotes, kind included. A name that the merge
   makes denote something else (`namespace acme { int S; } namespace legacy { struct S {}; S k(); }`: in the image `S` is
   the variable) gives a parse error or another key. An unresolved qualified name is refused by the qualifier unit.
6. A using-declaration's key holds its qualifier and name, not what it names; each name it brings in is a row of its own
   whose key holds the target's key. A set that grows in the image shows as one more row, not as a changed equal key.

Also tried, and exclusions rather than false equals: a friend named by a qualified name whose lookup now finds the arriving
function (all keys right; the friendship moved); `template<class T> auto k(T t) -> decltype(f(t));` (what `f` finds is
decided at instantiation). Confidence: high for 1 to 3 (structure of the key), good for 4 to 6 (read, not run; they hold
if every name in a signature is written by entity or refused). The grid turns it into a measurement: with the indirect
refusals gone, an accepted cell whose image parses asserts equal and distinct keys. A cell that fails is a STOP (step 9).

## 3. Every refusal the check can give today, sorted

CERTAIN = the image cannot compile, or two declarations under the move would have one key. DOUBT = the image may compile and
mean the same; under the claim it becomes an accept unless accepting risks a false equal. None of the DOUBT rows does.

Names (`check_destination_name`, `judge`, `verdict`, `introductions`):

- `Clash`, direct pair of one class: two functions of equal overload signature, two variables, two classes or
  enumerations, two templates of one kind, an enumerator beside any non-tag, a typedef-name beside a different type.
  CERTAIN: either the image has a redefinition or conflicting declaration, or (two declarations of one function, variable
  or class) the image has ONE entity where the source had two. Stays. This is the collision a client resolves with a stay.
- `Redundant`, direct pair: two typedef-names of one type, two aliases of one namespace. CERTAIN in the second sense (the
  image compiles; two entities become one). Stays.
- `Clash` for a typedef-name beside the class or enumeration it names (`namespace acme { struct S {}; } namespace legacy
  { typedef acme::S S; }`). DOUBT: the image is a valid redeclaration of the name, and the kinds differ. Becomes accept.
- `Clash` for two typedef-names of ONE type where one or both come through a using-declaration (`namespace o { typedef int
  T; } namespace acme { using o::T; } namespace legacy { typedef int T; }`). DOUBT: both name one type; the using-declared
  row and the typedef have different keys. Becomes accept. (Of different types: CERTAIN, stays.)
- `Clash` in the cells where the image is ill-formed by the language rule but this front end's parser accepts it today
  (MEASURED, the lowercase `c` cells off the grid's diagonal): an unscoped enumerator beside a function template or a
  using-declared name; a using-declared class beside a template, typedef-name, alias, concept or namespace alias. Stays
  refused, classified as a parser gap in the grid's written list (decision 2).
- `DestinationAmbiguous` from a name: every case where the existing declaration is reached through an inline namespace, an
  unnamed namespace or a using-directive, and every case where the destination's own lookup was already ambiguous. DOUBT,
  all of it. MEASURED: in the three indirect reaches of the grid nearly every refused cell is lowercase (the edited
  program parses); the exceptions are an arriving enumerator beside most kinds in the inline reach. These refusals only
  predict use sites. They go, with `ambiguous`, `direct`, `both_callable`, `same_set_member` and `Refusal::Ambiguous`.
- `Unkeyable` for a member of an arriving namespace that introduces no name. MEASURED: with an existing destination
  namespace the plan is refused with `Unkeyable` naming the requires-expression body of `template <class T> void f(T t)
  requires requires { in::k(t); };`, also when the destination has no `k`. PREDICTED cause: the body is a declaration whose
  parent is the namespace; `merge_members` queues it and the kind table of `introductions` answers `Unkeyable`. DOUBT, and
  less: the body puts no name into the namespace and can collide with nothing. It goes. The plan ACCEPTS and does not look
  at the body. The key of `f` is the encoder's: it writes the trailing requires-clause THROUGH the requires-expression
  (PREDICTED: it keeps a requirement stack), with `in::k` under the qualifier unit's rule. A key that cannot be written has
  no value for that one declaration; a plan is never refused for it.

The path (`existing_namespace`, `merge_members`):

- `Clash`, a path component that is a direct non-namespace member (a variable, a class, a namespace ALIAS, a using-declared
  name). CERTAIN: PREDICTED the parser gives `sema_redefinition_different_kind` or the form-kind conflict. Stays.
- `Clash`, a non-namespace seen only through a using-directive or only in an inline namespace (MEASURED refused for
  `namespace o { int d; } namespace acme { using namespace o; } namespace legacy { namespace d { int q; } }`, a valid
  image). DOUBT: PREDICTED the image opens a new namespace `acme::d`. Becomes accept.
- `DestinationAmbiguous`, a namespace seen only through a using-directive. DOUBT: a namespace definition does not reopen
  what a directive shows; PREDICTED the image opens a new namespace and the keys are right. Becomes accept.
- `DestinationAmbiguous`, a namespace found in the INLINE NAMESPACE SET and not as a direct member. CERTAIN in the second
  sense: PREDICTED (`act_on_start_namespace`) the image's definition extends that namespace, so every arriving member is
  `acme::v::sub::q` in the image while its key under the move says `acme::sub::q`. Stays. This is what the kind is for.
- `DestinationAmbiguous`, lookup of the component ambiguous or with several results. Follows the parser: a direct
  namespace member is the one the image reopens (PREDICTED: the current scope is searched first); else as the rows above.
- `DestinationInlineMismatch`, arriving `inline` namespace onto an existing non-inline one. CERTAIN: PREDICTED
  `sema_inline_namespace_mismatch` is an error. Stays. The other direction (arriving non-inline onto an existing inline
  one) is DOUBT: omitting `inline` on a reopening is allowed (PREDICTED a warning). Becomes accept.
- `Unkeyable` for a moving unnamed namespace that meets one at the destination. DOUBT: nothing in either has a key, so
  no key can be wrong. Goes; the line from the stays unit keeps such members out of the arrivals.

Using-declarations (`repeat`, `check_other_scopes`):

- `DifferentTargets`, a using-declaration that repeats one of equal key and names another set, at the destination or in a
  third scope whose qualifier the move rewrites. DOUBT: the image compiles; both declarations have that one key in the
  image too; the key never said what is named. Goes, with `check_other_scopes` and `repeat`'s `outside` (decision 1).

The path rule after the pass, as the parser has it (PREDICTED from `act_on_start_namespace`), for each component:
(1) direct members of the scope named so: a namespace → continue there; anything else, or a using-declared name → `Clash`;
(2) else a namespace of that name in the scope's inline namespace set: if it moves and lands at this very path, nothing is
there; otherwise `DestinationAmbiguous` with that namespace as `existing`; (3) else nothing is there (`Ok(None)`): the image
opens a new namespace. Using-directives are never consulted. In every rule, a declaration that moves away is not existing.

So `DestinationAmbiguous` means after the pass: the landing namespace of a path is not the one the keys name. A refusal of
this kind for a destination NAME that is reached both directly and through an inline namespace or a using-directive came
from the name rule, which is DOUBT in every case and goes; so does the path rule through a directive. Only the inline-set
path stays, and there the names in the compiled code would not be equal (step 0, item 1).

The shape of a reason. Where `new` refuses, the reason carries the kind and BOTH declarations. Today (PREDICTED):
`DestinationCollision`, `DestinationAmbiguous` and `DestinationInlineMismatch` carry `incoming` and `existing`;
`Unkeyable(d)` carries one, and after the pass no collision is reported as `Unkeyable`. `existing` is the declaration that
introduces the name in the scope: the using-declaration when the name comes from one, never its target. Both belong to the
source parse, so the client keys them itself; one without a key is shown by its location. No new field is needed.

## 4. The one pass, in order

On top of c971e5f8818b. The stays unit's new head 121d4b9e2360 comes in by ONE merge.

0. Step 0 (section 5) on the unchanged head, answers into the description of the change.
1. Merge 121d4b9e2360. Take `defined_friend_owner` whole from that side. In `validate_destinations`, before
   `incoming.push(d)`: `if ast.in_anonymous_namespace(d) { continue; }`.
2. `existing()`: keep the three sources (qualified lookup, `lookup_local`, block-scope externs) but keep a candidate only
   if the home of its introducer is the scope. Delete the fields `ambiguous` and `direct`.
3. `verdict` loses its first parameter and both `(false, _)` arms; delete `both_callable`, `same_set_member`,
   `Refusal::Ambiguous`, the `b.ambiguous` shortcut and, if dead after step 2 (PREDICTED), `|| sibling(existing)`.
4. `judge`: two typedef-names of one canonical type are `Redundant` only when both are direct, otherwise `Apart`; a
   typedef-name whose canonical type is the tag beside it is `Apart`.
5. `introductions`: a queued member of a kind that introduces no name has no introductions: the arm that answers
   `Unkeyable` joins the arm that answers nothing (requires-expression bodies and their like; step 0 item 11).
6. `existing_namespace`: the three-step path rule of section 3.
7. `merge_members`: the inline refusal only for an arriving inline namespace onto a non-inline one; none for two unnamed.
8. `repeat`: an equal key is accepted whatever is named. Delete `check_other_scopes`, the `outside` parameter, the
   indexes only they used, and the kind `DifferentTargets` (a public variant: name it in the change's description).
9. The grid (below). Re-pin. An accepted cell whose image parses and whose keys differ or collide is a STOP: report the
   cell; the pair of kinds keeps its refusal as CERTAIN with that cell as its program, and nothing else waits for it.
10. Tests (below) and the spec paragraph (section 7).

No further rule is added in this pass: no check of a use site, no new refusal, no mapping of a key that differs.

The grid under the claim. Its cells get one of these answers, and the oracle asserts each:

- `a`: accepted, image parses → keys under the move equal the image's keys and are distinct. This is the claim.
- `A`: accepted, image has errors → allowed and pinned, so that it cannot change unseen. (Today this is a panic.)
  An uppercase refusal (refused, image has errors) is allowed as before.
- lowercase refusal: refused, image parses → the cell must be in a written list with its class: `two into one` (the
  diagonal redeclarations and the `r` cells) or `parser gap`. Any other lowercase refusal fails the test, in every reach
  and for every refusal code (today only `Clash` is checked against the edited parse).
- the three indirect reaches hold no refusal at all (asserted), and the head of the table counts each code per reach.

A second, small grid for the path, same oracle: an arriving namespace `d` against what `acme` holds under that name
(nothing; a namespace; an inline namespace; a namespace in an inline namespace of `acme`; a namespace through a directive;
a direct variable, namespace alias and using-declared name; a variable in an inline namespace and through a directive).

Pinned answers that turn into accepts (each keeps its program and asserts equal keys against the written-out image):
`an_alias_or_a_used_namespace_is_no_destination` and `a_namespace_reached_through_another_path_does_not_land_here` (the
directive halves), `indirect_overloads_require_distinct_signatures`, `a_class_in_an_inline_namespace_is_not_a_direct_tag`,
`an_unnamed_namespace_allows_distinct_overloads_only`, `clash_outranks_an_earlier_ambiguity` (the clash remains),
`an_inline_typedef_does_not_repeat_a_direct_alias`, and the three tests that expect `different targets`.

Named tests to add: the typedef pairs of step 4 in both orders and the direct pair that stays `Redundant`; `namespace e {
enum class E { n }; } namespace acme { struct E {}; } namespace legacy { using enum e::E; }` accepted (a using-enum
declaration does not bring in the enumeration's own name); a hidden friend and a block-scope extern at the destination
against an arriving declaration of equal signature (both `Clash`); the requires-expression program accepted with the key
of `f` equal to the image's; a refused move of this kind from real code, once its shape is known. The mutant run is repeated over the
changed functions: a survivor in deleted code is gone; one in what remains needs a test or a sentence why it is equivalent.

## 5. Step 0: predicted answers the implementer confirms first

Each on the unchanged head, as a test or a scratch program; the answer decides the named row.

1. `namespace acme { inline namespace v { namespace sub {} } } namespace acme { namespace sub { int q; } }`: the key of
   `q`. Predicted `acme::v::sub::q` (the refusal of the inline-set path stays). If it is `acme::sub::q`, that row is an accept.
2. `namespace o { namespace sub {} int d; } namespace acme { using namespace o; } namespace acme { namespace sub { int q; }
   namespace d { int r; } }`: predicted no error, keys `acme::sub::q` and `acme::d::r`.
3. `namespace acme { inline namespace v { int d; } } namespace acme { namespace d { int r; } }`: predicted no error.
4. `namespace acme { inline namespace d {} } namespace acme { namespace d { int r; } }`: predicted a warning, no error;
   with `inline` on the second and not on the first: predicted an error.
5. `namespace acme { struct S {}; typedef acme::S S; }` and `namespace o { typedef int T; } namespace acme { using o::T;
   typedef int T; }`: predicted no error, and distinct keys for the rows named `S` and `T`.
6. The diagonal cells refused with a parsing image: predicted ONE entity in the image, or two with one key (`two into one`).
7. A move from `acme::v` (inline) to `acme` with `acme::v::n` arriving beside a direct `acme::n` (predicted `Clash`) and
   `acme::v::m` alone (predicted accept): an existing declaration that moves away must not count as existing.
8. `a_repeat_is_checked_before_a_moving_sibling`'s three programs with the refusal switched off: predicted the same
   multiset of keys, shadow rows included, under the move and in the image.
9. `namespace o { void f(int); } namespace acme { using namespace o; } namespace legacy { void f(int) {} } struct X {
   friend void acme::f(int); };`: predicted every key equal after the move, and no row that holds the friend's target.
10. `namespace legacy { struct S { friend void g(S); }; }` with a member list that names only `S`: predicted the key of `g`
    keeps the source path while the image declares `acme::g`. A difference in the neighbouring stays rule; not this pass.
11. `namespace acme {} namespace legacy { template <class T> void f(T t) requires requires { t; }; }`, whole namespace:
    predicted refused today with `Unkeyable` of the body, whatever the requirement holds; after step 5 accepted, the key
    of `f` equal to the image's. The same for a requires-expression in a template head, a concept definition and `bool k =
    requires { 1; };`, for `const int &k = 1;`, a class-type template argument and `bool k = C<int>;` with a concept `C`.

## 6. Decisions

1. `DifferentTargets` goes, with `check_other_scopes` and the `outside` parameter (step 8).
2. The parser-gap cells stay refused and stand on the grid's written list as `parser gap`. That the parser accepts those
   ill-formed programs is reported against the parser, apart from this unit.
3. `two into one` counts as CERTAIN and stays refused, although the edited unit compiles: two entities of the source must
   not become one entity under one key.
4. The claim is the one of section 1. Giving "no value" instead of a differing key for an explicit specialization that
   arrives beside overloads of its template is not part of this pass.
5. Step 0 item 10 (a friend declared only in a listed class) belongs to the rule for members that stay; it is measured here
   and changed elsewhere.

## 7. Spec sentences (`spec/ast.md`, "Merging into an existing namespace")

Replace the indirect paragraph, the refusal table and "the client still checks lookup in the edited unit" by:

> The check compares an arriving declaration with the declarations that are members of its landing namespace itself.
> A declaration that the landing namespace reaches through an inline namespace, an unnamed namespace or a using-directive
> is not compared: it has another key, or none. A member that introduces no name is not compared either.
>
> A plan is refused when two such members would be one entity or cannot be declared together (`Clash`, `Redundant`), when a
> namespace on the path would be opened inside an inline namespace instead of at the path the keys name
> (`DestinationAmbiguous`), and when an arriving inline namespace meets one that is not inline. Each reason names the
> arriving declaration and the one already there.
>
> An accepted plan promises this, and only if the edited unit parses without error: a key under the move that equals a key
> of the edited unit belongs to the same declaration, and no two declarations under the move share a key. Where the edited
> unit binds a name of a declaration's signature, or the template of a specialization, to another entity than the source
> did, that declaration's key differs from the edited unit's. Measured in one program: `template<> void f(int *)` moved
> beside `template<class T> void f(T *)` belongs to that template in the edited unit and keeps, under the move, the key of
> the template it belonged to.
>
> Acceptance does not say that the edited unit is well-formed. The check looks at no use of a name: whether a call, an
> expression or a type name in a body, an initializer or a default argument still means what it meant, what an unqualified
> dependent name finds when instantiated, and which function a class befriends are outside it. A client learns these from
> its own parse of the edited unit.
