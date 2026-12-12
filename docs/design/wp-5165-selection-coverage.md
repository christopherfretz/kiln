# WP-5165 Selection coverage of pattern sites: design note

Downstream refactoring tooling decides ties from the recorded selections of a pattern site: which
declaration the dependent name picked in each instantiation (`specs_of`, the keyed rows of §18.14).
At a site with no rows the records cannot tell "every instantiation was recorded and none selected
anything here" from "no substitution ever read this copy of the name". This note decides what kiln
answers there. References are to spec/ast.md unless they name the standard.

```cpp
namespace legacy {
struct X {};
constexpr bool operator==(X, X) { return true; }
template<class T> bool test(T) requires (T{} == T{});                    // 4:46
template<class T> bool test(T) requires (T{} == T{}) { return true; }    // 5:46
bool b = test(X{});                                                      // variant 2 only
}
```

Both `==` are `PatternNode::Oper` entries with a found set. Without the call both have no rows. With
it, 4:46 has one row (and one under `sat:test<X>`, `unaccounted=0`) and 5:46 has none;
`spec_misses()` is empty either way. Satisfaction reads the first declaration's requires-clause
only, and §18.9.1 says so in prose ("a client maps it by position"). Nothing typed says it.

## 1. Decisions

1. **Both answers, one query.** `selection_coverage(site)` answers `Complete` or
   `Incomplete(gap)` (the per-site answer), and it is defined over `selection_group(site)`, a typed
   mapping between the copies of one written name in the declarations of one entity.
2. **The mapping is a group, not an arrow to a canonical site.** The members are *twins*. The
   selections of a site are the union of the rows of its group. Which copy kiln reads is not uniform
   (§2), differs from clang, and can split the rows of one name over two copies; a union is true for
   every choice and stays true when the choice is changed.
3. **Twins are paired by kiln's own equivalence check, never by spelling**: the two parts' roots
   are compared with `Ast::exprs_equivalent` (expressions) or canonical type identity (types), then
   their entries are aligned one to one under a closed per-pair check that includes equal
   definition-time found sets. Anything not established leaves the group *open*: the query returns
   `Incomplete` and no mapping.
4. **`Complete` is a closed rule over evidence the tables already hold** (§4.3): a classified
   position, a closed group, no applicable miss, no open key account over the group's parts, no
   unrecorded source, no uncovered kind, no instantiation started while recording was suspended.
   Everything else is `Incomplete` with a typed reason. Complete with no rows means: no completed
   substitution of this unit resolved the name.
5. **Fail closed twice**: the rule itself answers `Incomplete` wherever a table is silent, and
   `KILN_VERIFY_WRITTEN_REFS=1` adds three end-of-unit checks (§6) that turn a wrong `Complete` into
   `drv_verify_written_refs`.
6. **Nothing is recorded for the query.** It reads entries, region spans (§18.14.11),
   redeclaration chains, found sets, rows, misses and key accounts. It needs
   `-fkiln-written-ref-keys` (the spans exist only then); without keys every site answers
   `Incomplete(KeysOff)`. Step 1 adds region spans for the declaration parts that have none today.
7. **Token-less selections are answered per holder** (`holder_coverage(decl)`), with part twins as
   their mapping.
8. **Carry needs no new section**: the answer is derived from what PCH snapshots and module images
   already carry; a declaration whose region was not carried opens its groups.
9. **Kiln keeps sweeping the copies it sweeps today.** Making the swept copy follow
   [temp.res.general]/1 everywhere, and the rows of the redeclaration pass follow the first
   declaration's lookup, are follow-ups (§10); the group answer does not wait for them.

## 2. Inventory: which copy a substitution reads

"Swept" is the copy whose entries get rows. Every line was run with the entity instantiated, at
clang compat 19 and 22 (kiln gave the same answer in both), and against clang 19 and clang 22 with a
failing variant to see which copy each reports. `first` is the first declaration, `def` the
definition, `in-class` the member-specification's declaration.

