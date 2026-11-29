# Design: written type locations (WP-3707)

Status: design, nothing implemented. A new opt-in table beside the
written-reference table (spec/ast.md §18), the declaration-extent
table (§19) and the written extents of expressions, statements and
clauses (§21, §26, §27). *Read* means checked in the tree on `main`
(`fe1c0234f`); *to verify* is an assumption a package must prove
first; *observed* means seen by running `clang-query-19` (`match
typeLoc()`, dump output) on small files. No number here is a
measurement; estimates are labelled. Section numbers from §18 up, and
§5.11, are spec/ast.md's; §1 to §11 are this note's.

A tooling client edits types in place: it rewrites `T*` to
`std::unique_ptr<T>`, adds or removes a cv-qualifier, inserts or
removes a declarator operator, rewrites a return type. For every type
written in the source it needs the range of the type-specifier (with
its cv-qualifiers wherever they stand), the range and nesting of each
declarator operator, and the ranges of `decltype(...)` and placeholder
specifiers. An answer is exact or absent. The two shapes:

```cpp
const std::unique_ptr<Shape> *(*fp[3])(int) noexcept;
auto f() -> decltype(x)&;
```

## 1. Summary

- **One row per written type plus one per declarator operator** (§3),
  in the parser's own order: innermost (closest to the name) first,
  grouping parentheses included. Alternative (b), cut down to ranges
  and nesting. Row *i* is the *i*-th layer of the declared type from
  the outside in; layers past the last row were written elsewhere (a
  typedef, an alias, a `decltype`), and the view says so (§5).
- **A tree only where the grammar nests a type-id**: trailing return
  types and template arguments are written types of their own;
  parameters are declarations; bounds and operands are `ExprId`s.
- **Exact or none, at two strengths** (§4): the existing one-file
  range rule, plus a *verbatim* bit set at parse time when no macro
  expansion, directive or file boundary lies inside a part. The view
  answers `None` without the bit by default.
- **Opt-in** (§6): off, one predictable branch per declarator and per
  type-id, no allocation, no byte in any AST node. On, an estimated
  44 bytes per written type, 20 per operator, about 40 per
  non-trivial function declarator.
- **Tokens are not retained**, so recomputation on demand needs a
  second declarator parser; rejected, a guided variant kept as the
  memory fallback (§2.2).
- **v1** (§7): every declaration's type, conversion-function ids,
  trailing returns, cast and `new` type-ids and other type operands,
  template arguments, base specifiers. Instantiations and C-only
  forms are deferred.
- **Tests** (§10): token accounting, a comparison with clang 19
  `TypeLoc`s where clang has the fact (it has none for cv-qualifiers,
  *observed*), client edits re-checked by clang. Six packages, five
  of them parallel after the first.

## 2. What is stored and where

### 2.1 What exists today (read)

- **Types carry no locations.** Types are interned (`QualType`);
  sugar kinds exist (`Typedef`, `Elaborated`, `Decltype`, `Auto`,
  `Paren`, `Attributed`, `Decayed`; `types/kinds.rs`) and §5.11
  promises type operands "as written" in that sense: sugar, not
  tokens. §27.2 names the gap: template-ids in type positions "have
  no per-occurrence type-loc id in kiln's AST".
- **The parser sees every position and drops most.**
  `kiln_sema::declspec::Chunk` holds the `*` of a pointer; the start
  of the nested-name-specifier and the `*` of a member pointer; the
  `&`/`&&`; the `[` of an array and its bound's `ExprId`; the `(` and
  `)` of a function, its `ExcSpec`, its qualifiers as values, and the
  trailing return type with the location of `->`.
  `Declarator::parens` holds each grouping pair as `(chunks.len(),
  open, close)`; `chunks` is "innermost (closest to the name) first";
  `abstract_at` is where an abstract declarator's name would go.
- **Not kept**: the location of a cv-qualifier after a `*`
  (`parse_ptr_quals` returns `Quals` only); the `]`; the qualifier
  locations of any function declarator but the innermost
  (`fn_qual_locs` is filled only `if d.chunks.is_empty()`); the
  extent of an exception specification.
- **Decl-specifiers**: `DeclSpec` has `cv_locs` (where each qualifier
  was *first* written), `type_loc`, `base_loc`, `constraint_loc`;
  nothing records the last type-specifier token.
- **All of it is transient**: `DeclSpec` and `Declarator` live for
  one declaration. The AST gets the `QualType` and (opt-in) the
  declaration-extent row, which bounds the declarator as a whole
  (§19.2).
