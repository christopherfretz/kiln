# Design note: a namespace move that merges into an existing namespace

Sections 3 and 9 are replaced by `wp-6917-merge-claim-note.md`.

Written from a reading of the code, before the rebuild it describes. Statements about what the code answered at that
time are marked PREDICTED (read from the code) or MEASURED (taken from a program that was run). Where a language rule
was not certain the question is a measurement of section 8.

## 0. The ruling in five lines

1. The unit is NOT cut. The check is rebuilt around two closed matches: `introductions(d)` (which names a declaration binds, to
   which entities, through which using-declaration) and `judge(a, b)` (the relation of two introductions of one name).
2. An arriving declaration is judged for EVERY name it introduces (an unscoped enumeration: its name and each enumerator; `using
   enum`: each enumerator and not the enumeration's name; a using-declaration: each named entity), and pair by pair: a target
   that is already in the destination clears that pair only.
3. The error kind follows the reach, not the declaration kind: a pair that inhabits the destination scope gives `Clash` or
   `Redundant`; a name reached through an inline namespace, an unnamed namespace or a using-directive gives
   `DestinationAmbiguous`. `DifferentTargets` (only in the unit on top) is kept for ONE rule, repeated using-declarations.
4. Through every indirect reach, a function or function template beside functions or function templates of a DIFFERENT overload
   signature is accepted (the directive arm the client asked about goes, the unnamed-namespace arm with it). Equal signatures,
   every non-function pair, and a destination PATH found only through a directive or an inline namespace stay refused.
5. Using-declarations of one name with one key under the move are ONE repeated introduction: accepted iff the arriving one's set
   (at its point of declaration) equals the set of one of them, else `DifferentTargets`; checked before anything else, in the
   destination and in any third scope (section 9). The two units' destination logic becomes one piece. The qualifier under a
   member-list move and the route key are NOT this unit's (section 5).

## 1. The model: what a declaration introduces

An introduction is `(name, entity, via)`: `name` is bound in the scope the declaration inhabits; `entity` is the canonical
declaration the name denotes with using-shadows stripped; `via` is the using-declaration or using-enum-declaration when the name
is brought by one, else none. A direct introduction (`via` none) declares the entity; a `via` introduction, a typedef-name and a
namespace alias only NAME something that exists apart from them.

What the tree holds (read): the namespace lookup table already has this shape. `register_name` enters a declaration under its
name in its context and again in the enclosing table when the context is an unscoped enumeration or an inline namespace; `Using`
and `UsingEnum` declarations are not registered, their shadows are, under the target's name; a `UsingEnum` declaration carries
the ENUMERATION's name and one shadow per enumerator; a `UsingDirective` has the empty name. So the existing side of a pair
comes from the lookup, and only the arriving side needs `introductions`. The head asks the lookup for ONE name per arriving
declaration (its own, or the first enumerator of an unnamed enumeration): that is the root of the enumeration faults.

| Declaration at namespace scope | Names it introduces | Bound to (class for `judge`) |
|---|---|---|
| function; friend function a class defines or declares | its name | the function (Callable) |
| function template | its name | the template (Callable) |
| variable; each structured binding; each member of an anonymous union | its name | Value |
| variable template | its name | Other |
| named class (also by a friend declaration) | its name | Tag |
| class template | its name | Other |
| unnamed class | nothing (its typedef or its variable introduces a name) | |
| `typedef` / alias-declaration | its name | TypedefName(canonical type) |
| alias template; concept | its name | Other |
| namespace alias | its name | NamespaceName(the namespace) |
| namespace | nothing here: the path merge decides (`existing_namespace`) | |
| unscoped enumeration, named | its name AND each enumerator | Tag; Value each |
| unscoped enumeration, unnamed | each enumerator | Value each |
| scoped or opaque enumeration | its name only | Tag |
| `using enum E;` | each enumerator of `E`, through the shadow; NOT `E` | Value each, `via` set |
| using-declaration | per shadow: the shadow's name | class of the stripped target, `via` set |
| using-directive (also the implicit one of an unnamed namespace) | nothing; it changes reach | |
| deduction guide | nothing (found only for its template, moves with it) | |
| explicit / partial specialization | nothing (not an arrival of its own, as at the head) | |
| `extern "C" { ... }`, `export { ... }` | nothing; their members introduce as themselves | |
| a using-shadow, an enumerator, on its own | nothing: its owner enumerates it | |
| `static_assert`, empty declaration, file-scope asm, `consteval` block | nothing | |
| kinds that cannot inhabit a namespace (pack and unresolved using forms, members, parameters) | `Unkeyable(d)`: one grouped arm, fail closed | |

Language rules behind the rows. [dcl.enum]: an enumerator of an unscoped enumeration is also declared in the scope that contains
the enumeration. [enum.udecl]: a using-enum-declaration behaves as a using-declaration for each enumerator and does not
introduce the enumeration's name. [namespace.udecl]: a using-declarator names every declaration its lookup finds, so one
using-declaration can bind one name to several entities. The Tag class is exactly the non-template classes and enumerations: a
typedef-name, a class template and a variable template get no hiding rule ([basic.scope.scope], [class.name]).

Two entities are the same by the canonical declaration, or by C language linkage (such a key has no parent, so `acme::f` and
`legacy::f` declared `extern "C"` are one entity before the move; whether the tree holds one chain is step-0 question 3).

## 2. The rule for two introductions of one name

`judge(a, b)` answers one of four relations and never looks at reach.

| a, b | Relation | In the edited unit |
|---|---|---|
| same entity | Same | well-formed: a using-declaration beside the entity it names, two using-declarations of it, or one entity (two with ONE key: section 9 decides first) |
| two typedef-names, both direct, one canonical type | Redundant | well-formed redeclaration; one key, or a kind byte that vanishes |
| two namespace aliases of one namespace | Redundant | well-formed redeclaration, one key |
| Callable, Callable, overload signatures differ under the move | Apart | overloads; keys differ because the signature is in the key |
| Tag beside Callable or Value, either side, direct or `via` | Apart | well-formed: they do not correspond ([basic.scope.scope]); kind bytes differ |
| every other pair | Compete | ill-formed, or two entities become one |

Compete includes, on purpose: two functions of one overload signature (also when both are brought by using-declarations, which
[namespace.udecl] allows: kiln refuses, the name would be uncallable); two variables, two classes, two enumerators (also `extern
int v;` on both sides and `struct S;` on both sides, where the edited unit is a well-formed redeclaration: two entities of the
parse would become one and share a key); a class template, variable template, alias template, concept or typedef-name beside
anything of another entity; a typedef-name beside the tag it names and a using-declaration of a typedef beside a typedef of the
same type (I am not sure the second is ill-formed; both stay refused, nobody needs them).

The principle for `Redundant` against `Clash`: `Redundant` is answered only for two direct typedef-names of one type and two
namespace aliases of one namespace: neither declares an entity of its own, so dropping the arriving declaration loses nothing,
but they have one key and no set to compare. Everything else that competes is `Clash`. The overload signature is
`encode_overload_signature` under the move; a function and a template never have equal ones.

Where a well-formed edited unit could still give one key or a different key, and what happens:

| Combination | Answer |
|---|---|
| `extern "C"` function or variable on both sides | one entity before the move: Same, accepted (pinned today) |
| internal linkage on either side | judged by the same table; such entities have no key to collide |
| constrained overloads | the head's requires-clause and a trailing one are in the signature: Apart |
| a signature that holds a lookup result of the destination (`decltype(acme::g(t))`) | accepted; that declaration's key differs in the edited unit (pinned today); the client sees a different row, never an equal one |
| a member arriving in an inline namespace beside a member of the enclosing namespace | not judged (section 3); keys differ by parent |
| two using-declarations whose keys are or become equal | one repeated introduction: equal sets or `DifferentTargets` (section 9) |

Precedence when several pairs of one arriving declaration refuse: `Clash`, then `Redundant`, then `DestinationAmbiguous`; within
a kind the first pair in (introduction order, lookup order).

## 3. The reach

Existing introductions of a name `n` at landing scope `S` are, as at the head: what `lookup_ns_qualified(S, n, All)` finds, the
local table of `S` (hidden friends), and the block-scope `extern` declarations that belong to `S`. An existing introduction is
DIRECT when its introducer (the using-declaration if `via`, else the entity) inhabits `S`, where an enumerator of an unscoped
enumeration inhabits the enumeration's namespace and an enumerator of a scoped enumeration does not (keep the head's `home`,
with the scoped test; it gets a kill test, section 6). Everything else the lookup returns is INDIRECT: a member of an inline
namespace of `S` at any depth, a member of the unnamed namespace, or a member of a namespace nominated by a using-directive. By
[namespace.qual] the lookup reaches the last two only when `S` has no direct or inline introduction of `n`; names it does not
return are not judged.