| written part, declared more than once | kiln sweeps | clang 19 | clang 22 | the other copy in kiln | mismatch |
|---|---|---|---|---|---|
| trailing requires-clause, function template | first | def (latest) | first | no rows, no miss | a different template ([temp.over.link]/6) |
| template-head requires-clause, type-constraint, function template | first | latest | first | no rows, no miss | a different template |
| type of a constant template parameter, function template head | first | latest | latest | no rows, no miss | a different template |
| template-head requires-clause, class template | the declaration the use names (declared, then defined: the rows of one name split over both copies) | def once defined | def once defined | rows of the other uses | error (kiln, clang) |
| template-head requires-clause, variable template | first | def | def | no rows, no miss | error |
| partial specialization, declared then defined: argument list and head | def | def | def | no rows, no miss | a different partial specialization |
| declarator-id of an out-of-line member of a partial specialization (`P<T, typename T::type>::f`) | never | never | never | (the argument list of the partial specialization has the rows) | does not match |
| `noexcept`, function template | first | def | def | no rows, no miss | error (kiln, clang) |
| `noexcept`, member of a class template, defined out of line | in-class | in-class | in-class | no rows, no miss | error |
| return and parameter types, function template | first during deduction; each other declaration at its own occurrence when the definition is instantiated (redeclaration pass, §18.9.1) | latest | latest | declared twice and never defined: the second copy has no rows and no miss | a different template |
| return and parameter types, member defined out of line | in-class, then the definition's own (redeclaration pass) | in-class | in-class | - | does not match |
| trailing requires-clause and member template head, member defined out of line | in-class | in-class | in-class | no rows, no miss | does not match |
| underlying type of a member enumeration, opaque in class, defined out of line | in-class | in-class | in-class | no rows, no miss | error in kiln, accepted by clang |
| declared type, variable template and static data member | each declaration at its own occurrence; the definition's first | first | first | - | error |
| friend redeclaration, in a plain class, of a namespace-scope function template | first | first | first | no rows, no miss | a different template |
| function contract specifiers (C++26) | def | - | - | the first declaration's copy: no rows, no miss | - |

Written once by rule, so they have no other copy: a default template argument ([temp.param]; an
inherited one has its row where it was written), a default function argument of a function template
or of a member of a class template ([dcl.fct.default]/4, /6; adding one later is diagnosed), an
*explicit-specifier* (in-class only), a function body, mem-initializers, an initializer, a
base-clause and a member-specification. A deduction guide cannot be redeclared; its sites have rows.
A hidden friend function template defined in a class template has rows for its requires-clause and
body; a friend function template *declaration* in a class template stays on the "Not covered yet"
list of §18.9.1 with the three other entries there.

Two more findings bear on the design:

- **Definition-time lookup differs between copies.** With `long pick(long);` before the first
  declaration of `template<class T> auto sel(T t) -> decltype(pick(t));` and `int pick(int);` before
  its definition, `sel(W{})` (`W` converts to `int`, no associated namespace reaches `pick`) is
  `long` in kiln and `int` in clang 19 and 22. Kiln follows [temp.res.general]/1 here. Its
  redeclaration pass then records, for the same specialization, a row at the definition's `pick`
  that selects `pick(int)`: a selection the program did not make.
- **No declaration is "the" swept one.** First, latest, named, definition and in-class all occur,
  and clang 19, clang 22 and kiln disagree line by line.

**The standard.** Declarations of one function template have *equivalent* signatures, heads and
requires-clauses ([temp.over.link]/6, /7); expressions are equivalent when they satisfy the
one-definition rule up to the names of template parameters, and for a dependent name only the name
counts, not what lookup finds (/5). What lookup finds is settled by [temp.res.general]/1: a name in
a declaration `D` of a template is looked up from a declaration that is `D` or reachable from it and
from which no other declaration containing the usage is reachable: a first declaration that
contains the usage. Functionally equivalent but not equivalent declarations are ill-formed, no
diagnostic required (/7): kiln's check calls them different templates, so they never share a group.
[except.spec], [dcl.enum], [temp.class.general] and [dcl.contract.func] require the other parts to
agree. So the copies of a part are interchangeable *given the same definition-time lookup*, and no
rule makes an implementation read a particular one except through that lookup.

## 3. Why a group

An arrow "unswept site -> swept canonical site" needs a canonical copy. There is none today (§2):
for a class template declared, used, defined and used again, the rows of the head's `==` are split
between the two copies, and each copy alone under-reports. Fixing the swept copy first would put a
conformance change in front of every answer, and clang offers no single model to follow.

