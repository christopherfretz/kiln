
# WP-4790 selection places, addendum 2: head or refuse

## Problem

A selection place says where an overload or template selection happened, so that downstream tooling can
decide whether a difference in a `Deduction` or `PartialMatch` key matters. A record can be wrong in two
ways. A key with no place is visible: it is flagged, and the verifier reports it. A key linked at the wrong
row inside the right home is not visible: the sink checks the home of a link and nothing checks the row.

The wrong-row case comes from one mechanism. The place of a selection was chosen at each call site, and at
many sites by a guess: "the last row of a given role recorded since a mark", or "whichever declared place is
open". The first guess assumes that the rows recorded since the mark belong to the head of the construct.
That fails whenever something with rows of its own follows the head:

```cpp
M __attribute__((aligned(sizeof(Q)))) y = a;   // constructor selection for M, last type row is Q
sizeof(SP<int*>[sizeof(Q)])                    // completion of SP<int*>, last type row is Q
new M[sizeof(Q)]{a}                            // constructor selection for M, last type row is Q
template <class T> void h() { sizeof(SP<T*>[sizeof(SP<T**>)]); }   // both completions at the inner SP
```

In a template the guessed row is stored in the pattern map and replayed into every specialization, and the
map is carried by precompiled headers and module images. Removing the guess at one kind of site does not
remove it at the next.

## Decision

**Invariant.** Every link's place is the head row of the construct that performed the selection, and it is
obtained from a handle that the creator of that row returned, either directly or through a node-keyed map
entry written from such a handle. No function derives a place from a range of a row table or from ambient
state. A construct that has no handle marks its keys `PLACE_INCOMPLETE` with an `unswept` reason.

The head of a construct is fixed per kind:

| construct | head row |
|---|---|
| call, member call, operator, address of an overload set | callee name or operator token |
| implicit conversion by converting constructor or conversion function | the conversion's own token-less row |
| declaration, cast, functional cast, type operand, `new T`, `catch` | type-name token of the type specifier (for a template-id, its template name) |
| mem-initializer, base specifier | mem-initializer-id, base type name |
| constructs with no written head (`return`, `throw`, `new auto`, expression operands of `sizeof`/`typeid`, declarations without a written type) | an on-demand token-less row at the keyword or declarator-id |
| compiler-initiated hooks (range-for, structured bindings, coroutines) | the hook's token-less row |
| instantiation replay of any of the above | the specialization's row or entry that replays the pattern's head row |
| nested attempt inside another keyed substitution | `Subst(outer_key)` |

**Mechanism.**

- A `Performer` value carries the place, the head location and the site kind. It is constructed in one
  module only, from: an expression's own row; a type head that the type-specifier parser fills when it
  records that specifier's row (a field of the decl-specifier being built, not shared state); the id returned
  by the call that created a token-less row; a pattern node and specialization; or `unswept(kind)`.
- Collectors, declared places and the node-keyed recorders take a `Performer`. No other code constructs a
  `Written`, `Spec`, `SpecEntry` or `TokenLess` place.
- The helpers that return "the last row since a mark" and the read of the current declared place outside the
  routing module are removed. The earlier rule that allowed them as "bounded by the construct just parsed"
  is withdrawn.

**Fail closed.** The sink has two outcomes for a performer: a handle, or a flag on the key. A key with no
performer at all stays `Unplaced` and fails the verifier. An unknown reason read from an image is treated as
`Unplaced`.

## Checks

The invariant is checked by three mechanical means, so that a change is judged by results over the whole
corpus and not by reading sites.

1. **Census (a test over the source).** No function named `*_place_since`, no use of the removed helpers, and
   place constructors only in the one module.
2. **Head check (the verifier).** The head location in a `Performer` is read from the performing node or
   token, never from the row. Under `KILN_VERIFY_WRITTEN_REFS=1` the sink compares the linked row's location
   with it and reports a mismatch ("misheaded link"). It runs over the conformance corpus in keys mode, the
   carriage tests and the libstdc++ all-headers translation unit. A negative test links a row that is not the
   head and expects the error.
3. **Ratchet.** A committed file holds the number of `unswept` keys per kind over the same corpus. A count
   may only fall, an unlisted kind fails, and a kind that reaches zero is removed.

## The `unswept` reasons

`PlaceIncomplete` gains one value per site kind that is not yet derived from a handle:

| reason | site kind |
|---|---|
| `unswept:type-head` | a type-headed construct whose type specifier did not hand over its row |
| `unswept:spec-replay` | an instantiation replay whose pattern head is not keyed |
| `unswept:hook` | a compiler-initiated hook whose row id is not handed over |
| `unswept:ambient` | a selection that would have borrowed the currently declared place |

They order after `Unplaced` and before the `ConstEval` and `DeductionGuide` exemptions, so an exemption never
masks them. They are stored and carried like the existing reasons. The precompiled-header and module image
versions change. The dump prints `place=unplaced reason=unswept:<kind>`.

## Staging

The first cut keys the kinds whose place is a handle today and flags the rest:

- keyed: selection at written calls and operators, including function-template deduction and its
  substitution failures; implicit conversions through a converting constructor or conversion function in
  every copy-initialization context, which includes a type-erased callable reference class whose converting
  constructor template is constrained by a default template argument; rows created by their own performer
  (hooks and the on-demand rows); nested attempts; declaration type heads where converted;
- flagged until converted: type heads in expressions, instantiation replays, remaining hook and ambient
  sites.

Later steps convert one kind at a time and lower its count in the ratchet file to zero. Two further steps are
independent of the kinds: declared places become shallow (no written row is created while a declared
performer is open in the same home), and the set of links of a key is made independent of whether a
completion was computed or reused.

## What a record promises

- A `Deduction` or `PartialMatch` key that carries `PLACE_INCOMPLETE` for any reason, or that has no place,
  proves nothing; a difference in it is a real change. This is unchanged, and it now includes the `unswept`
  reasons. The flag belongs to the key: one unswept site makes the key non-proving at all of its sites, and
  the remaining links of a flagged key are not evidence.
- A `Written`, `Spec` or `SpecEntry` place is the head row of the construct that performed the selection. It
  is never a row inside an operand, an array bound, an attribute argument or a template argument of that
  construct.
- A place locates the construct that performed a selection. A row that records a resolved function (a call,
  an operator, a conversion, a hook) also records the outcome. A type row and an on-demand row do not: the
  consumer compares the construct's outcome by its own means at that place, or treats the key as a real
  change.

## Cost

Nothing changes when `-fkiln-written-ref-keys` is off. In keys mode a small `Copy` value replaces a `Copy`
enum at the same call sites, the head comparison runs only under the verifier, and the node-keyed maps lose
their guessed entries.