Dropped before judging (the sibling rule, one sentence): an existing introduction whose introducer or entity is a member of the
arriving declaration's own source scope and moves is not existing, it is another arrival, and arrivals from one scope coexisted
in the parse.

| Reach of b | Same | Apart, both Callable | Apart, Tag beside value | Redundant | Compete |
|---|---|---|---|---|---|
| direct | accepted | accepted | accepted | `Redundant` | `Clash` |
| indirect | accepted | accepted | `DestinationAmbiguous` | `DestinationAmbiguous` | `DestinationAmbiguous` |

Two details. For an INDIRECT b, Same is decided on the set: b is dropped when its entity is among the entities the arriving
declaration introduces under `n` (the same entity by two routes is one lookup result). For a DIRECT b, Same is decided pair by
pair: the other targets of an arriving using-declaration are still judged against b. I am not sure that a class in an inline
namespace is hidden by a function of the enclosing namespace in qualified lookup ([basic.lookup.qual], the discard rule of name
lookup): that cell stays refused and needs no measurement unless somebody wants it accepted. A lookup that is already
`Ambiguous` in the parse stays `DestinationAmbiguous`.

### The directive arm (the client's request): GO for functions and function templates

The arm refused a function arriving where the destination sees a function of that name only through a using-directive, whatever
the signatures. Ruling: with a different overload signature it is accepted, for a written directive and for the unnamed
namespace alike (one mechanism in [namespace.qual]); a named inline namespace already had this answer. With an equal signature,
and for every non-function pair, it stays `DestinationAmbiguous`.