A group answers the question the tooling has. Editing one copy of a name means editing all of them
(the declarations must stay equivalent), and the selections that edit must preserve are those any
copy was read for. The union is independent of which copy was read, so it is right today and after
a change of the swept copy.

## 4. Definitions

### 4.1 Parts and twins

A **pattern site** is a `DEPENDENT` main-table entry. A **part** is a run of entries of one written
declaration that a substitution step reads as a unit: a `RegionSpan` of that declaration, named by
`(decl, part, index, ordinal)`, where `ordinal` counts the declaration's spans of the same `part` and
`index` in source order (a head with a type-constraint and a requires-clause, then a trailing
requires-clause: `Constraint` ordinals 0, 1, 2). A template parameter's own spans repeat spans of
the declaration whose head declares it; the part belongs to that declaration.

Part kinds are closed and of two classes:

- **twin kinds**, which several declarations of an entity may write: `NttpType(i)`, `TtpParams(i)`,
  `Constraint`, `ReturnType`, `ParamType(i)`, `Noexcept`, `Args` (a partial specialization's
  argument list; step 1 also records the copy in the declarator-id of each out-of-line member as an
  `Args` span of that definition), and three new ones: `DeclType` (the declared type of a variable,
  static data member or variable template), `EnumBase` and `Contract(i)`;
- **unique kinds**, written by one declaration by rule: `DefaultArg(i)`, `AliasType`, `Explicit`,
  `BaseClause`, `VarInit`, `ConstexprBody`, and two new ones, `Body` (function body with
  mem-initializers, when no `ConstexprBody` span covers it) and `Members` (a member-specification).

Two parts of a twin kind in two declarations of one entity (`Ast::redecls_of`; for the `Args` of
an out-of-line member, the declarations of the partial specialization it names) **pair** when they
have the same `(part, index, ordinal)` and both legs hold:

1. **Equivalence** (kiln's check). Their roots, the requires-clause, constraint, `noexcept` operand
   or contract expressions, or the written types, are equivalent: `Ast::exprs_equivalent`, or
   identical canonical types. This is the check that made the declarations one entity or would have
   diagnosed them; the query runs it again on the two roots and does not rely on the chain.
2. **Alignment**. The spans have the same length, and for each offset the two entries agree in
   role, flags, lookup kind and qualifier shape (a qualifier inside the span at the same offset, one
   outside it the same entry); a non-dependent pair names the same declaration after `Ast::first`,
   or template parameters at the same depth and index, or function parameters at the same position;
   a dependent pair has the same `found_set_id`.

Leg 1 is the authority: spelling plays no part, and `sizeof(T) == 4` against `sizeof(T) == 8`
aligns but is not equivalent. Leg 2 only maps entry to entry and catches what leg 1 does not see:
different sugar for one canonical type (the entries do not line up) and different definition-time
lookup (§2). The **twins** of a site are the entries at its offset in every part paired with its
part; the **group** is the site and its twins. A group is **closed** when every other declaration of
the entity either pairs or does not write the part (a declaration without the span has no copy), and
**open** when one has no region table or fails a leg. A site in a unique part, or whose entity has
one declaration, is a closed group of one.

### 4.2 Why twins select alike

What a substitution resolves at a dependent name is a function of the name, its definition-time
found set and using-directive paths, the substituted operands and qualifier, and the instantiation
context (the point of instantiation for argument-dependent lookup, the entity for access). Twins
share the first two by leg 2, the third by leg 1 (equal canonical structure substitutes to equal
operands), and the fourth because both parts belong to one entity and are substituted for one
specialization or key. So the rows recorded at whichever copy was read are the selections of every
copy. §6 tests this instead of trusting it.

### 4.3 Complete

`selection_coverage(s) == Complete` means: **for every substitution of a part of `s`'s group that
this unit completed, or that a carried prefix or image completed, each resolution made at the name
is a row (`specs_of` or keyed, any outcome) of a member of the group.** No rows in the group: no
completed substitution resolved the name. A failed substitution has no rows by §18.9.3; its
evidence is the attempt keys of §18.14.12, which count as rows where they exist.

The answer is `Complete` exactly when none of these holds, tested in this order:

| gap | when |
|---|---|
| `NotPattern` | the entry is not `DEPENDENT` |
| `KeysOff` | no region spans were recorded |
| `UnitErrors` | the unit had an error (declarations that failed to match are not chained) |
| `Unrecorded` | `unrecorded()` names a source that covers a member's declaration (§18.10.3) |
| `SuspendedInstantiation` | an instantiation started while recording was suspended (§5) |
| `UnclassifiedPosition{owner}` | the owner has several declarations and no span holds the site |
| `OpenGroup{decl, why}` | `why`: `NoRegion`, `NotEquivalent`, `Shape`, `Found{at}` |
| `Uncovered{kind}` | the site or a twin is of a kind §18.9.1 lists as not covered |
| `Miss{index}` | the strongest `spec_misses()` element that applies to a member |
| `KeyAccount{key}` | a committed key over a part of the group has `unaccounted() != Some(0)` |

A miss applies as §18.9.4 already says, "to its owner or occurrence": it is owned by the
translation unit, or its `at` is a member's range start, or its `spec` is a declaration,
specialization or template of an entity that owns a member. The index is reported so that a client
applies its own `SpecMissFrame` filter. A key is "over a part" when its region declaration
(`subst_region_decl`) is a declaration of the group and `RegionPart::belongs_to(kind)` holds.

`holder_coverage(d)` is the same rule one level up, for token-less selections (§18.15), which have
no pattern entry: `Complete` when every part of every declaration of `d`'s entity is in a closed
group and no unit-wide gap, applicable miss, open account or uncovered kind exists for the entity.
Then the token-less rows whose `holder` is a declaration or specialization of the entity are every
implicit selection its completed substitutions made. `Ast::stmt_oper_routes_complete` still answers
for the routes of a dependent range-for.

## 5. Soundness

A wrong `Complete` needs a resolution with no row. The ways one can arise, and what closes each:

- **Another copy was read.** Its rows are in the group, or the group is open.
- **A copy that no rule classifies** (a position outside every span of a declaration that has
  twins): `UnclassifiedPosition`. Sites of single-declaration entities need no span.
- **A recording site could not place its row**: a miss, by the contract of §18.9.1 ("a covered
  recording site accounts for every concrete resolution").
- **A site kind that records nothing**: the "Not covered yet" list becomes a typed predicate
  (`Uncovered`), one variant per entry, removed when the entry is fixed.
- **Suspended recording.** Five places switch recording off (`set_on(false)`, four of them with
  `set_pattern_nodes(false)`): the comparison of a member template redeclaration's constraints while
  its class is instantiated, the friend constraint form check, the alias key root replay, the
  retyping of an instantiated body's parameters from its definition's parameter types, and the
  operator-lookup probe of the known-divergence check. Each is a comparison, a probe, a replay of a
  substitution recorded under its own key, or a second substitution of a twin part whose first is
  recorded: none makes a selection of the program that another row does not hold. What they can do
  is start an instantiation that commits (a class completed for a comparison), which would then
  record nothing and note no miss (`note_spec_miss` returns early). The table counts those: the
  frame push of an instantiation that defines a specialization, while the unit records and
  recording is suspended, bumps `suspended_instantiations` (one branch on an existing path). Nonzero
  is `SuspendedInstantiation` for every site, as a miss owned by the translation unit is. Names
  recorded with pattern nodes suspended and never instantiated (thread-safety attribute arguments,
  §18.8) select nothing; the partition check of §6 lists them as their own class.
- **SFINAE contexts.** Rows of a failed deduction are dropped and its keys become attempts
  (§18.9.3, §18.14.12); the definition counts completed substitutions and treats attempt rows as
  rows. `subst_not_completed(kind)` stays the count of what closed without a key. A selection place
  with `PLACE_INCOMPLETE` is a statement about where a key was tried and is read with this answer,
  not replaced by it.
- **Memoized satisfaction and substitution.** A cache hit resolves nothing new; rows are one per
  distinct resolution, a hit copies the recorded lookups under the current owner (§18.9.2), replays
  carry their misses verbatim, and snapshots carry the facts with the caches. The hole would be an
  entry filled while recording was off and hit while on. A prefix or image made without recording is
  `Unrecorded`. Inside the unit, a cache insert made while suspended is counted with the
  instantiations above (same counter, same gap) unless the cache keeps no entry from a quiet window;
  step 5 settles which per cache and tests it.
- **Constant evaluation** resolves no pattern name itself. An instantiation it starts records as
  any other and is counted if it starts in a quiet window. How a keyed substitution's value depends
  on the bodies an evaluation read is in the key's account (§18.14.11), which the rule reads
  (`KeyAccount`). `Complete` says nothing about which bodies were read; `ConstexprBody` keys do.

## 6. Verify mode

Under `KILN_VERIFY_WRITTEN_REFS=1`, at the end of the unit, with keys on:

1. **Partition.** Every `DEPENDENT` entry whose owner has more than one declaration lies in exactly
   one innermost span, or is of a listed never-instantiated class; a span of a twin kind exists on
   every declaration that writes the part (checked from the AST: a declaration with a
   requires-clause, a `noexcept` operand, a dependent declared type, ... has the span). A fault
   names the entry.
2. **Twin sweep.** For each closed group of two or more and each specialization or key with a row
   in it, the parts that were not read are substituted quietly with the same arguments, and the
   selection at each twin is compared with the row. A difference is a fault: it refutes §4.2 for
   that pair. A twin part whose substitution fails where the read one succeeded is a fault too.
3. **Quiet windows.** `suspended_instantiations` must be zero unless the window is on a fixed
   list of windows that restore recording for what they start.

A self-check in the manner of `spec_misses`: `WrittenRefs::coverage_census(ast)` returns counts per
answer and gap, the dump prints them as `coverage-census` lines, and a corpus run compares them with
a baseline so that a rise in any `Incomplete` class shows up as a diff.

## 7. Cost

Off, or with written references on and keys off: nothing is recorded or allocated; the one new
branch is the quiet-window counter on the instantiation frame push. With keys on: step 1 records
spans the tables lack today, 12 bytes each, for non-template members of class templates (signature
parts), variable templates and static data members, member enumerations, contracts, out-of-line
declarator-ids, and one `Body` or `Members` span per templated definition. The query builds an
index on demand (per entry, the innermost span; per declaration, its open keys; per miss, its
owners): O(entries + spans + keys + misses) time, 4 bytes per entry, dropped by the client.

Measured on `bits/stdc++.h`, `kiln++ -std=c++20 -fsyntax-only`, unoptimized build, three runs each,
the prototype (the query and its dump, no new span) against its base:

| run | base wall, min (range) | prototype wall, min (range) | base peak RSS | prototype peak RSS |
|---|---|---|---|---|
| plain | 17.16 s (17.16-19.10) | 17.34 s (17.34-19.90) | 109.6-110.3 MiB | 110.2-112.6 MiB |
| written references and keys | 25.24 s (25.24-32.33) | 26.19 s (26.19-27.98) | 145.1-153.0 MiB | 150.0-151.7 MiB |
| written-reference dump | - | 35.67 s, 306.9 MiB | | |
| the same with the index and one query per pattern site | - | 36.51 s, 304.6 MiB | | |

The differences are inside the run-to-run spread: with no query the prototype executes no new code.
Building the index and answering all 38,357 pattern sites of the unit cost under a second in an
unoptimized build and no measurable memory. Their answers: 31,153 `Complete` (13,512 in a recorded
part, the rest in entities with one declaration), 6,918 `UnclassifiedPosition` (mostly bodies and
signatures of members declared in class and defined out of line: step 1), 265 `KeyAccount`, 13
`OpenGroup{Shape}` and 8 `OpenGroup{NoRegion}`. 48 sites have twins. The `Shape` sites are real:
`swap` for arrays is declared returning `__enable_if_t<__is_swappable<_Tp>::value>` and defined
returning `typename enable_if<__is_swappable<_Tp>::value>::type`, one canonical type through two
spellings.

## 8. Carry

A PCH snapshot carries entries with their ids, rows, misses, keys with accounts, found sets and the
region table whole (§18.10.1, §18.14.5); a module image carries them per declaration and withholds a
region whose spans are not contiguous after import (§18.14.5). The query therefore runs unchanged on
carried declarations and across the boundary (a prefix declares, the main file defines):

- new `RegionPart` values and the counter ride the existing sections; the snapshot format and
  `IMAGE_VERSION` advance, and a restore rejects an unknown part as today;
- a declaration without a region table (a keys-off prefix or image, a withheld region) opens every
  group it belongs to (`OpenGroup{NoRegion}`); `Unrecorded::{Prefix, PrefixKeys, Module, ModuleKeys}`
  give `Unrecorded` for the sites they cover;
- `suspended_instantiations` is carried and added, so a quiet instantiation in a prefix fails the
  consumer's answers too;
- validation on load: the existing region checks (in range, ordered, no duplicate), plus, under verify,
  the partition check over carried declarations. Legs 1 and 2 are computed by the consumer, never
  carried, so a stale or forged pairing cannot be loaded.

## 9. Plan

1. **Spans.** Record the new parts (§4.1) and the missing spans of existing parts on every written
   declaration, keys on only; `RegionPart::belongs_to` is false for the new parts in every key
   kind, so no key account changes. Extend the region dump and the carry sections.
2. **Roots.** A read API from a part to its root (`Ast` already holds each: the requires-clauses,
   `TemplateParmInfo::constraint`, the exception specification, the written types, the contracts).
3. **Query.** `SelectionCoverageIndex`, `pattern_part_of`, `selection_group` (`twins`, `parts`),
   `selection_coverage`, `holder_coverage`, in `kiln_ast`; `-fkiln-dump-selection-coverage` prints
   `coverage  <pos>  complete|incomplete(<gap>) part=<part>[<index>] twins=<pos,...> rows=<n>`
   and the census.
4. **Typed uncovered list.** `Uncovered{kind}` from the §18.9.1 list.
5. **Quiet windows.** The counter; per cache, either no entry survives a quiet window or the insert
   counts; tests for a class completed inside a comparison.
6. **Verify.** Partition, twin sweep, quiet windows; run the written-reference corpus and the
   library headers under it.
7. **Tests and spec** (§18.18 below; §18.9.1's "maps it by position" sentences point to it).

Conformance matrix, each at compat 19 and 22, keys on (P: the prototype gives this answer now):

| case | expected |
|---|---|
| the example, no call: 4:46, 5:46 | `Complete`, twins of each other, 0 rows (P) |
| the example, with the call: 4:46, 5:46 | `Complete`, twins, the group has the `test<X>` row and its key row (P) |
| head requires-clause, type-constraint, constant parameter type, redeclared function template | `Complete`, twins (P) |
| class template head, used before and after the definition | `Complete`, the group has both uses' rows (P) |
| `noexcept`, return and parameter types, function template declared and defined | `Complete`, twins (P) |
| declared twice, never defined, used unevaluated | `Complete`, twins, rows at the first copy (P) |
| partial specialization declared then defined | `Complete`, twins (P) |
| out-of-line member: requires-clause, member template head | `Complete`, twins (P) |
| out-of-line member: `noexcept`, types; variable template; member enumeration; contracts; declarator-id of a partial specialization's member | `Complete`, twins (after step 1; `UnclassifiedPosition` now, P) |
| `pick(long)` / `pick(int)` between the declarations | `OpenGroup{Found}` at both copies (P) |
| a requires-clause that differs in a literal only, in a class template redeclaration | error; `UnitErrors` |
| one copy through an alias, the other spelled out | `OpenGroup{Shape}` |
| a friend function template declaration in a class template | `Uncovered` |
| a keys-off prefix declares, the main file defines | `OpenGroup{NoRegion}` in the main file, `Unrecorded` in the prefix |
| keys off | `KeysOff` |
| a miss owned by the specialization | `Miss` at every site of the entity |

Spec section to write:

> ### 18.18 Selection coverage of pattern sites (WP-5165)
>
> With `-fkiln-written-ref-keys`, `WrittenRefs::selection_coverage(ast, ix, id)` says whether the
> rows of a `DEPENDENT` entry account for every resolution made at the name it writes.
>
> **Parts.** Every region span (§18.14.11) of a written declaration is a part `(decl, part, index,
> ordinal)`. Twin kinds: `NttpType`, `TtpParams`, `Constraint`, `ReturnType`, `ParamType`,
> `Noexcept`, `Args`, `DeclType`, `EnumBase`, `Contract`. Unique kinds: `DefaultArg`, `AliasType`,
> `Explicit`, `BaseClause`, `VarInit`, `ConstexprBody`, `Body`, `Members`. The declarator-id of an
> out-of-line member of a partial specialization is an `Args` part of the member's definition, a
> twin of the partial specialization's.
>
> **Twins.** Two parts of a twin kind in two declarations of one entity pair when their `(part,
> index, ordinal)` agree, their roots are equivalent (`Ast::exprs_equivalent`, or identical
> canonical types), and their entries align: equal count; per offset equal role, flags, lookup kind
> and qualifier shape; non-dependent entries naming one declaration or parameters at one position;
> dependent entries with one `found_set_id`. The twins of an entry are the entries at its offset in
> the paired parts. `selection_group` returns them, or the reason the group is open. Kiln substitutes
> one copy of a part per specialization or key and does not say which; the rows of a name are the
> rows of its group.
>
> **Complete.** For every substitution of a part of the group that the unit, a carried prefix or an
> image completed, each resolution at the name is a row of a member of the group. No rows: none
> resolved it. Otherwise the answer is `Incomplete(gap)`, the first gap that holds (the gap
> table above, in its order).
>
> **Token-less selections.** `holder_coverage(ast, ix, d)`: complete when every part of every
> declaration of `d`'s entity is in a closed group and no gap applies to the entity.
>
> **Verify.** `KILN_VERIFY_WRITTEN_REFS=1` checks the partition, sweeps the unread twins and
> requires `suspended_instantiations == 0`; a fault is `drv_verify_written_refs`.
>
> **Cost and carriage.** No recording beyond the spans; the index is built by the client. Snapshots
> and images carry the spans and the counter; pairing is computed by the consumer.

## 10. Open questions

1. **The swept copy.** [temp.res.general]/1 gives the first declaration that contains the usage.
   Kiln reads the named declaration for a class template head, the definition for a partial
   specialization and for contracts, and the definition's type first for variables. Should every
   part follow the rule? It would let `OpenGroup{Found}` become a directed answer (the first
   declaration's rows govern), and it changes diagnostics where clang 19 and 22 read the latest.
2. **Rows of the redeclaration pass.** A row at a non-first declaration's own occurrence comes
   from that declaration's lookup and can name a function the program does not call (§2). Drop
   those rows when the found sets differ, or record them from the first declaration's set?
3. **Keys as a requirement.** Region spans exist only with keys. Recording the twin-kind spans
   with written references alone would answer without keys, at a parse-time cost for every client
   of the table.
4. **Narrower misses.** "Owner or occurrence" makes one miss in a body open every site of the
   entity. A miss whose `at` is exactly another entry's start could be that entry's alone; this needs
   each recording site's anchor to be audited first.
5. **Token-less sites below the holder.** A per-part answer and a node-to-node pairing (a parallel
   walk of two equivalent roots) would let a client map an implicit conversion in an unread
   `noexcept` operand to its row. Is the holder answer enough until a client needs that?
6. **Member enumerations.** Kiln rejects an out-of-line definition whose dependent underlying type
   differs from the in-class declaration's (`decltype(T::a)` against `typename T::type`); clang
   accepts it. `EnumBase` twins assume kiln's rule.
7. **Thread-safety attribute arguments** are parsed with pattern nodes suspended and never
   instantiated; they are outside the answer until attributes are instantiated.

## 11. Prototype

`wp-5165-selection-coverage.prototype.diff` holds the query over today's spans: the index, parts,
leg 2 of the pairing, the group, the rule with `KeysOff`, `Unrecorded`, `UnclassifiedPosition`,
`OpenGroup` (`NoRegion`, `Shape`, `Found`), `Miss` and `KeyAccount`, and a dump under
`KILN_DUMP_SELECTION_COVERAGE=1`. It does not have leg 1 (it relies on the redeclaration chain), the
position check for function parameters, `UnitErrors`, `Uncovered`, the counter, the new spans,
`holder_coverage` or the verify checks.