- **Tokens are not retained.** The token source is a sliding window
  that drops consumed tokens (`kiln_parse/src/tokens.rs`). The opt-in
  token table (spec/parse.md §2.6) lives on `ParsedTu`, not `Ast`,
  and "no module file or PCH carries it".

### 2.2 The alternatives

**(a) A per-declaration side table of operator tokens.** Smallest
change, but it covers declarations only (a cast's type-id has none),
has no place for the specifier's shape (split qualifiers,
placeholders), and nesting has to be bolted on. It is the storage of
(b) with one of its key kinds.

**(b) A `TypeLoc`-like tree keyed by declaration and slot.** A full
mirror has one node per type node. The request excludes that, and it
is large: clang's chain for the first shape has ten `TypeLoc`s
(*observed*), five of which restate what the written-reference table
and the template-argument extents already hold.

**(c) Recomputation on demand.** With no retained tokens this means
lexing the declaration's text again and running a declarator scanner
over it. It cannot be exact in general (a `*` from a macro body is
not in the file text), it needs typedef-name knowledge at the point
of declaration, and §27.3 decided the same question for list
punctuation: stored, not lexed. A guided variant (store one byte of
operator kind per row, re-lex only verbatim ranges, §4, to find the
tokens) is sound and much smaller; it is the fallback if package A's
measurements are unacceptable (open question 2).

### 2.3 Recommendation: (b), flattened

`Ast::written_types` (`kiln_ast::written_types`) holds: `types`, one
header per written type-id or declarator, in parse order, addressed
by `WrittenTypeId(u32)`; `ops`, the operator rows, each type's in one
contiguous run; `fn_parts` and `params` for function declarators that
need them; `cold` for rare tokens (`volatile`, `restrict`, `_Atomic`,
repeated qualifiers, nullability keywords, a member pointer's
qualifier link); `index`, the ids sorted by key once the unit is
finished; `groups` (§8.4).

The header (40 bytes, to be pinned by a `size_of` unit test):

| field | type | meaning |
|---|---|---|
| `key` | `TypeKey` (8) | owner and slot (§7.1) |
| `spec` | `(Loc, Loc)` (8) | first and last token of the type-specifier part: every type-specifier and cv-qualifier of the decl-specifier-seq, nothing else |
| `core` | `(Loc, Loc)` (8) | first and last type-specifier token that is not a cv-qualifier |
| `konst` | `Loc` (4) | the specifier's `const`, invalid when none |
| `aux` | `u32` (4) | the operand's `ExprId` for `decltype(e)`/`typeof(e)`; the `auto` keyword of a constrained placeholder |
| `ops`, `nops` | `u32`, `u16` | the run of operator rows, `Paren` rows included |
| `kind` | `SpecKind` (1) | §3.1 |
| `flags` | `u8` (1) | `VERBATIM`, `SPEC_VERBATIM`, `SPEC_SPLIT`, `CV_INSIDE`, `GROUP`, `ABSTRACT`, `PACK`, `COLD` |

The operator row (20 bytes: `kind`, `flags`, two spare bytes, three
`Loc`s `a`, `b`, `c`, and `d: u32`):

| kind | `a` | `b` | `c` | `d` |
|---|---|---|---|---|
| `Pointer` | `*` | `const` | `volatile` | |
| `MemberPointer` | first token of the nested-name-specifier | `*` | `const` | cold row (always) |
| `LRef`, `RRef` | `&`, `&&` | | | |
| `Array` | `[` | `]` | | the bound's `ExprId` as written |
| `Function` | `(` | `)` | last token of the suffix | `FnParts` index, none for a bare `()` |
| `Paren` | `(` | `)` | | |

