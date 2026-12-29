# Second design ruling for the stays unit: which friends are patterns, the unnamed-namespace refusal, the nesting grid

## 0. The ruling in five lines

1. The model (PART / BOUND / CARRIED) stands. The predicate was stated on the wrong thing: twice it asked "what kind of
   specialization is the class", and the tie depends on WHERE THE TEXT of the friend definition is and on WHO WROTE IT.
2. A defined friend is BOUND iff (a) its definition's text lies inside a declaration with a non-empty template parameter list,
   at any depth (`template<>` is not one), or (b) the declaration was produced by instantiation. Otherwise it is CARRIED.
3. On the tree this is one walk with three moves: a plain member goes to its SEMANTIC parent; an explicit specialization goes to
   the LEXICAL context of its definition; a class produced by instantiation ends the walk with BOUND. The template test comes
   first at every step. The match on `SpecKind` names every variant, so no kind can be dropped without a compile error.
4. The refusal for friends in an unnamed namespace GOES, for every form of definition. Nothing in an unnamed namespace has a key
   or a destination path; the base's refusal was a side effect of `namespace_path` and depended on whether a defaulted
   function had been used.
5. The test is a generated grid whose expected tie comes from the program TEXT (rule 2a), not from the tree, and whose oracle is
   one comparison for every cell: the sorted keys under the move equal the sorted keys of the generated lifted program.

## 1. Why the last two walks failed