Why the client's argument holds. The arriving function is a direct member with its own key; the directive-visible function keeps
its key; an unqualified declaration in the destination never redeclares what a directive shows ([namespace.udir]), so the edited
unit declares nothing twice (PREDICTED for kiln's own parse, step-0 question 2). What changes is the result of the qualified
name `acme::f` elsewhere, and the unit already accepts that class for direct overloads and documents it
(`a_signature_that_finds_the_merged_set_changes_its_key`).

What I tried against it, strongest first:

1. A using-declaration elsewhere: `namespace p { using acme::f; }`. Before, it names `o::f(char)`; after, only the arrived
   `acme::f(int)`: the direct member HIDES the directive set, a removal that direct overload merges never cause. The `Using` key
   is equal; the shadow's key of the parse has no equal in the edited unit. That is a difference the client sees, not a false
   equal. With a second `using legacy::f;` beside it the two using keys become equal with different sets; direct merges do that
   too (section 9, third scope).
2. A friend by qualified name with an EQUAL signature: `namespace o { void f(int); } namespace acme { using namespace o; }
   namespace legacy { void f(int) {} } struct X { friend void acme::f(int); };`. The friend is `o::f` before and the arrived
   function after, the edited unit can compile, and I found no key that records it. This is why the equal-signature case stays
   refused. With a different signature the friend declaration no longer matches and the edited unit has an error.
3. `decltype(acme::f(t))` in a template signature: that key differs (fails closed). Calls, default arguments, initializers, a
   constant that sizes an array: the callee can change with both programs valid, each with a twin in the accepted
   direct-overload class. Argument-dependent lookup ignores using-directives of associated namespaces.

What must stay refused: a destination path component that the lookup finds only through a using-directive or an inline
namespace, unless that very namespace lands there (`existing_namespace`, unchanged): the members would land in another namespace
than the edited text names, and every key under the move would carry the wrong parent.

### The moving side

A moving inline or unnamed namespace merges or lands as the head does (inline mismatch refused; two unnamed namespaces
`Unkeyable`). A member that arrives in an inline namespace is judged against what qualified lookup finds in THAT namespace and
not against the enclosing one; a moving using-directive introduces no name and is not judged. Both are stated limits (the edited
unit declares nothing twice and keys differ by parent, PREDICTED; one accepted test each pins it); the mirror check is a later
unit by need, not this pass.

## 4. The shape of the code

In `identity/movement.rs`, on top of the head, new commits only (no rebase, no amend).

```
struct Introduction { name, entity, found /* shadow or entity */, via: Option<DeclId>, class: Bound }
enum Bound { Callable, Value, Tag, TypedefName, NamespaceName, Other }
enum Relation { Same, Redundant, Apart, Compete }

fn introductions(&self, d) -> Result<Vec<Introduction>, DeclMoveError>  // match on DeclKind, table of section 1
fn bound(&self, entity) -> Result<Bound, DeclMoveError>                 // match on DeclKind of the entity
fn existing(&self, scope, name, arriving: &[Introduction])
      -> Result<Vec<(Introduction, bool /* direct */)>, DeclMoveError>  // lookup + local + blocks, sibling rule
fn judge(&self, a, b) -> Result<Relation, DeclMoveError>                // match on (Bound, Bound), table of section 2
fn verdict(direct: bool, r: Relation, both_callable: bool) -> Option<error kind>   // table of section 3
```

`check_destination_name` becomes: the repeated rule of section 9 first; then, for each introduction of the arriving declaration,
for each existing introduction of its name, `verdict(direct, judge(a, b))`, keeping the worst by the precedence of section 2.
Requirements a review checks by reading:

- the three matches name every variant; no `_ =>`, no `matches!` with a fallback that decides an answer; a new `DeclKind` must fail to
  compile here;
- no branch outside `introductions` asks for the kind of the ARRIVING declaration, and no branch outside `verdict` asks for reach;
- the name of a `via` introduction is read from the shadow, never from the `Using` or `UsingEnum` declaration.

What disappears: `occupied_decl` (first enumerator), `Arrival` and its `entities.is_empty()` branch (a using-declaration without
shadows introduces nothing: no branch), `repeats` with its open match, `tag_and_value` with its template test (the Tag class is
decided in `bound`), `overloadable`, `inline_member`, and the early return of `check_candidate` once one target matches. What
stays as it is: `validate_destinations`, `namespace_members`, `merge_members`, `check_destination`, `existing_namespace`, the
block-extern index, `home`, the stays code.

Too large for this pass, and how it fails closed: the mirror reach of the moving side (accepted, stated, pinned); a typedef-name
beside its own tag and the using-plus-typedef pair (`Clash`); bindings or anonymous-union members if step-0 question 5 shows
their names are not in the namespace table (`Unkeyable` when one moves into an existing namespace); section 5's qualifier.

## 5. The using-declaration's qualifier and the route key: not this unit

The qualifier. `step_nns` places the namespace a using-declaration's qualifier ends in by that NAMESPACE's own selection, so the
key follows the namespace and not the declaration the using-declaration names. MEASURED: `namespace legacy { int k;
struct B {}; } namespace acme2 { using legacy::k; }`, `legacy` moved and `k` stays, gives the qualifier `acme` where the edited
unit has `legacy`; `namespace legacy { enum { A }; } namespace acme { using legacy::A; }` with the enumeration listed keeps
`legacy` where the edited unit has `acme`. Both are a false "different", on the base as well. The rule that cures it:

| Case | Parent in the key | Qualifier in the key |
|---|---|---|
| the using-declaration moves, its target stays | destination | where the target's namespace stays |
| the target moves, the using-declaration stays | unchanged | the target's landing scope |
| both move | destination | the target's landing scope |
| the target is reached through a directive or inline namespace of the nominated namespace | by its own selection | the nominated namespace's own placement (as today) |
| the named set splits (some targets move, some stay) | | `Unkeyable(using)`: the edit needs two declarations |

The terminal namespace of the qualifier is written at the placement of the declaration the lookup FOUND in it (the member, or
the using-declaration that inhabits it). The cure belongs in `identity.rs` (`step_using_scope` / `step_nns`, through the
placement override that `Work::Ent` already carries): about forty lines and eight key pairs, a package of its own, because it
changes keys of the stays unit that is not under review here. It lands after this unit, and the repeated rule of section 9 must
then hold for the member-list form too (it is written on keys, so it follows; the package adds the test).

The route key. MEASURED: when a listed using-declaration arrives in a destination that reached its target through a
directive, the `found_key` of a lookup candidate is the target in the parse under the move and the arrived using-declaration's
shadow in the edited unit; `decl_key` agrees. This is not a key defect: `found_key` is the route the parse took, and an arrival
can become the route, the same class as every lookup change the client checks. Ruling: no code; one spec sentence with the
measured example ("compare entities by `decl_key`"). The open draft for it is closed with that sentence.

## 6. Tests

(a) API rows in `tests/decl_identity_move/merge.rs`, both move forms where a list is possible, compat 22 and 19. One accepted
program per accepted cell of the tables of sections 2 and 3 through `moves_to` (keys under the plan equal the keys of the
written-out edited program), one refused program per refusal kind per row. The pairs a review will start from, all PREDICTED:

| Program (move `legacy` to `acme`) | Head | Ruling |
|---|---|---|
| `o { using acme::f; using b::f; }`, `legacy { using o::f; }`, `acme` and `b` each `f(int)` | accepted (MEASURED) | `Clash` |
| `acme { int A; }`, `legacy { enum E { A }; }` | accepted (MEASURED) | `Clash` |
| `acme { int B; }`, `legacy { enum { A, B }; }` | accepted (MEASURED) | `Clash` |
| `acme { using enum o::E2; }`, `legacy { using enum o::E1; }`, both have `A` | accepted (MEASURED) | `Clash` |
| `acme { int A; }`, `legacy { using enum o::E1; }` | accepted (MEASURED) | `Clash` |
| `acme { int E; }`, `legacy { using enum o::E; }` | `Clash` (MEASURED) | accepted |
| `acme { using enum o::E; }`, `legacy { using enum o::E; }` | accepted | accepted (one set) |
| `acme { void f(); }`, `legacy { enum E { f }; }` | accepted | `Clash` |
| `acme { struct A {}; }`, `legacy { enum E { A }; }` | accepted | accepted |
| `acme { using namespace o; }`, `o::f(char)`, `legacy { void f(int) {} }` | `DestinationAmbiguous` | accepted |
| the same with `o::f(int)` | `DestinationAmbiguous` | `DestinationAmbiguous` |
| `acme { namespace { void f(char); } }`, `legacy { void f(int) {} }` | `DestinationAmbiguous` | accepted |
| `acme { using namespace o; }`, `o::x`, `legacy { int x; }` | `Clash` | `DestinationAmbiguous` |
| `acme { inline namespace v { struct S {}; } }`, `legacy { struct S {}; }` or `void S();` | `Clash` | `DestinationAmbiguous` |
| `acme { namespace { int x; } }`, `legacy { int x; }` (also class, enumerator) | `Clash` | `DestinationAmbiguous` |
| `acme { inline namespace v { typedef int T; } }`, `legacy { using T = int; }` | `Clash` | `DestinationAmbiguous` |
| `legacy { enum class E { A }; inline int A = 1; }`, `acme { using enum legacy::E; }` | `Clash` (MEASURED) | `Clash` (kill test of the scoped test in `home`) |
| `p { using acme::f; using legacy::f; }` with `acme::f(char)`, `legacy::f(int)` | accepted | `DifferentTargets` |
| `inline int g()` both sides; `extern int v;` both sides; `struct S;` both sides | `Clash` (MEASURED) | `Clash` |

(b) A generated grid, one test file `tests/decl_identity_move/grid.rs`. Three axes: the arriving kind and the destination kind,
each from one table of about twenty snippets over the name `n` (function `(int)`, function `(char)`, function template,
variable, variable template, class, class template, typedef, alias of another type, alias template, concept, namespace alias,
named unscoped enumeration with enumerator `n`, unnamed enumeration with second enumerator `n`, scoped enumeration `n`,
using-declaration of an outside function `(int)`, of an outside function `(char)`, of an outside variable, of an outside class,
`using enum` with enumerator `n`); the reach of the destination snippet (direct, named inline namespace, unnamed namespace,
using-directive). A cell's program is `prelude + "namespace acme {" + reach(dest) + "} namespace " + SRC + " {" + arriving +
"}"`. The edited program is produced mechanically: the SAME generator called with `SRC = "acme"`; no text is rewritten. Oracle
per cell:

- accepted: kiln parses the edited program with no error, the keys under the plan equal the edited program's keys, and no two
  declarations share a key (the `moves_to` comparison);
- refused: if kiln parses the edited program without error, the cell must be `Redundant`, `DifferentTargets`,
  `DestinationAmbiguous`, or one of a WRITTEN list of `Clash` cells with its reason (two entities would become one; a kind pair
  kept refused in section 2). A `Clash` cell outside that list whose edited program parses fails the test;
- every cell: if the edited program has an error, the answer must be a refusal;
- the whole answer table is printed in a fixed text form and compared with a pinned file, so a changed answer is a visible line
  in a diff.

Size: about 20 x 20 x 4 = 1,600 cells, two small parses each, at compat 22 in the namespace form; the member-list form on the
direct reach only; compat 19 on the diagonal. It needs a parse helper that returns the error count instead of asserting on it.
Measure the run time first (step-0 question 9); over about a minute, cut the indirect reaches to Callable, Value and Tag kinds.

(c) Mutants, each killed by a named row of (a):

| Mutant | Killed by |
|---|---|
| `introductions`: unscoped enumeration without its enumerators / without its name | `int A` beside `enum E { A }`; `struct E` beside `enum E { A }` both sides |
| `introductions`: unnamed enumeration, first enumerator only | `int B` beside `enum { A, B }` |
| `introductions`: `using enum` also introduces `E` / drops the enumerators | `int E` beside `using enum o::E`; `int A` beside it |
| `judge`: Same for any equal target clears the declaration | the two-target using-declaration row |
| repeated rule: keys not compared / subset counts as equal / only lookup-found ones compared | section 9 rows 7, 3 and 4, 6 |
| `judge`: Tag beside value not Apart / class template counted as Tag | class beside function accepted; class template beside function `Clash` |
| `judge`: signatures not compared | `f(int)` beside `f(int)` `Clash`; beside `f(char)` accepted |
| `judge`: typedef types / alias targets not compared | the two existing `redundant` / `clash` typedef and alias rows |
| `verdict`: indirect treated as direct or the reverse | inline `f(char)` accepted with keys; inline class `DestinationAmbiguous` |
| `verdict`: indirect Callable pair with equal signature accepted | directive `o::f(int)` row |
| `existing`: sibling rule removed / widened to scoped enumerators | the sibling rows pinned today; the scoped-enumeration row |
| `existing`: indirect Same decided per pair | `using acme::f` where `acme` sees two functions through directives (accepted today) |
| repeated rule not run before the sibling rule / not run in a third scope | section 9 rows 2, 8 |

The grouped `Unkeyable` arm of `introductions` has no test (no program reaches it); a mutant there is not a finding, and the
review notes should say so.

(d) Answers that change against the head: the rows of table (a) whose two columns differ, plus every pinned non-direct `clash`
string in `merge.rs` (unnamed-namespace variable, class and enumerator; class in an inline namespace beside a class or a
function; inline typedef beside an alias; directive-visible variable), which become `ambiguous`. The tests at `merge.rs` near
lines 273 (enumerator beside a variable, accepted) and 386 to 390 (directive function, ambiguous) flip. Nothing else should
change; a further changed answer in the pinned suite is a defect of the rebuild until explained in the PR text.

## 7. The spec paragraphs to rewrite (outline)

In `spec/ast.md`, the paragraph "Merging into an existing namespace". Kiln's rule, then examples marked as measured; no list
that claims to be complete; no sentence about what other compilers accept.

1. What is judged: each name an arriving declaration introduces (the table of section 1 as prose with one measured example per
   row that has a test), against what qualified lookup of that name finds in the landing scope.
2. The relation of two introductions (section 2's table), then the three kinds by ONE rule each: `Redundant` (two typedef-names
   of one type, two aliases of one namespace), `Clash` (the pair inhabits the landing scope and competes),
   `DestinationAmbiguous` (the name is reached another way). The sentence that `Redundant` is answered for two direct
   introductions with one key is deleted; the measured programs of two functions, two variables and two classes stand as `Clash`
   examples.
3. Delete: the bullet that an unnamed enumeration competes by its first enumerator; the bullet that kiln accepts `enum E { A };`
   beside `int A;` although the edited unit is ill-formed; the directive bullet in its present form.
4. Indirect reach: the accepted function case and the refused cases, each with its measured program; the destination path rule
   unchanged.
5. Refused although the edited unit can be well-formed: written as examples that were run ("for example"), each with the advice
   (drop the arriving declaration, or rename).
6. Repeated using-declarations: section 9's rule on sets, with its programs; delete the sentences about "the last one", "the one
   declared first" and "the functions that call `h` are equal".
7. "The client still checks lookup": keep; add the unqualified call in a moved function that finds an overload of the
   destination (section 9's measured program), the using-declaration elsewhere that names another function after the edit, the
   arrival in an inline namespace, the moving directive, and the route sentence of section 5.

## 8. Step 0: measure before building

Each answer goes into the PR text with the program.

1. The third scope. `namespace acme { void f(char); } namespace legacy { void f(int); } namespace p { using acme::f; using
   legacy::f; }`, namespace form: the answer and the `declaration_key` of both using-declarations under the move. Equal: the
   repeated rule runs in every scope (section 9). Different: it stays a destination rule; say what differs. Also: does each
   `Using` keep its own shadow list after a later equal one, and through which of them does a later lookup find each entity?
2. Kiln's own parse of the indirect shapes: `namespace o { void f(char); } namespace acme { using namespace o; void f(int) {}
   }`, the same with an unnamed and with an inline namespace, and `inline namespace v { struct X {}; } struct X {};`, `namespace
   { int x; } int x;` inside `acme`. No error and distinct keys: section 3 stands. An error in a function shape: that reach
   keeps its refusal and the grid says why.
3. C language linkage: are `namespace acme { extern "C" int f(); }` and the same in `legacy` one redeclaration chain? One chain:
   Same follows from the canonical declaration. Two: `judge` gets one arm (both C language linkage, equal names) and a key test.
4. What `lookup_ns_qualified` and `lookup_local` return in `acme` for a member of an inline namespace, an enumerator of an
   unnamed enumeration and a hidden friend, and what `home` answers for each. Decides whether `existing` needs the local table
   beyond hidden friends.
5. Which declarations validation visits and under which names the table holds them: a using-shadow, an enumerator, a structured
   binding (`auto [a, b] = s;`), a member of `static union { int u; };`, a deduction guide. In the table: rows as ruled. Not in
   the table: the kind is `Unkeyable` when it moves into an existing namespace.
6. `using o::a, o::b;`: one `Using` declaration per declarator or one for both? Either way the name comes from the shadow; the
   answer decides what "one using-declaration's set" is there.
7. Are block-scope using-declarations keyed (`void h() { using acme::f; using legacy::f; }`)? Keyed: the repeated rule covers
   them through the index; add the row.
8. `namespace o { void f(int); } namespace acme { using namespace o; } struct X { friend void acme::f(int); };`: does kiln
   accept it, which function is the friend, does any row carry that target? Changes nothing in this pass (equal signatures stay
   refused); it says whether that refusal could go later.
9. The grid's run time in the test profile, before it is cut or kept whole.

Question for the client, not a measurement: does it treat `Redundant` as "drop the arriving declaration and go on"? If it treats
every refusal alike, the kind is only documentation.

## 9. Repeated using-declarations (the unit on top): one piece with this one

The set. A using-declaration names what lookup found where it is written ([namespace.udecl]): its set is the stripped targets of
ITS OWN shadows. A declaration added to the nominated namespace later is not in it, so two using-declarations with the same
text, and the same key, can name different sets (MEASURED).

The rule. A using-declaration that arrives in a scope where using-declarations of the same name already stand with an equal
`declaration_key` under the move is a repeat of them. It is accepted iff its set equals, as a set of entities, the set of AT
LEAST ONE of those; then nothing else is judged for it (its twin already stands beside everything in that scope). Otherwise
`DestinationCollision { kind: DifferentTargets }`; a subset is not equal, in either direction. Using-declarations that arrive
together are not compared with each other. With a different key (another qualifier) it is no repeat: its targets are judged pair
by pair like any `via` introduction. Two `using enum` of one enumeration always name one set: accepted.

Why "at least one" and not "the last one". PREDICTED (`using_shadow(h, target, prev)`): a later lookup finds each ENTITY through
the last using-declaration that names it, so one lookup can return several equal using-declarations and can miss an earlier one
entirely. With a twin in the scope the arrival adds no entity to the name and every row it has exists there already.

Order in `check_destination_name`, and why it is ONE piece: (1) the repeated rule, on declarations, against an index of
using-declarations by (scope, name) built beside the block-extern index (the lookup can miss a twin); (2) the sibling rule; (3)
the pair judgment. The measured fault of the unit on top is a wrong order (the sibling return ran first). So the unit on top is
not merged forward onto the rebuilt check: its rule is built in this pass as step (1) (`same_set`, the index, the kind: about
forty lines), its tests and spec text come over with the changes below, and its PR is closed or reduced to what is left. In a
third scope the rule runs for a using-declaration whose key the move CHANGES into the key of one that stands there (question 1).

`existing` in an error: for `DifferentTargets`, the last declared using-declaration of that key in the scope; for
`DestinationAmbiguous`, one of the declarations in the way, and the spec promises no more than membership (the sibling rule has
removed the arriving declaration before, so the sort key that prefers "not incoming" is deleted, not tested).

Unqualified calls in moved functions: CONFIRMED as the client's to compare, not a refusal. An accepted move can change what an
unqualified name inside a moved function finds (overloads the destination declares or brings in, its enclosing scopes).
MEASURED: `namespace o { int h(long) { return 1; } } namespace acme { using o::h; int h(int) { return 2; } } namespace legacy {
using o::h; int f() { return h(1); } }` is accepted and `f` returns another value. Kiln's promise is about keys of declarations;
the function's row shows the new callee. The same argument decides the directive arm in section 3.

Rows (move `legacy` to `acme`; "top" is the answer at the head of the unit on top):

| # | Program | Top | Ruling |
|---|---|---|---|
| 1 | `using o::h;` in both, nothing declared between | accepted | accepted, keys equal |
| 2 | `legacy { h(int) }`, `p { using legacy::h; }`, `acme { using p::h; }`, `o { h(long) }`, `p { using o::h; }`, `legacy { using p::h; }` | accepted (MEASURED) | `DifferentTargets` |
| 3 | `legacy { h(int) }`, `acme { using legacy::h; }`, `legacy { h(long) }`, `legacy { using legacy::h; }` | accepted (MEASURED) | `DifferentTargets` |
| 4 | arriving set `{a}` beside one `{a, b}` | `DifferentTargets` | `DifferentTargets` (subset) |
| 5 | two equal-key ones in `acme` with sets `{a}`, `{a, b}`; arriving `{a, b}` | `DifferentTargets` (MEASURED) | accepted |
| 6 | the same, arriving `{a}` (its twin is the one a lookup no longer returns) | PREDICTED refused | accepted |
| 7 | `acme { using p::h; }`, `legacy { using o::h; }`, one entity, two qualifiers | accepted | accepted (not repeats) |
| 8 | third scope `p { using acme::f; using legacy::f; }` | accepted (PREDICTED) | `DifferentTargets` |
| 9 | the measured program of the paragraph above | accepted (MEASURED) | accepted; its outcome pair expects a different function row |

In the grid, the kind "using-declaration of an outside function" gets a second form whose prelude declares a further overload in
the nominated namespace between the two using-declarations; rows 1 and 4 are then cells of the diagonal.