Row flags: `OP_VERBATIM` (§4), `COLD`, `ATTRS` (an
attribute-specifier follows the operator; its extent is the
clause-extent table's, §8.3).

`FnParts` (estimated 40 bytes): the `const`, `volatile` and
ref-qualifier tokens; the first and last token of the exception
specification and its operand's `ExprId`; the `->` and the
`WrittenTypeId` of the trailing return type; the `...`; the run of
parameter `DeclId`s.

Rows are not put on declaration nodes: a node would grow for every
compilation, and the neighbouring tables pin node sizes in unit tests
for that reason (§27.1).

## 3. The model

### 3.1 The specifier part

The type-specifier part is the defining-type-specifiers and
cv-qualifiers of a decl-specifier-seq ([dcl.type]). Storage class,
`constexpr`, `inline`, `friend`, `typedef` and attributes are not
part of it, yet may stand between its tokens (`const static int x;`,
`unsigned const long u;`). So the header keeps:

- `spec`, first to last token of the part. `SPEC_SPLIT` is set when
  another decl-specifier lies between them; the view then answers
  `None` for the specifier range and still answers for `core` and
  each qualifier.
- `core`, the type-specifiers without the qualifiers. `CV_INSIDE` is
  set when a qualifier lies between them (`unsigned const long`); the
  range is exact text, and the flag says replacing it drops a
  qualifier.
- each qualifier token: `konst` in the header, the others cold. So
  `const int`, `int const` and `const unsigned long int` each give
  one `const` token to delete or move and one `core` to wrap.

`SpecKind`: `Simple` (builtin keywords), `Named` (a type-name or
simple-template-id with its qualifier), `Elaborated`, `TagDefinition`
(`core` is the class- or enum-specifier through `}`), `Decltype`,
`Auto`, `DecltypeAuto`, `ConstrainedAuto`, `ConstrainedDecltypeAuto`,
`DeducedTemplate`, `Typeof`, `PackIndex`, `Splice`, `Other`
(`_Atomic(T)`, `_BitInt(N)`, type-trait specifiers) and `NoSpecifier`
(a constructor, destructor or conversion function).

For `decltype(e)`, `core` is `decltype` through `)` and `aux` the
operand, whose extent is §21's. For `auto` it is the keyword; for
`decltype(auto)`, `decltype` through `)`. For `C<int> auto` and
`N::C decltype(auto)`, `core` runs from the first token of the
type-constraint (`DeclSpec::constraint_loc`, *read*) to the
placeholder's last token and `aux` is the placeholder keyword, so
the constraint is `[core.first, aux)`; the concept name and its
arguments are a written-reference entry and a template-argument list
as today.

### 3.2 The operator list

The rows are `Declarator::chunks` in the parser's order, with one
`Paren` row per entry of `Declarator::parens` at the position that
entry records. A `Paren` row at position *p* encloses the
declarator-id and every row before *p*.

```
const std::unique_ptr<Shape> *(*fp[3])(int) noexcept;
1     7                    28 30  33 37  39  43 45        (columns)

header  Named   spec=1..28  core=7..28  konst=1
row 0   Array     [ 35   ] 37   bound = the expression `3`
row 1   Pointer   * 32
row 2   Paren     ( 31   ) 38
row 3   Function  ( 39   ) 43   last 45   parts: params=[#0], exc 45..45
row 4   Pointer   * 30
```

From row 0: an array of 3, of pointers, to functions `(int)
noexcept`, returning pointers, to `const std::unique_ptr<Shape>`.
clang 19 gives the same chain in the same order, parentheses
included (*observed*: `ConstantArrayTypeLoc`, `PointerTypeLoc`,
`ParenTypeLoc`, `FunctionProtoTypeLoc`, `PointerTypeLoc`,
`QualifiedTypeLoc`). Its ranges all begin at column 7, not 1: a
`QualifiedTypeLoc` has no location of its own, so clang records no
position for `const`, for `int const`, or for qualifiers after a `*`
(*observed* on `int const * const volatile pc;`). This table records
them, and clang cannot be their oracle (§10).

```
auto f() -> decltype(x)&;
1    6 8 10 13       23 24

W1 (f, Declared)   Auto   spec=core=1..1
  row 0  Function  ( 7   ) 8   last 24   parts: arrow 10, trailing = W2
W2 (child of W1)   Decltype   spec=core=13..23   aux = the expression `x`
  row 0  LRef      & 24
```

clang 19 (*observed*): `FunctionProtoTypeLoc` 5:1 to 5:24,
`LValueReferenceTypeLoc` 5:13 to 5:24, `DecltypeTypeLoc` 5:13 to
5:23; the query listed no `TypeLoc` for the leading `auto`.

### 3.3 Nesting and derived extents

Declarator syntax makes the rows nest by construction: each row
extends the declarator so far to the left (pointer, reference, member
pointer), to the right (array, function), or on both sides (`Paren`).
The *declarator extent* of row *i* (the name and rows 0 to *i*) is
the running union of the rows' own extents; the view computes it. In
the first shape: `fp[3]`, `*fp[3]`, `(*fp[3])`, `(*fp[3])(int)
noexcept`, `*(*fp[3])(int) noexcept`.

A row's *own* extent is its tokens: `*` through its last qualifier;
the qualifier through the last cv-qualifier for a member pointer; `[`
to `]`; `(` to the last token of the function suffix, with the
parameter list, each qualifier, the exception specification and `->`
plus the trailing type as parts.

The type *below* row *i* (the pointee, the return type, the element
type) is the specifier and the rows after *i*. It is contiguous text
exactly when every row after *i*, `Paren` rows aside, is a pointer,
reference or member pointer: those are written between the specifier
and everything row *i* encloses. It then runs from `spec.first` to
the last token of the nearest such row (to `spec.last` when there is
none), provided the specifier is not split. `below(i)` answers that
range or `None`. In the first shape `below(3)`, the return type, is
columns 1 to 30; `below(1)` is a function type written around the
declarator, so `None`: the client restructures from the rows.

Nesting between written types is by link, never by row containment:
a function's parameters are declarations, listed in `FnParts`, each
with its own written type (`ParamInfo::decl` is `Option<DeclId>`,
*read*; that parameters inside an abstract type-id such as a cast to
`void (*)(int)` always get one is *to verify*, else they are keyed by
parent and index); a trailing return type is keyed by its parent; a
type template argument by its list and index; bounds and operands are
`ExprId`s.

## 4. Exactness

### 4.1 The house rule (read)

Rows store raw token locations, as the neighbouring tables do
(§19.6). The view maps a `(first, last)` pair with
`kiln_lex::token_range_split`, which ends in
`SourceManager::editable_range` (spec/source.md "Editable file
ranges"): file text when both tokens are file text in one inclusion
of one file; the argument as written when both lie in one use of one
macro argument; the invocation when the range covers whole
invocations; else `None`. A pasted token has a scratch spelling and
is `None` (the check `ClauseExtents::range` adds). There is no
fallback to a single location.

Under that rule alone three cases of the request still get an answer:
`#define STAR *` with `int STAR p;` (the `*` is the whole expansion,
so its range is the text `STAR`: exact text, but not a `*`; clang 19
ends this pointer's range at the `*` in the `#define` line,
*observed*, the wrong range the request warns about); an `#include`
between `[` and `]` (both brackets are in one file, so the row maps
to text holding a directive); a qualifier inside `#if`/`#endif`.

### 4.2 The verbatim bit

A part is **verbatim** when its first token is a file location and
nothing but ordinary tokens, whitespace and comments was processed
between its first and last token: no macro expansion (including one
that expands to nothing), no directive of any kind, no entry into or
exit from a file, no `#embed` data.

It is decided at parse time from a counter. The preprocessor counts
*events* (expansions begun, directives executed, files entered and
left); the token source notes the count with each delivered token; a
part is verbatim when the counts at its first and last token are
equal. Three bits: `VERBATIM` on the header (the whole written type,
nested parts included), `SPEC_VERBATIM`, and `OP_VERBATIM` per row
(its own extent, with parameters, bound and trailing type).

*To verify* (package A): the preprocessor has no such counter (its
`Marker`s report pragmas, file changes, `#define`, `#undef`,
`#include` and `#embed`, *read*, not conditionals or expansions). The
token window reads ahead of the parser, so the count must travel with
each token (a parallel queue, allocated only when the table is on)
and with the captured tokens of late-parsed regions (`LateToks`:
member function bodies, default arguments, deferred `noexcept`), or
every local of an in-class member function loses its bit.

### 4.3 What the view answers

`Exact::Verbatim` (the default): a range is `Some` only if the bit
covering it is set **and** the house rule maps it. A single stored
token need only be a file location; a range spanning several parts
needs the header's bit. So macros, pasted tokens and directives give
`None` for exactly the parts they touch: in `const MY_INT *p;` the
specifier is `None` and the `*` is exact.

`Exact::Mapped`: the house rule alone, for clients that accept
macro-argument and whole-invocation ranges as the other extent tables
give them.

Nothing is approximated: a location the parser did not record (error
recovery, a construct outside v1) is invalid and maps to `None`.

## 5. Mapping the semantic type to the rows

Walk the declared type from the outside in, skipping sugar no
operator wrote (`Paren`, `Attributed`, `Elaborated`, a parameter's
array-to-pointer adjustment, for which `ParamInfo::original_ty` keeps
the declared type, *read*). Each pointer, reference, member-pointer,
array or function layer consumes the next non-`Paren` row. When the
rows run out, what remains is the specifier's type, and any further
layer was not written here:

```cpp
typedef int *IP;
const IP cip = 0;      // rows: none. Semantic: const pointer to int.
```

`layers()` yields `Here(op)` or `InSpecifier` per layer. For
`InSpecifier` the client reads the kind: `Named` leads through the
written-reference entry of the name to the typedef or alias, whose
own written type (`(IP, Declared)`) has the `Pointer` row;
`Decltype`, a placeholder and a template parameter have no written
operator anywhere. The `const` of `cip` is a token of this specifier
although it qualifies a pointer written in the alias: the table says
where tokens are, `layers()` says the qualified layer is
`InSpecifier`.

To pin with tests: `Paren` sugar is narrower than `Paren` rows
(spec/types.md creates it "only around a pointer, reference or
member-pointer declarator", *read*; `int (x);` has a row and no
sugar, so the walk skips the two independently); reference collapsing
through an alias (one row, one layer); deduction (`auto *p = e;`: the
deduced type replaces the placeholder below the rows); completed and
adjusted arrays, and `new T[n]`, whose first bound is the
allocation's (`NewTypeId`, *read*: the `Array` row exists and is
flagged, the layer may not). A debug self-check runs the walk for
every recorded declaration (§10).

## 6. The switch, memory, carriage

**Opt-in**: `ParseOptions::written_types`, set by
`FrontEndOptions::written_types`, `-fkiln-written-types` and
`-fkiln-dump-written-types`, as `decl_extents` and `clause_extents`
are (*read*). Off:

- the table write is one predictable branch per declarator and per
  type-id (§7.2) and allocates nothing; no AST node grows;
  `Ast::memory()` has no row;
- the locations the parser must now hold until the write (qualifiers
  after `*`, the `]`, the last type-specifier, the exception
  specification's extent) are `Loc` moves into `DeclSpec`, `Chunk`
  and `Declarator`, which are transient; §19.1 makes the same
  allowance for its pending first token. Guarding them too is the
  package's call after measuring;
- the event count is not read and its queue not allocated; the
  preprocessor pays one increment per expansion, directive and file
  change (estimate: not measurable; the bench counters decide).

**On, estimated**:

| written type | bytes (estimate) |
|---|---|
| `int x;` | 44 (40 header + 4 index) |
| `const T& x`, `T* const p` | 64 |
| `int f(int a, char *b)`, the function alone | about 112 |
| the first shape, its parameter included | about 240 |

For scale, §19.8 measured 89,294 declaration-extent rows on
`<bits/stdc++.h>` at 51 bytes each, 10.6% of the AST. Most of those
declarations have a type, and type-ids in expressions and template
arguments add to them, so this table is expected to be larger than
that one on the same input (estimate). Template arguments dominate
template-heavy code (the benchmark of §27.3 parses 256,000 nested
template-ids). Hence opt-in, and open question 2.

**Speculation.** The parser never re-parses consumed tokens and a
tentative scan records nothing (§18.5, *read*); the table gets
`mark()`/`truncate(mark)` like its neighbours.

**Carriage.** PCH snapshots: a field of `Ast`, so in the snapshot
field lists with an on bit, a `FORMAT_VERSION` step and a
`check_restored` validation, as §19.6 and §27.4; the flag joins the
PCH identity; the keys are restored as they are. Module images: a
section of rows per carried record in the image's location space,
under the declaration-extent table's rules (§19.6), with the flag in
the module cache key. That is its own package; until it lands an
importer has no rows for imported declarations, which under "exact or
absent" is a correct answer.

## 7. Coverage

### 7.1 Keys

`TypeKey` is 8 bytes: a tag, a slot or index, an id.

| key | written type |
|---|---|
| `Decl(d, Declared)` | the declaration's specifier and declarator |
| `Decl(d, ConversionId)` | the conversion-type-id of `operator T*()` |
| `Decl(d, EnumBase)`, `Decl(d, Default)` | `: T` of an enumeration; a type template parameter's default |
| `Expr(e, n)` | the *n*-th type operand of an expression |
| `Lambda(l)` | a lambda's trailing return type |
| `Base(class, i)` | the *i*-th base-specifier's type |
| `TemplateArg(langle, i)` | the *i*-th written argument, when a type-id, of the list whose `<` is at `langle` |
| `Child(parent)` | a trailing return type |
| `Unbound` | recorded, no key (reachable by `iter()`) |

A declaration written more than once under one `DeclId` has one
written type per writing, in source order, like its extent rows
(§19.1 "Keys"): `of_decl` answers the last, `all_of_decl` all. A
template and its pattern share theirs. `TemplateArg` uses the `<`
because the clause-extent table already keys lists by it
(`template_args_at_langle`, *read*) without having to be on.

### 7.2 Where it is recorded (read)

- **Declarators**: the parser sites that call `ext_declarator` /
  `ext_member` (`kiln_parse/src/extents.rs`) hold the `DeclSpec`, the
  `Declarator` and the new `DeclId`; parameters pass through one.
  That every v1 declaration kind passes through one is *to verify*.
- **Type-ids**: `parse_type_id_into` (34 textual call sites in six
  files) and the two `new`-type-id parsers. It records the written
  type as `Unbound` and leaves the id in a parser field; the caller
  binds it once its expression or declaration exists, the pattern of
  `attr_mark` / `bind_attrs_from`.

### 7.3 v1 and deferred

| in v1 | package |
|---|---|
| variables, fields, bit-fields; parameters (of functions, lambdas, function-type declarators, requires-expressions, `catch`); functions (the return type is `below(function row)`, a trailing return a child); `typedef` names and aliases; non-type template parameters; structured bindings (specifier and ref-qualifier); conversion-function-ids; enum-bases; type parameter defaults | A |
| casts (C-style, named, functional and `T{}`); new-type-ids; `sizeof`, `alignof`, `typeid`, `va_arg`, compound literals, builtin type traits; lambda trailing returns | B |
| type template arguments, default arguments included; base-specifiers; declarator groups (§8.4) | C |

Deferred, each to a backlog row: instantiations and implicit
declarations (no rows, as in every neighbouring table; a client maps
to the pattern); explicit instantiations and specializations written
under another declaration's `DeclId` (in v1 only if they fall out of
the choke point); types in `throw(T)`, type-requirements,
`using enum`, friend type-specifiers, deduction-guide targets,
reflection operands, attribute arguments; the extra tokens of C-only
forms (`[static 4]`, qualifiers in `[]`, K&R lists; the rows and
brackets are recorded); attributes, which are not parts of a written
type and are flagged and cross-linked (§8.3).

## 8. Interaction with the existing tables

The rule: this table stores tokens no other table has, and the ids
or locations that lead to the tables that have the rest.

### 8.1 Written references (§18)

Names inside a type (a type-name, its qualifier's components, a
template name, a member pointer's class, a concept) are entries
there, with their entity; none is stored here. The join is by
location: the entry's `range.lo` lies inside `core`, and
`enclosed_by(d)` narrows the search (*read*; a lookup by location on
`WrittenRefs` is *to verify*, else the view builds one). A member
pointer's cold row stores the `RefQualifier` link of its qualifier's
last component, as `Declarator::id_link` does for a declarator-id
(*read*).

### 8.2 Declaration extents (§19)

`specs_end` and `prefix()` bound the whole decl-specifier-seq; `spec`
here is its type part. The declarator-id is that table's `name` and
`qual`; no name is stored here, and an abstract declarator's
insertion point is derived (the end of the innermost prefix row, of
the innermost `(`, or of the specifier). The switches are
independent: with only this table on a name position is absent, not
guessed.

### 8.3 Expressions and clauses (§21, §27)

- A bound, a `decltype`/`typeof` operand and a `noexcept` operand
  are `ExprId`s with `ExprExtents` ranges. A deferred in-class
  `noexcept(...)` is captured tokens (`Declarator::late_noexcept`,
  *read*): its extent is recorded at capture and the `ExprId` joins
  at replay (*to verify*).
- A template-id's `<`, `>` and commas are the clause-extent table's;
  each type argument's shape is this table's under the same `<`.
- Attribute-specifiers on operators are recorded there as
  `AttrTarget::DeclaratorPart { at }`, `at` being the operator's `*`,
  `&`, `[` or `(` (*read* in `parse_declarator` and
  `parse_declarator_suffixes`): the row's own token is the join key.
- A specifier ending at the first half of a split `>>` ends there by
  `token_range_split` and `Ast::split_greaters` (*read*).

### 8.4 Declarator groups

In `int a, *b;` each declarator has its own written type with the
same specifier tokens. Both get `GROUP`, and a cold table lists the
group, shaped as §18.3.1's (8 bytes per group, 4 per member), so a
client knows that editing the specifier edits every member.

## 9. API sketch and the client's walk

Raw (`kiln_ast::written_types`, locations as stored):
`Ast::written_type(key) -> Option<WrittenTypeId>`, and on the table
`is_on`, `get(id)`, `ops(id)`, `fn_parts(op)`, `all(key)`, `iter()`,
`group(id)`, `dump(ast, sm, main)`.

The client view (`kiln_parse::written_type`), built like
`ClauseExtents::new(ast, sm, interner, lex_opts)` plus the mode of
§4.3; `ByteRange` is `(FileId, u32, u32)` as in §27.1:

```rust
impl<'a> WrittenTypes<'a> {
    pub fn of_decl(&self, d: DeclId, slot: DeclSlot) -> Option<WrittenTypeView<'a>>;
    pub fn all_of_decl(&self, d: DeclId, slot: DeclSlot) -> Vec<WrittenTypeView<'a>>;
    pub fn of_expr(&self, e: ExprId, n: u32) -> Option<WrittenTypeView<'a>>;
    pub fn of_lambda_return(&self, l: LambdaId) -> Option<WrittenTypeView<'a>>;
    pub fn of_base(&self, class: DeclId, i: u32) -> Option<WrittenTypeView<'a>>;
    pub fn of_template_arg(&self, langle: Loc, i: u32) -> Option<WrittenTypeView<'a>>;
}
impl<'a> WrittenTypeView<'a> {
    pub fn kind(&self) -> SpecKind;
    pub fn is_verbatim(&self) -> bool;
    pub fn full(&self) -> Option<ByteRange>;
    pub fn specifier(&self) -> Option<ByteRange>;      // None when split
    pub fn specifier_core(&self) -> Option<ByteRange>;
    pub fn specifier_cv(&self) -> impl Iterator<Item = (Cv, Option<ByteRange>)>;
    pub fn placeholder(&self) -> Option<ByteRange>;    // auto, decltype(auto)
    pub fn constraint(&self) -> Option<ByteRange>;     // C<int> of `C<int> auto`
    pub fn operand(&self) -> Option<ExprId>;           // decltype(e), typeof(e)
    pub fn ops(&self) -> impl Iterator<Item = OpView<'a>>;   // innermost first
    pub fn below(&self, i: usize) -> Option<ByteRange>;      // §3.3
    pub fn declarator_extent(&self, i: usize) -> Option<ByteRange>;
    pub fn layers(&self) -> impl Iterator<Item = Layer>;     // §5
    pub fn group(&self) -> Vec<WrittenTypeView<'a>>;
}
pub enum OpKind { Pointer, MemberPointer, LRef, RRef, Array, Function, Paren }
impl<'a> OpView<'a> {
    pub fn kind(&self) -> OpKind;
    pub fn range(&self) -> Option<ByteRange>;          // own extent
    pub fn token(&self) -> Option<ByteRange>;          // * & && [ (
    pub fn close(&self) -> Option<ByteRange>;          // ] )
    pub fn cv(&self) -> impl Iterator<Item = (Cv, Option<ByteRange>)>;
    pub fn qualifier(&self) -> Option<ByteRange>;      // C:: of C::*
    pub fn bound(&self) -> Option<ExprId>;
    pub fn params(&self) -> &'a [DeclId];
    pub fn exception_spec(&self) -> Option<(ByteRange, Option<ExprId>)>;
    pub fn trailing_return(&self) -> Option<WrittenTypeView<'a>>;
    // also: ref_qualifier, arrow, has_attributes
}
```

The walk for "rewrite `T*` to `std::unique_ptr<T>`": `of_decl(d,
Declared)`; pick the `Pointer` row (through `layers()` when starting
from a semantic layer); if `below(i)` is `Some`, replace `below(i)`
plus the row's `range()` with the wrapped pointee text; if `None`,
decline or rebuild the declarator from the rows. "Remove this
`const`": its token range from `specifier_cv()` or `OpView::cv()`.
"Rewrite the return type": `below(function row)`, or
`trailing_return().full()`.

The dump (`-fkiln-dump-written-types`, harness directive
`written-types: <golden>`) prints one line per written type and an
indented line per row, positions as spelling line:column, like the
neighbouring dumps.

## 10. Tests and phasing

### 10.1 Tests

1. **Token accounting** (the round-trip oracle). For every verbatim
   written type, lex its `full` range again and require the token
   sequence to equal the one rebuilt from the table: the specifier's
   tokens, then the declarator in declarator syntax (prefix rows
   right to left, the name or nothing, suffix rows left to right,
   each `Paren` around what it encloses), with nested parts
   (parameters, bound, operand, trailing type, attributes) as opaque
   runs between stored tokens. Equality proves every token belongs
   to exactly one part, parts are ordered and disjoint, and each
   stored location starts a token of the expected kind. It runs under
   an environment switch over any input, like the function-name
   table's self-check (§24.7), so the conformance corpus and the
   library headers are its data; §18.8 is the exemplar.
2. **The semantic walk** of §5, asserted in debug builds on the same
   inputs.
3. **clang 19 comparison** where both have the fact. `clang-query-19`
   is installed and prints each `TypeLoc`'s kind and range
   (*observed*). A script compares, per declaration: the count and
   order of operator and paren nodes; the end of each node's range
   (clang ends a declarator node at its last token's start, as a
   row's own extent does: column 45 in the first shape); `decltype`
   ranges. Not comparable: cv-qualifier positions, the leading `auto`
   of a trailing-return function, the begin of a qualified type, and
   macro cases (clang reports spelling locations, kiln `None`).
   Single token locations (`getStarLoc`) are not in that dump;
   whether a plugin is worth it is *to verify* once test 1 runs.
4. **Exactness negatives**: a macro body token, a macro argument, an
   empty macro, a pasted token, `#include`, `#if` and `#pragma`,
   each inside a specifier, inside an operator and between two
   operators, give `None` in `Verbatim` mode for exactly the parts
   touched and the house-rule answer in `Mapped` mode.
5. **Client edit tests** (`crates/kiln_parse/tests/written_types.rs`):
   apply the edits of §9 as text; `clang++-19 -fsyntax-only` must
   accept the result with a `static_assert` on the new type, as the
   clause-extent tests re-check their removals.
6. **Carriage and cost**: a snapshot round trip and a module image
   test (the dump compared unordered, §19.7); `-fkiln-memory-report`
   and peak RSS on `<bits/stdc++.h>`, the synthetic unit of §19.8 and
   the nested template-id benchmark, on and off; off must leave the
   memory report byte-identical.

### 10.2 Packages

| | content | needs |
|---|---|---|
| A | the table, switch and dump; the event counter and verbatim bits; the transient locations; recording at the declarator choke point; the view; tests 1, 2, 4 and the cost half of 6; the spec section | |
| B | type-ids at `parse_type_id_into` and the `new` parsers, bound to expressions and lambdas | A |
| C | template arguments, base specifiers, declarator groups; cost on the nested template-id benchmark | A |
| D | PCH snapshot carriage (inside A if an `Ast` field cannot be left out of a snapshot, *to verify*) | A |
| E | module image carriage | A, D |
| F | the clang comparison harness over the conformance corpus; client edit tests | A, then grows with B and C |

B to F run in parallel after A. B and C both edit `decl.rs` around
`parse_type_id_into`; A lands the bind helper they share.

## 11. Open questions

For the maintainers:

1. **Default mode.** The view defaults to `Verbatim` with `Mapped`
   available; the views of §21, §26 and §27 offer only the mapped
   rule. Should they gain the bit later, or is it particular to type
   edits?
2. **Memory fallback.** If package A measures above the
   declaration-extent table's share, is the guided re-lex of §2.2
   (c) acceptable for verbatim types, given §27.3?
3. **The event counter** touches the preprocessor and the token
   window for one table. Acceptable, or decide verbatim at view time
   from the token table (not on `Ast`, not carried)?
4. **Transient locations when off**: unconditional `Loc` moves (the
   note's assumption) or behind the branch?
5. **Module images**: is "no rows for imported declarations"
   acceptable between packages A and E?
6. **`Unbound` rows**: keep type-ids no v1 site binds (reachable by
   `iter()`, counted in memory) or drop them at the end of the parse?

For the client:

7. **Macro arguments.** `WRAP(int *) p;` gives `None` in `Verbatim`
   mode although the mapped rule places the `*` inside the argument.
   Is `None` what you want there?
8. **Split specifiers.** For `const static int x;` you get `core`
   and the `const` token but no specifier range. Enough, or do you
   need the interleaved non-type specifiers listed?
9. **Non-contiguous inner types.** When `below(i)` is `None`, do you
   want a helper returning the pieces (left part, hole for the
   declarator, right part)?
10. **Attributes and nullability keywords** after a `*`: excluded
    from the operator's range and flagged. Should the range include
    them?
11. **Adjusted parameters** (`void f(int a[3])`): the rows say
    `Array`, the type says pointer. Is the written shape plus a flag
    right?
12. **Expression operands**: casts and `new` lead package B. Must
    `sizeof`, `alignof`, `typeid` and the traits ship with them?
13. **Declarations written twice under one id**: last writing by
    default and all on request, or always all?
