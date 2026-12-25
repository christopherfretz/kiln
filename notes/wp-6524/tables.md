# Tables of the pass (WP-6524)

Not for landing. "Main" is the merge base of this branch, "head" the reviewed
head 55b9e1f896, "cure" the head with the token rule: a qualifier with anything
but identifiers and `::` in the text is not read, and gets main's answer.

## The pass under the list contract

Each program has a list of moved declarations. The edited text writes a listed
name as its new name and keeps every other name. A row compares the entities
that the moved using-declaration names before (under the plan) and after (in the
edited program), by identity key.

Head and cure give the same answer in all 12,870 programs, and compatibility
levels 22 and 19 give the same answers.

Set A, 11,970 programs: seven targets (function, function template, class member,
class, `enum class` by `using enum`, its enumerator, variable) in the source, in
a member namespace or in an inline one; the target listed, its namespace listed,
or neither; five pairs of namespaces; up to eight ways to write the qualifier;
functions and function templates also with an overload at the destination.

| Main | Head, cure | Entities after | Programs |
|---|---|---|---|
| `Ok` | `Ok` | same | 3,285 |
| `Ok` | `Ok` | **different** | 180 |
| refuses | `Ok` | same | 1,365 |
| refuses | `Ok` | **different** | **120** |
| refuses | refuses | - | 7,020 |

Set B, 620 programs: another listed function lands beside the target, or only one
of two named functions is listed.

| Main | Head, cure | Entities after | Programs |
|---|---|---|---|
| `Ok` | `Ok` | same | 88 |
| `Ok` | `Ok` | **different** | 132 |
| refuses | `Ok` | same | 176 |
| refuses | `Ok` | **different** | **224** |

Set C, 280 programs: another listed entity with the target's name lands where a
using-directive of the named namespace reaches it.

| Main | Head, cure | Entities after | Programs |
|---|---|---|---|
| `Ok` | `Ok` | same | 10 |
| `Ok` | `Ok` | **different** | 5 |
| `Ok` | `Ok` | edited program does not compile | 25 |
| refuses | `Ok` | **different** | **5** |
| refuses | `Ok` | edited program does not compile | 25 |
| refuses | refuses | - | 210 |

## The rows where main refuses, the head says `Ok`, and the set differs: 349

| What is listed | Programs |
|---|---|
| the target | 120 |
| not the target, but another function that lands where the qualifier reaches | 185 |
| one of the two functions that are named | 44 |

A target that is **not** listed gives a differing row only if another listed
function lands in a namespace that the qualifier names or reaches. Without one
(set A) it gives none.

Only functions and function templates occur. For the other targets a second
entity under the name is refused, or the edited program does not compile.

Values, all 349 before and after the move in clang 19 and 22 and g++ 13 and 14
(the four agree in every row), through two calls of the moved declaration:

| After the move | Programs |
|---|---|
| compiles, and a call gives another value | 334 |
| a call is an error | 15 |

The mangled names (clang 22, g++ 14), read for one program of each kind, show the
same: `old::h(int)` before,
`neu::h(long)` after.

## Main's own wrong `Ok`

The same rows where the destination has nothing under the name: 317 programs,
302 of them silent. `programs/main-ok.*`, `main-ok-target-stays.*` and
`main-ok-half.*` are the smallest ones.

| Program | `mv::h(1L)` before | after |
|---|---|---|
| `main-ok` | 1 | 7 |
| `main-ok-target-stays` | 1 | 7 |
| `main-ok-half` | 7 | 1 |

## The token rule, 1,976 programs, one form of qualifier each

| Main | Head | Cure | Edited text | Programs |
|---|---|---|---|---|
| refuses | `Ok` | `Ok` | right | 124 |
| refuses | `Ok` | refuses | wrong | 214 |
| refuses | `Ok` | refuses | right | 243 |
| `Ok` | refuses | refuses | wrong | 38 |
| `Ok` | refuses | `Ok` | wrong | 104 |

The other programs get one answer from all three. The list contract changes none
of these numbers: no program of this set, and none of the 3,856 of the sets
before it, writes the source namespace as a component. In all 214 programs the
edited text does not compile; that fault was not silent.

## The addition that was not taken

"The source namespace as a written component gets main's answer", on top of the
token rule (branch `wip/wp-6524-source-component`), over sets A, B and C:

| | Head, token rule | With the addition |
|---|---|---|
| main refuses, `Ok`, set differs | 349 | 185 |
| main refuses, `Ok`, set is the same | 1,541 | 332 |

It closes F27 and F28 as the review wrote them, and no row where the target is
not listed. It costs 1,209 right answers.

## The programs of review round 3

| Finding | Main | Head | Token rule | With the addition |
|---|---|---|---|---|
| F23 (1), (1b) | refuses | `Ok` | refuses | refuses |
| F24 | refuses | `Ok` | refuses | refuses |
| F25 A | refuses | `Ok` | `Ok` | `Ok` |
| F25 B | refuses | `Ok` | refuses | refuses |
| F26 | refuses | `Ok` | `Ok` | `Ok` |
| F27 | refuses | `Ok` | `Ok` | refuses |
| F28 | refuses | `Ok` | `Ok` | refuses |
| F29 | refuses | `Ok` | `Ok` | `Ok` |
| F30 A, B, C | `Ok` | refuses | refuses | refuses |
| F30 D | `Ok` | refuses | `Ok` | `Ok` |
| F31 (2) | refuses | `Ok` | refuses | refuses |
| F31 (3) | `Ok` | refuses | `Ok` | `Ok` |

F23 (2), a splice, was not run here; the test
`a_qualifier_with_a_splice_is_not_read` covers the form.