Read from the stays unit's head `8f44ff482c49` and from the unit on top at `46bb4af093a4`. Nothing was built or run. Every
statement about what the code answers is PREDICTED (read) unless it says MEASURED (a review round's repro). The code is in
`crates/kiln_sema/src/bmi_ast/inst/identity/movement.rs`; the tree accessors in `crates/kiln_ast/src/templates.rs`.

The first walk asked `spec_info` on the semantic chain: an explicit specialization at namespace scope was BOUND (wrong). The
second walk stops at the first `ExplicitSpecialization` with CARRIED: right at namespace scope, wrong when the specialization is
written in the body of a class template (MEASURED: `template<class T> struct C { template<class U> struct M {}; template<>
struct M<int> { friend int g(M) { return 1; } }; };`, `new([g])` moves `g`'s key to `acme`). Both read a property of the class
ENTITY. The standard's rule is about text: a templated entity is a template, or an entity defined in or a member of a templated
entity ([temp.pre]); an explicit specialization is not a template ([temp.expl.spec]), so it is templated only when it stands in
one. Each specialization of a templated class declares its own friend ([temp.friend], [temp.inst]); such a declaration is
written by nobody, so no edit places it.

## 2. How the tree records the forms (read; step 0 confirms the marked rows)

| Form | What the tree holds |
|---|---|
| class template; partial specialization | pattern record: `described_template` is some; partial: `partial_spec_info` is some |
| member class of either, in the body or `template<class T> struct A<T>::B {...}` | no template link; `ctx` is the pattern record; the out-of-line definition's `lexical_ctx` is a namespace |
| explicit specialization at namespace scope | `spec_info.kind == ExplicitSpecialization`; `lexical_ctx` is where it first became explicit (`declare_spec_in`): a namespace |
| explicit specialization written in a class body | the same kind; `lexical_ctx` is that class; `ctx` too |
| the same after its class is instantiated (`A<char>::M<int>`) | kind `ExplicitSpecialization`, `from` is the pattern's specialization (`class_scope_specialization_pattern`); created by `member_explicit_class_spec` inside the instantiated class: `lexical_ctx` is `A<char>` (step 0) |
| implicit instantiation `A<int>`; `template struct A<int>;`; `extern template struct A<int>;` | `spec_info.kind` is `ImplicitInstantiation`, `ExplicitInstantiationDefinition`, `...Declaration`; the directive is a further redeclaration, the kind is on the first |
| member class of an instantiation | `member_spec_info` on the FIRST declaration (`member_of_spec`), kind `ImplicitInstantiation` or an explicit-instantiation kind |
| `template<> struct A<int>::B {...}` | the first declaration is the generated member, its member kind becomes `ExplicitSpecialization`; the written definition is a later redeclaration whose `lexical_ctx` is a namespace (step 0) |
| `template<> template<class U> struct A<int>::M {...}` | a class template: `described_template` is some; which member kind its record carries I could not read (step 0) |
| `struct O<char>::I<int>::N {...};` (member of an instantiated class-scope specialization, defined at namespace scope) | member kind stays an instantiation kind; `Ast::has_written_out_of_class_member_def` is true |
| instantiated friend with a body | a declaration with `lexical_ctx` = the instantiated class and a member link to the pattern friend (`friend_definition`): `instantiated_from` is some; the body arrives at first use |
| instantiated friend, `= default` or `= delete` | NO link to the pattern (`friend_definition` returns when the pattern has no body); only the class says it is generated |
| local class (function, function template, generic lambda, a lambda in a default member initializer) | a friend cannot be DEFINED there ([class.friend]); whether kiln rejects it is step 0 |

## 3. The walk

`defined_friend_owner` keeps its name, signature and its first half (the `owner`: the class whose body holds a written
definition, else `instantiated_friend_definition` gives BOUND). Its loop becomes:

```
let mut c = owner;                                   // the record whose body holds the friend definition
for _ in 0..MAX_DEPTH {
    if payload(c) != Record { break; }               // left the classes: no template around the text
    let first = ast.first(c);
    let def = ast.definition(c).unwrap_or(c);        // the declaration that holds the body
    // (T) a template: a class template's pattern or a partial specialization
    if ast.described_template(first).is_some() || ast.partial_spec_info(first).is_some() { return Bound; }
    let kind = ast.spec_info(first).map(kind).or_else(|| ast.member_spec_info(first).map(kind));
    c = match kind {
        None => ast.semantic_parent(def)?,                                    // (M) a member: the class it is a member of
        Some(ExplicitSpecialization) => ast.decls.lexical_ctx(def)?,          // (X) written text: the scope it stands in
        Some(Undeclared | ImplicitInstantiation | ExplicitInstantiationDeclaration | ExplicitInstantiationDefinition) =>
            return Bound,                                                     // (G) produced by instantiation
    };
}
Carried
```

(`?` here means: leave the loop, CARRIED, as the head does.) Why each move is right:

- (T) first. [temp.pre]: a template is templated whatever surrounds it. Also decides `template<> template<class U> struct
  A<int>::M`, whatever its member kind is. Checked on the first declaration only (as the head; step 0 item 1d).
- (M) semantic. A member of a templated class is templated wherever its definition is written: `template<class T> struct
  A<T>::B {...}` has a namespace as lexical context and the pattern as semantic parent.
- (X) lexical, of the DEFINITION. An explicit specialization is written text and no template. Its semantic parent says what
  it specializes (possibly an instantiation, `A<int>`), not where it stands. In a namespace: the loop ends, CARRIED. In a class
  body: that class decides (a class template: BOUND; a plain class: on to its parent; an instantiated class `A<char>`: (G)).
- (G) ends. A class produced by instantiation holds only generated declarations. This is also the only path for a generated
  `= default` / `= delete` friend and for a generated friend whose body has been instantiated.
- The match names all five kinds: a mutant that drops one does not compile, a new kind forces a decision.
- Depth exhaustion and a non-class context fall out as CARRIED with no arm of their own; a local class cannot define a friend.

One arm is added ONLY if step 0 item 3 shows the program is accepted: before (G), `if
ast.has_written_out_of_class_member_def(first) { break; }` (written text at namespace scope completing a generated
declaration: CARRIED), with its grid chain. If kiln rejects the program, nothing is written.

`follows`, `listed`, `placement_parent`, `instantiated_friend_definition`, `written_definition`, `Tie`: unchanged.

## 4. The tie per nesting

Keys of the lifted program, for a friend `g` whose parameter type is spelled `ty`, namespace `legacy` moved to `acme`:

| Tie | `new([g])` | `with_stays([legacy], [g])` | class listed | class stayed |
|---|---|---|---|---|
| BOUND | entry ignored: every key unchanged | ignored: every key as in the wholly moved program | `acme::g(acme::ty)` | unchanged |
| CARRIED | `acme::g(legacy::ty)`, class unchanged | `legacy::g(acme::ty)` | `acme::g(acme::ty)` | unchanged |

"Class" is the namespace-level entity of the chain (for a specialization: its primary template; listing the specialization
itself keeps main's `SpecializationWithoutTemplate` / `StayIsSpecialization`).

| # | The friend is defined in | Tie | Decided by | The head answers |
|---|---|---|---|---|
| 1 | a plain class; a member class of plain classes | CARRIED | M to the namespace | the same (tests) |
| 2 | a class template; a partial specialization | BOUND | T | the same (tests) |
| 3 | a member class or member class template of 2, defined in the body or out of line | BOUND | M then T; T | the same (PREDICTED for out of line) |
| 4 | an explicit specialization at namespace scope; a member class of it | CARRIED | X to the namespace; M then X | the same (tests) |
| 5 | a member class template inside 4 | BOUND | T | the same (PREDICTED) |
| 6 | `template<> struct A<int>::B {...}`; a class nested in it | CARRIED | X (lexical context of the definition) | the same for `B` (tests); nested: PREDICTED the same |
| 7 | `template<> template<class U> struct A<int>::M {...}` | BOUND | T | not known: CARRIED if its record carries the explicit member kind (step 0) |
| 8 | `template<> template<> struct A<int>::M<char> {...}` | CARRIED | X | the same (PREDICTED) |
| 9 | an explicit specialization written in the body of a PLAIN class | CARRIED | X to the class, M to the namespace | the same (PREDICTED) |
| 10 | an explicit specialization written in the body of 2 or 3; a class nested in it; used or not | BOUND | X to the class, then T | CARRIED (MEASURED) |
| 11 | any declaration of the friend produced by instantiating 2, 3, 5, 7 or 10: by an object, a call, `template struct`, `extern template struct`; body instantiated or not | BOUND | `instantiated_friend_definition`, or G, or X then G | BOUND for the first four (MEASURED for the explicit-instantiation forms); CARRIED for 10's (MEASURED) |
| 12 | `struct O<char>::I<int>::N {...};` | CARRIED, if the program is accepted | the added arm | BOUND (PREDICTED) |
| 13 | declared in the class only, also declared at namespace scope | no tie, any nesting | not in `follows` | unchanged |
| 14 | declared in classes only | unchanged limit of the first ruling | | unchanged |

## 5. The refusal for unnamed namespaces

What a body friend in an unnamed namespace does to a key that a defaulted or deleted one does not: nothing. Read:
`push_identity_decl` gives no key to anything of internal linkage that is not a named-namespace constant
(`identity_decl_linkage`); a block `extern` in such a friend's body targets the unnamed namespace and is skipped by
`place_block_externs` (`namespace_path` is none); locals and closures are `Local`. A function with C language linkage keeps a
key without a parent, which no move changes. And no destination path passes through an unnamed namespace, so nothing there
competes (the unit on top refuses two unnamed namespaces at one path by itself, in `merge_members`).

Where the base's refusal came from: its `defined_friend_owner` found only friends with a body IN THE TREE, queued them as
arrivals, and `check_destination` failed on `namespace_path`. A defaulted `operator==` was refused once something used it and
accepted before (MEASURED: used, refused on both; unused, accepted on the base with every key equal to the moved program's).
A refusal that depends on a use elsewhere is not a rule about the edit.

Ruling: in `validate_destinations`, `if ast.in_anonymous_namespace(d) { continue; }` and nothing else; the call of
`defined_friend_owner` there and its `Unkeyable` are deleted. This accepts body friends that the base refuses; I rule it on the
reading above and step 0 item 4 measures it before anything else is built. What stays refused in an unnamed namespace, all as
on the base: a stay of it or in it (`StayInUnnamedNamespace`), a listing of something in it (`InvalidSelection`).

Test: `unnamed_namespace_members_have_no_destination_competitors` (it compares every declaration's key with the parse of the
moved program) gets these items in the unnamed namespace: a body friend; a body friend with `extern int counter;` and a lambda
in the body; `= delete`; a defaulted `operator==` unused and used; a friend template with a body; a class template with a body
friend and a call; a friend in a nested class. Removing the `continue` gives `Unkeyable`; putting any refusal back fails them.

## 6. The grid

New file `crates/kiln_driver/tests/decl_identity_move/friend_grid.rs` (same test binary; it uses `parse`, `plain`, `lookup`,
`scratch`). Level 22 only; the hand-written tests keep both levels.

A CHAIN is a list of class elements, outermost first; the generator emits its text with a hole `FRIEND`, the spelling `ty` of
one instance usable from outside (`A<int>::M<char>`), the name of the class to select, and what the chain needs before it
(the primary template of a specialization, the member template of a class-scope specialization).

- Outermost: P plain class; T class template; T' class template declared, then defined; PS partial specialization; XS explicit
  specialization at namespace scope.
- Inner: MC member class; MT member class template; XC explicit specialization written in the class body.
- Out-of-line forms: `template<class T> struct A<T>::B` (O1), `template<> struct A<int>::B` (O2), `template<> template<class
  U> struct A<int>::M` (O3), `template<> template<> struct A<int>::M<char>` (O4), row 12's form (O5, if accepted).
- Chains: depth 1: 5. Depth 2: {P, T, PS, XS} x {MC, MT, XC} = 12, plus O1, O2, O3 = 15. Depth 3: 4 x 3 x 3 = 36, plus
  O2 with a member class, O3 with a member class, O4, O5 = about 40. About 60 chains.

The EXPECTED TIE is computed by the generator from the text and never from the tree: BOUND iff some element of the chain
carries a non-empty template parameter list (T, T', PS, MT, O1, O3); P, MC, XS, XC, O2, O4, O5 carry none.

Friend forms: body `friend int g(X) { return 1; }`; `friend bool operator==(const X&, const X&) = default;`; `friend int g(X)
= delete;`; body template `template<class V> friend int g(X, V) { return 2; }`; declared only `friend int g(Tag);` with
`struct Tag {};` before the chain and `int g(Tag) { return 1; }` after it (expected: no tie).

Use modes (where `ty` has an instance to make; a chain of plain classes has only the call): none; an object `legacy::ty o;`;
a call; `template struct legacy::<outermost specialization>;` and a call; `extern template struct ...;` and a call.

Every program is `namespace legacy { <prelude> <chain> inline int keep() { return 0; } }` plus the use at global scope.
Selections, each a plan on ONE parse of the program: every declaration named as the friend (pattern AND generated, functions
and function templates) listed alone; each of them stayed alone with `legacy` moved; the class listed; the class stayed with
`legacy` moved; `legacy` whole.

The LIFTED program is generated from the same pieces: each of {`keep`, the chain, the friend} is written in the namespace
its side says, where the friend's side is the chain's for BOUND and for CARRIED not listed, its own for CARRIED listed and for
declared-only. A friend on the chain's side stays in the hole; on the other side the hole is empty and the definition is
written after the chain as `namespace <side> { int g(<chain side>::ty) { return 1; } }` (the `friend` keyword dropped, the
type spelled out), and the call becomes qualified. Both namespaces are always emitted. Lifted texts are memoized (three
selections share the wholly moved text; "friend listed alone, BOUND" is the program itself and needs no parse).

The ORACLE, the same for every cell: the plan is `Ok`; the lifted program parses without a diagnostic; the sorted list of
`plan.declaration_key(d).ok()` over all declarations equals the sorted list of plain keys of the lifted parse (the `None`s
dropped, the counts of keyed declarations equal).

Expected refusals and weak cells, each by rule and not by hand:

- wrapper `namespace { }` around the chain: listed alone `InvalidSelection`, stays `StayInUnnamedNamespace`, whole `Ok` with
  the oracle;
- XS outermost: listing or staying the specialization itself: main's two errors;
- CARRIED x `= default` x friend alone, below depth 1: the lifted text needs a forward declaration of a nested class and
  cannot be written; the cell asserts only `Ok` and that the friend's key changes side while the class's does not. Depth 1
  is the existing hand test;
- a friend with a body in a local class of a function template: one program, expected rejected by the parse (step 0 item 2).

Size and time. Depth up to 2: 20 chains x 5 forms x up to 5 modes, about 400 programs. Depth 3: 40 chains x {body, `=
delete`} x {none, call}, 160 programs. Wrappers: `inline namespace` on the 5 depth-1 chains x 5 forms with a call, 25; unnamed
on 8 chains (depth 1, and T, P, XS each with MC) x 5 forms x {none, call}, 80. About 665 programs, 2300 parses, 5000 cells. Four
`#[test]` functions by outermost element, so they run on four threads. Step 0 item 5 times 100 parses; if the whole is over 45
seconds, cut in this order and say so in the PR: depth 3 to the body form; `extern template` to depth 1; the inline wrapper.

Mutants the grid must kill, one per element of the predicate (the PR names each with the cell that kills it): (1) (T)
without `described_template`: chain T, mode none, body, listed alone; (2) (T) without `partial_spec_info`: chain PS; (3) (M)
lexical instead of semantic: O1; (4) (X) answering CARRIED at once (the head): T with XC, mode none and call; (5) (X) semantic
instead of lexical, or the lexical context of the first declaration: O2 and O2 with a member class; (6) (G) going on or
answering CARRIED: T, call, `= delete`, the generated declaration listed alone, and the two explicit-instantiation modes for
a rewrite that singles out a kind; (7) the kind test before (T): O3; (8) `instantiated_friend_definition` removed: T, mode
object, body; (9) each disjunct of `written_definition`: the three forms; (10) the `continue` of section 5: the unnamed
wrapper, whole; (11) the added arm, if built: O5.

## 7. The spec sentences

In `spec/ast.md` they replace the paragraph "A friend defined in a class that is templated ..."; the paragraph "A full explicit
specialization has its own definition ..." is kept as a measured example.

- "A friend function or function template that a class defines has no placement of its own when the text of its definition
  stands inside a declaration that has template parameters (a class template, a partial specialization, a member template),
  at any depth. `template<>` has none. The same holds for every declaration of the friend that instantiating a class
  produces. An entry for one of these is accepted and has no effect."
- "Otherwise the friend follows its class unless it is listed; listed, it is placed as listed."
- Measured examples, each written only after the grid ran it: the existing `template<> struct W<int>` sentences (kept); "In
  `template<class T> struct C { template<class U> struct M {}; template<> struct M<int> { friend int g(M) { return 1; } }; };`
  listing `g` alone leaves every key unchanged"; one for `template<> struct W<int>::In`; one for `template struct W<int>;`.
- "Declarations in an unnamed namespace have no key and are not checked at the destination. Measured: [section 5's programs]
  move with `legacy` and every key equals the key in the parse of the moved program."
- No sentence about what another compiler accepts, no list that reads as complete, no since-when.

## 8. Steps: step 0, then one push

Step 0 (each answer with its program into the PR text; an answer that contradicts section 2 stops the build and comes back):

1. For rows 3 (out of line), 6, 7, 10, 11 of section 4 print, for the class holding the friend and each class the walk visits:
   `first`, `definition`, `described_template(first)`, `partial_spec_info(first)`, both kinds, `lexical_ctx(definition)`,
   `semantic_parent(definition)`. Needed: (a) the definition of `template<> struct A<int>::B` has a namespace as lexical
   context; (b) the instantiated `A<char>::M<int>` has `A<char>`; (c) row 7 has `described_template(first)` and which member
   kind; (d) for `template<class T> struct A; template<class T> struct A {...};` `described_template(first(definition))` is
   some (else test the definition INSTEAD, never both); (e) `semantic_parent` of a class nested in (a) and `definition` of (a).
2. `template<class T> void f() { struct L { friend int g(L) { return 1; } }; }` and the same in a plain function and in a
   generic lambda: rejected? If kiln accepts one, report it; the walk gets no arm for it.
3. Row 12's program with a friend body: accepted by kiln at 22 and 19? Decides the added arm. I am not sure the standard
   allows the definition without `template<>`; kiln's own tree has an accessor for it, so measure.
4. Section 5's programs BEFORE the refusal is deleted (expected `Unkeyable` for body forms) and after (expected `Ok`, keys
   equal). A key that differs: stop, report the program, leave the refusal as it is.
5. The time of 100 parses of a grid program in the test profile.
6. Optional, PR text only: does `DeclFlags::DEPENDENT_CTX` on the written friend definition agree with the expected tie?

The push, new commits on the head: the loop of section 3; section 5's deletion; the grid; section 5's test items; the doc
comment on `DeclIdentityMove` ("templated classes" becomes "inside a template or produced by instantiation"); section 7; the
changelog (what `new` and `with_stays` return for the programs that were run). Existing tests whose expectation changes: none
is expected to (row 10 had no test). `a_friend_of_an_explicit_specialization_can_be_listed_separately`, `bound_friend_in` and
`an_uncalled_friend_still_belongs_to_the_instantiated_class` stay as written and must stay green.

## 9. The unit on top

It keeps "the stays code" as it is, and that holds: no function is renamed, added to the public API or given another
signature. What changes under it:

- `defined_friend_owner(ast, d) -> Option<(DeclId, Tie)>`: the OWNER it returns is the same class in every case. The TIE
  changes in rows 10, 11 (CARRIED to BOUND), 12 (BOUND to CARRIED, if built) and possibly 7. The unit on top is based on the
  round before the head and still has the older loop (`spec_info` on the semantic chain: row 4 BOUND): at the merge it takes
  this function from the stays unit whole.
- `follows(d)`, `placement_parent(d)`, `owners_of(d)`: the same owners as today. `listed(d)` / `selection_entry(d)` answer
  "no entry" for the friends of rows 10 and 11. `is_moved(d)` changes only for such a friend LISTED apart from its class (it
  is now where the class is). `instantiated_friend_definition` and `home` answer as today.
- `validate_destinations` is the one textual conflict. Merged text: the unit on top's version (the queue, `namespace_members`,
  `merge_members`) with ONE line from the stays unit inserted before `incoming.push(d)`: `if ast.in_anonymous_namespace(d) {
  continue; }`. Without it the unit on top answers `Unkeyable` for every follower in an unnamed namespace (friend, guide,
  binding, anonymous-union member), because `check_destination` fails on `namespace_path`. Its own rule for a moving unnamed
  namespace (`merge_members`: two at one path, `Unkeyable`) is untouched and is the only refusal there.
- `introductions(d)` / `judge` / `verdict` never read the tie. A friend arrives with its class when `follows(d)` is some and
  `is_moved(d)`: for a generated friend `g(W<int>)` that is an arrival of its own, a function named `g` with its signature.
  Its row "friend function a class defines or declares" needs no change.
- Today's measurements on that branch (a hidden friend is in the local table only; an unnamed-namespace target has no key;
  block-scope using-declarations have no keys; `extern "C"` functions of two namespaces are one chain) contradict nothing
  here; the second is the reason section 5 may delete the refusal.
- Order: the stays unit lands first. The unit on top merges its landed head once; besides `validate_destinations` and
  `defined_friend_owner` it takes `stays.rs`, the new grid file and the spec paragraphs from the stays side unchanged.

## 10. Decisions

1. The refusal for friends in an unnamed namespace goes (section 5), gated on step 0 item 4: a differing key there means
   stop and keep the refusal.
2. The extra arm of section 3 is built only if step 0 item 3 shows the program accepted at both levels; otherwise that row
   stays BOUND and the spec names it as a limit.
3. Friends that are only declared in a class stay a package of their own.
4. The grid runs at level 22; the hand-written tests keep both levels.
5. The pair harness: a member list that names a follower whose owner is not listed is an error of the pair, reported by
   name; it does not panic.
