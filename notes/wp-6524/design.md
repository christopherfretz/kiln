# What the move query needs for a using-declaration (WP-6524)

Not for landing. Input for the design review.

**The question.** `DeclIdentityMove` gets a list of declarations that go from one
namespace to another; everything else stays. For a listed using-declaration,
`Ok` promises that it names the same entities afterwards. A written name of a
listed entity is read as its new name, and every other name is kept. The answer
is right if

    lookup(written qualifier, name) before the move
      == lookup(qualifier with listed names respelled, name) after it

compared as sets of entities. The code never computes the right-hand side. It
checks parts of it, each with its own rule, and each hole found so far is a part
that nobody had checked.

## The facts, per component and for the target

| Fact | Today |
|---|---|
| 1. Where an entity is after the move | Yes: `is_moved`, `destination_path`, `entity_key`. `is_moved` can say "unknown". |
| 2. Which names the text writes | Only for a qualifier of identifiers and `::` (`plain_name`). Not for template arguments, `decltype`, splices, comments, macros. |
| 3. What the first name finds from the new place | In part: by level, with listed and staying members kept apart (`first_name`, `nearest`). Not under its new spelling (F27), not all that directives bring (F26). |
| 4. Every name in the scope where the target is after the move: what was there, less what leaves, plus what lands | **No.** `check_named_namespace` looks up the namespace the qualifier names now, with the members it has now. |
| 5. What qualified lookup reaches from there through using-directives and inline namespaces, after the move | **No.** The walk sees today's edges and today's members. |
| 6. The same as 4 and 5 for every component after the first | **No.** |
| 7. The order of declarations | Within one file. Unknown in one macro expansion and across units. |

## The four gaps as examples

| Gap | Program (`old` -> `neu`) | Missing | State |
|---|---|---|---|
| Splice | `using [: ^^R :]::A;`, and `neu` has another `R` | 2 | closed by the token rule: refused |
| Template arguments | `using S<N>::A;`, and `neu` has another `N` | 2 | closed by the token rule: refused |
| `old::` as a component | `using ::old::sub::h;` | none | no fault under the contract: `h` listed reads `::neu::sub::h`, `h` not listed keeps its name |
| Landing namespace | `using ::old::h;`, `old::h(int)` listed, `neu` has `h(long)` | 4, 5 | **open** |

The last one is wider than the first program shows. **The target need not be
listed.** It is enough that another listed function lands in a namespace that
the qualifier names or reaches:

- `using ::neu::h;` names `neu::h(int)`, which stays; `old::h(long)` is listed.
- `using o::h;`, where `o` has using-directives for `q` and `neu`; the same.
- `using ::old::h;` names two functions, one through an inline namespace, and
  only one of them is listed. No text names both afterwards.

In each of them `mv::h(1L)` calls another function after the move, and four
compilers accept both programs without an error.

## The review's proposal: check what `Same` found

"Compare the entity that `Same` found with what the using-declaration really
names (`using_target`, stored qualifier) in the edited spelling; anything else
is refused." What that one check covers, by reading, and what the token rule
gives when run on the review's programs:

| Finding | The one check | Token rule |
|---|---|---|
| F23 names after the first one (template arguments, splice) | no: the first name is right | closes it |
| F24 `E$1` read as `E` | yes: `E` is not the target | closes it |
| F25 `using enum E;`, wrong `E` found at the old place | yes: not the target | closes B (macro), not A (later directive) |
| F26 a directive of a directive brings a second `S` | no: what was found is right, one more was not found | open |
| F27 the first name is the namespace that moves | yes, but only if the NEW name is looked up | open |
| F28 the target moves too | no: the entity is right, the set has one more | open |
| F29 enumerator `E` nearer than enumeration `E` | yes: an enumerator is not the enumeration | open |

So the check with the token rule covers F23, F24, F25, F27 and F29. F26 and F28
remain. Both are about a set that has more in it, and need the program after the
move. F26 also needs the right walk: the code uses the walk for qualified names,
which stops at the first namespace that has the name; an unqualified lookup sees
all namespaces that directives reach ([namespace.udir]/4).

**Lost right answers (F30).** With an empty destination, main says `Ok` and is
right; the head refuses. Two of these are common idioms:

- `typedef struct S { ... } S;` and `using S::A;`: the typedef counts as another
  declaration than the class. Comparing what both denote would keep it.
- `using opt::opt;`: the declaration finds its own shadow as something that
  moves along. Its own shadows must be left out.
- `friend struct S;` first and `struct S` after the using-declaration: needs the
  position from which the name is visible.
- a later declaration in one macro expansion: the token rule gives main's `Ok`
  back. It leaves the other three.

## Proposal (not built)

Look the name up in the program after the move, and compare sets. For the
target: start at the namespace the qualifier names, or at the place where that
lands; compare what is found with the targets. For the first name: look up its
new spelling from the new place; compare it with the first component. Different,
ambiguous or unknown (`is_moved` is `None`): refuse. The token rule stays, since
text that is not read cannot be looked up.

Two ways to get "the program after the move", both in kiln already:

1. `lookup_in_namespace` with an `NsCounterfactual` (spec/ast.md 4.3.1): listed
   declarations as `remove` at the source and `add` at the destination, listed
   namespaces as `rehome_ns`. It exists for this question and refuses what it
   cannot answer. By its text it does not respell the names of a moved
   using-declaration, does not merge namespaces, and refuses some text (macros).
   So ask it for the landing namespace, not for the using-declaration, and
   measure how many right answers its refusals cost. `ns_closure` gives the
   namespaces that directives reach.
2. A small `LookupEdgeProvider` over `is_moved` and `destination_path`: members
   that stay plus listed ones that land there, directives likewise. Less is
   refused, but positions and the unqualified walk are ours to write.

I would try 1 first. Neither is measured, for cost or for refusals. No stored
field is needed.

## Questions for the review

1. **Main has the same fault** where the destination has nothing under the name:
   it says `Ok` and the set differs (`main-ok*.cpp`). Cure both together? Then
   some answers go from `Ok` to a refusal.
2. If only part of a namespace is listed and the destination does not have that
   namespace, one declaration stands for two places. Refuse, or give the view a
   place of its own for it?
3. Positions: today's check of the named namespace has none, so a function that
   comes after the using-declaration counts as named. That is the safe side, but
   it costs right answers, as F30 does.
4. Half of the targets listed: always a refusal. Should the error say so? Today
   it would be a `DestinationCollision`.

## The mutants of F33

F33 lists nine changes that no test noticed. On the reviewed head, the new tests
catch all nine. On this branch the token rule has changed the code under three:

| F33 | Change | On this branch |
|---|---|---|
| 1 | `around` stays inside an unscoped enumeration | caught |
| 2 | what moves is still found at its old place | caught |
| 3 | a directive's hit counts at the directive's level | caught |
| 4 | an unknown order counts as "before" | caught |
| 5 | an unknown placement keeps its order | caught |
| 6 | one later redeclaration is enough for "after" | **not caught**: the program used a macro, and that text is not read now |
| 7 | the first of several entities is taken | caught |
| 9 | no check for a line splice | the code is gone; such a name is not read |
| 11 | the name is read at the expansion | the code is gone; a macro's text is not read |

Number 6 needs a program without a macro, for instance with a declaration from
another unit. I have none.
