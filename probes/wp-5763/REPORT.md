# WP-5763, step 1: naming the candidates a successful call found and did not select

Report only: no product code, no build. Compiler: a release build of main `301d44dbb`, run with
`kiln++ -std=c++20 -fclang-compat={22,19} -fkiln-dump-written-refs -fkiln-written-ref-keys -fsyntax-only`.
"Run" = run by me at both levels. "Read" = from the source only. Paths are below `crates/`.
Program outputs written `kiln22 / kiln19 / clang 22 / clang 19 / g++ 13 / g++ 14` come from linked and executed images.

## Answers

- **(a)** Plain calls need a **new record**, not an accessor. It is small: main already writes it for a call that FAILS.
- **Source of the record:** the lookup loops as the resolution ran them, not a second search. A second search differs today,
  for operators (program 2). It was not made to differ for named calls.
- **Hidden shadows:** not a gap. A shadow is marked hidden only in a class; ADL searches namespaces.
- **(c)** All implicit kinds have a row (constructors in direct-initialization only on demand). None has the full found set.
- **(e)** The record subsumes the not-chosen marks **partly**. Left over: a losing candidate that is found in both images but whose
  trial forms something else (program 5).
- **(g)** First size as ordered. Constructors in copy-initialization and conversion functions belong in the **second** size;
  the first one already catches them when an ADL candidate causes the trial (program 3).

## (a) What is held per call today

Read, and confirmed by runs of small programs:

| call | ordinary part | ADL part |
|---|---|---|
| `f(x)` outside a template, successful | not held | not held; only the associated set (`adl-ns`, `adl-cls`) |
| `f(x)` in a template, not dependent | not held (as above) | not held |
| `f(x)` in a template, dependent | **held**: `found_at_definition` (`def=`) of the pattern's row | not held on the `spec=` / `key=` row |
| `ns::f(x)` | **held**: one `qual(...)` route per declaration, also on `spec=` rows | does not apply |
| `f(x)` that failed | **held**: `routes=` has every candidate | **held**, same field |
| operator token | not held | **held**: `search=operator@:...+adl(...)`, but from a second search |
| `x.m()`, `p->m()`, `C::s()`, implicit `this` | only the selected member | does not apply |

Where the set lives while the call is resolved (`kiln_sema/src/overload/call.rs`, `resolve_unresolved_call_inner`):
`cands: Vec<(decl, found)>` is the declarations of the `UnresolvedLookupExpr` followed by what `adl_lookup_explained` appends. That is before
invalid ones are dropped, before arity, deduction and viability. It is a local. The `OverloadCandidateSet` built from it is pooled and cleared;
with deferred templates (level 22) and an exact non-template match, the templates never enter its `cands`, so the set is not a source.
The `UnresolvedLookupExpr` is replaced by the resolved reference and never held the ADL part.
The record for a failed call is `failed_written_call_routes` (`written_refs.rs`); a success throws the same inputs away.

`adl_lookup_in` (`overload/adl.rs`) already has an `all` parameter that collects exactly the ADL part, including what ordinary lookup also
found. Only the operator record uses it.

What the held inputs contain, from failing programs whose rows I compared with kiln's candidate notes: hidden friends (also of a base, also of the
associated class template specializations the lookup itself completes), declarations of inline namespaces, targets of using-declarations in the
associated namespace, `extern "C"` functions, templates whose deduction fails, wrong arity. Correctly absent: using-directives inside
the associated namespace, block-scope declarations, friends of classes that are not associated.
One spelling issue: two candidates brought by one using-declaration print the same (`acme::touch@6:16` twice). The API can tell them apart
(shadow and target); a dump line or a digest has to print the target.

## The source: real loops or a second search

### Hidden shadows: no gap (point 1, first case)

Every call of `set_hidden_shadow` is guarded by a class context (read: `using.rs` 872, 1010, 1109, 1389; `class/special/implicit.rs` 1704; the module
import copies the producer's mark). At namespace scope the corresponding case is an error, so no shadow is ever marked there. Run, with
`P` = `struct P { P(int*); };`, `other` = `namespace other { int touch(P); int touch(P, int); }`, call `touch(acme::E{})`:

| `namespace acme { ... }` | result |
|---|---|
| `struct E { friend int touch(P); }; using other::touch;` | error (conflict); row = notes |
| `using other::touch; struct E { friend int touch(P); };` | error (cannot befriend); row has one **extra**, the rejected friend |
| `using other::touch; int touch(P); struct E {};` | error (conflict); row has one **extra**, the rejected function |
| hidden friend redeclared later, using-declaration, inline namespace, `extern "C"`, block-scope declaration, `enum class C { touch }` together | row = notes, 5 of 5, 6 of 6 and 5 of 5 for three calls |

Not run: modules.

### A second search does differ: operators, today (point 1, second case)

Program 1, a FAILED call. The first resolution deduces the return type of `h`, and that associates `acme` for any later search:

```cpp
namespace acme { struct Q {}; }
template <class T> struct Sink {};
template <class T> struct Z {
  friend auto h(Z *) { return acme::Q{}; }
  friend auto h(Z *, int) { return acme::Q{}; }
};
auto h(Z<int> *);
auto h(Z<int> *, int);
template struct Z<int>;
namespace acme { int operator+(Sink<int>, char); }                                  // line 10
template <class T, class F = decltype(h((Z<T> *)0))> typename F::none operator+(Sink<T>, acme::Q (*)(Z<int> *));
template <class T> int operator+(Sink<T>, int *);
int a = Sink<int>{} + &h;                                                           // line 13
int b = Sink<int>{} + &h;                                                           // line 14, same text
```

At level 22 kiln's notes for line 13 do not name `acme::operator+@10:22`; those for line 14 do (clang 22 prints the same two lists).
The row of line 13 has `adl-ns=::,acme` and `adl-ns(acme->acme::operator+@10:22)`: **a candidate that resolution never had.**
At level 19 the templates are tried before ADL runs, so the first call has it too, and the rows are right.

Program 2, a SUCCESSFUL one: the same, with `namespace acme { int operator+(Sink<int>, Q (*)(Z<int> *)); }` and the second template taking
`acme::Q (*)(Z<int> *)`. At level 22 line 13 selects `operator+<int>` and line 14 `acme::operator+`; clang 22, g++ 13 and g++ 14 also emit a call to each.
Both rows say `search=operator+:...+adl(acme::operator+,...)`. For line 13 that is false.

Cause (read): `written_oper_search` computes the associated set again after the selection. The range-for rows do that too
(`note_token_less_range_for`), but their argument's type is fixed. Named calls keep the first associated set (`AdlFacts::assoc`) and only scan the
namespaces again. In 7 attempts (a friend defined or redeclared by the completion the trial causes, a block-scope declaration in a body
instantiated by the trial, the program above with a named call) I found no candidate that this scan has and the resolution lacked. That is not a proof.

All differences found are in the harmless direction (an extra candidate). I found none where the resolution had a candidate the second search lacks.

**Proposal: feed the record from the real loops.** `cands` of `resolve_unresolved_call_inner` and `fns` of `oper_set_inner` are the sets; pass `all` in both
places. This also replaces the second search in `written_oper_search` and so corrects the operator rows (their goldens may move).
The failed-call record of named calls can stay as it is.

## (c) Implicit calls

Run at both levels, in plain code and in a class or function template. The first four are the first size.

| kind | row today (shortened) | found set |
|---|---|---|
| operators | `operator '+' -> acme::operator+@15:5 ... search=operator+:member+unqualified+adl(3 names)` | ADL: held (second search). Ordinary and member: only "was searched" |
| rewritten and reversed | `'!=' -> ...operator== rewritten ... search=operator!=:...+adl() search=operator==:member+member-rev+unqualified+adl(2 names) ne-search=acme:()` | ADL: held per name. A reversed candidate is the same declaration, `member-rev` says it was considered |
| builtin candidates | `'*' -> (builtin) ... search=operator*:member+unqualified+adl()` | not held; no declarations. They follow from the operand types and conversion functions |
| `swap(a, b)` | written row, as a plain call; `def=` has the `std::swap`s of the using-declaration when dependent | as a plain call |
| range-for `begin`/`end` | `token-less range-begin -> acme::begin@17:6 how=adl adl-ns=acme routes=adl-ns(acme->acme::begin)` | not held. In sema: `cands` in `begin_end_call_inner`, then again in the call it builds |
| binding `get` | `token-less get[0] -> acme::get<0> how=adl adl-ns=acme routes=...` | not held. In sema: `found` in `struct_bind.rs`, then the call |
| member `begin`/`end`/`get` | same roles, `how=member` | not held |
| `co_await` | `search=operator co_await:member+unqualified+adl(2 names)` and token-less `operator-co-await` | as operators, on the written row |
| awaiter and promise calls | token-less rows, `how=member` | not held (member calls) |
| `operator()`, surrogates | `operator '(' -> acme::Fp::operator int (*)(int) search=operator():member+conversions` | not held |
| `[]`, `->`, `=` | `search=...:member` | not held |
| conversion function | `token-less conversion-function -> E::operator int how=member` | not held |
| constructor, copy-initialization | `token-less converting-ctor -> E::E@2:17 how=member` | not held |
| constructor, direct-initialization, `new T(...)`, casts, class template argument deduction | none by itself; the type name has its row. `selected-ctor` appears only with keys on and a trial to attach (read) | not held |
| `new` / `delete` | `operator 'new' -> N::operator new` and token-less `operator-new`, `operator-delete` | not held. In sema: `AllocFns { fns, templates, via }`; class scope or global scope, never ADL |

`begin`, `end`, `get` and `swap` all go through `resolve_unresolved_call_inner`, `co_await` through `oper_set_inner`: **two recording places
cover the whole first size.**

## Which candidates can change the image

Program 3: a converting constructor tried because of an ADL candidate.

```cpp
extern "C" [[gnu::weak]] int probe();
template <class T> struct W { friend int probe() { return 1; } };
struct Dst { template <class T, int = sizeof(W<T>)> Dst(T); };
namespace NS { struct E { int v; }; }
int touch(...);
int touch(NS::E);
namespace acme { int touch(Dst); }
int x = sizeof(touch(NS::E{}));
int main() { int (*volatile p)() = probe; return p ? 50 : 7; }
```

`-DNS=legacy`: 7 everywhere. `-DNS=acme`: 50 everywhere (all six). The row of `touch` changes only in `adl-ns`. `acme::touch(Dst)` is in the found set, so the
first size reports this program without knowing anything about constructors.
A non-template `Dst(const W<int> &)` does not do it: 7 in all six, since no second user conversion is tried.
With a conversion function template in `E` and only `touch(...)` beside it the image changes too, but there `acme::touch` is selected, so today's row already differs.

Program 4: the call fails inside a substitution.

```cpp
template <class T> struct K { friend int probe() { return 1; } K(T *, T *); };
int touch(int *);
namespace acme { int touch(const K<int> &); int touch(int *, int); }
template <class T> auto can(T t, int) -> decltype(touch(t), 1) { return 1; }
template <class T> int can(T, long) { return 0; }
int x = can(NS::E{}, 0);        // and the same with a concept: requires(T t) { touch(t); }
```

7 with `legacy`, 50 with `acme`, all six, for both forms. **With keys on it is covered today**: the `key=` row is `(unresolved)` and lists both `acme::touch`.
Without keys a call that fails in a substitution leaves no row (run), so a consumer without keys misses it, in either size.

## (d) What kiln completes at each stage

Only kiln, by reading and with a witness (`K<int>` defines the weak `probe`; does the object define it?). The comparison with other compilers is measured separately.

| stage | completed | level 22 | level 19 |
|---|---|---|---|
| ordinary lookup | nothing | | |
| ADL | every associated class template specialization, before the search | yes | yes |
| wrong number of arguments, template or not | nothing | no | no |
| deduction | default template arguments and the signature | yes | yes |
| conversions, in argument order | each parameter's class, until the first conversion fails | yes | yes |
| earlier argument already failed | nothing for later parameters | no | no |
| deleted candidate | as any other | yes | yes |
| template beside an exact non-template match | | **no** | yes |
| return type `K<int>` only | nothing | no | no |

So "tried" is a subset of "found" that depends on the level. Found is the right set to record: it is the superset, and it is the same at both levels
except where ADL itself runs at another moment (program 1). A "tried" mark could be added later; it needs a hook in the four candidate functions.

## (e) Relation to the not-chosen marks

What exists (read): the discarded-only marks (spec 18.14.14), for a key formed only in trials that ended non-viable; and the `Attempt` role on key links
(WP-5479), which demotes what losing candidates tried. The marks for *viable* candidates that lost are not in the code; I judge them by their description.

**Partly.** They answer different questions: a mark says "this key exists only because of a loser"; the record says "this call could see that candidate".

- Covered by the record: a key that appears or vanishes because a candidate was gained or lost. The key names its call (`place=`), the record shows the change there.
- Covered only by the record: a loser that forms no key. In the original program `acme::touch(const K<int> &)` is not a template, so no key and no mark can exist.
- **Left over, only a mark can say it:** the found set is equal in both images, but the trial of a loser forms something else:

```cpp
// program 5: probe, K, touch(...), acme::touch(const K<int> &), NS::E as in the original program
template <class T, int = sizeof(touch(T{}))> int outer(T, long);              // viable, loses
template <class T, int = sizeof(touch(T{}))> typename T::none outer(T, int);  // deduction fails
int outer(NS::E, int);
int x = outer(NS::E{}, 'c') * 0;
```

The set of `outer` is the same three before and after the move. The inner `touch` differs, on its `spec=` row and on its `key=` row.
The record raises the alarm there; only a mark says that both rows belong to candidates that were not chosen.
- **Caution for the marks:** the image is 7 before and 50 after (all six). "Formed only for a candidate that was not chosen" does not mean "no effect", so such a
  mark must not be used to dismiss a difference.
- The discarded-only marks are not carried in a PCH or a module image; the record would be.

## (b) Cost: how to measure, and the digest

Not measured: it needs a build. One number from the existing binary, `bits/stdc++.h`, C++20, level 22, keys off: 375,378 rows, of which 2,999 carry an ADL set
(1,000 named calls, 1,999 operators), plus 39 token-less ones. The operator rows hold 2,320 ADL-found sets with 23,651 elements (largest 65),
but only **240 distinct sets with 3,559 elements**. Sets are interned (`intern_found`), so the full list looks affordable. Named calls and ordinary parts are not in these numbers.

To measure: rows, interned sets, elements and bytes on the two all-headers units and one large LLVM unit, keys off and on; instructions and peak memory against main;
and records off, which must be unchanged.

**Digest.** Compute it per distinct set when read, not per row and not stored: 240 instead of 2,320 above. For two images to be comparable it must be
a **sorted multiset** (order-independent, duplicates kept) with one entry per candidate:

- the qualified name with every enclosing namespace, spelled through the consumer's mapping;
- parameter types, cv/ref qualifiers, trailing requires-clause; for a template also its head and return type; type names inside go through the same mapping;
- the number of arguments it can take (a default argument added by a redeclaration changes who is viable);
- the part it came from (ordinary, ADL), the class for a hidden friend, and the target for a using-declaration.

It must not hold declaration ids, positions or order. The existing designator of the discarded-only marks ends in a position, so it cannot be used as it is.
The digest does not see a change in a candidate's body or in the classes of its parameters; other rows have to.

**Query:** on the table, next to `routes`: the candidates of a row, and the same limited to a namespace. Both read the interned set; nothing extra is stored.
If the full list proves cheap, the digest is only a convenience for the consumer.

## (f) Storage

- **Form:** per row, two interned found-set ids (ordinary, ADL) in side tables keyed by row, as `udir_candidates` (18.16.7) does. `OperSearch` gains the ordinary set per name.
  `spec=` and `key=` rows need the ADL set only; their ordinary part is the pattern's `def=`.
- **PCH:** the found-set pool is carried already; the new side tables join `WrittenRefsSection` with validation. One `FORMAT_VERSION` step.
- **Module image:** `bmi_image/refs.rs` carries found sets and `OperSearch` records already; new fields on the row records. One `IMAGE_VERSION` step.
  A candidate the importer cannot map must mark the set incomplete, never drop silently.
- **Replayed module:** parsed again, so nothing to store (read, not run).
- **Rollback:** `truncate` and the token-less compaction must cover the new tables, as they do for `udir_candidates`.
- **Gates that will move:** dump goldens of successful calls, `front_end_cut_rows`, possibly the entry-cost digests. How many goldens is not counted.
- Run: today's table for a PCH with the four implicit kinds and a template equals the textual one (109 lines, no difference).

## (g) Two sizes

**First size (recommended).** The record from the two real loops, for:
`f(x)` outside a template and non-dependent inside one (both parts); the ADL part of instantiated dependent calls, on `spec=` and `key=` rows, **including rows formed while trying a
candidate that is not selected** (program 5 needs them); operators with rewritten forms and `co_await` (both parts); `swap`, `begin`/`end`, `get`.
Plus one accessor that also reads what is held today (`qual(...)` routes, `def=`, failed calls).
The token-less rows need one extra step: the set has to travel from the inner call to the row, as attempts do now.
A set that could not be recorded in full must say "incomplete".

Uncovered by the first size:

1. member calls: `x.m()`, `C::s()`, implicit `this`, `operator()`, `[]`, `->`, `=`, member operators, member `begin`/`end`/`get`, awaiter and promise calls;
2. constructors, conversion functions, surrogates;
3. `operator new`/`delete`, deduction guides, literal operators, the address of an overload set (`&f`, or `f` passed as an argument);
4. builtin operator candidates (no declarations);
5. calls that fail in a substitution while keys are off;
6. whether a found candidate was tried.

**Constructors and conversion functions: second size.** Their candidates are members of the target and source class, and a move adds none. When an ADL candidate causes the trial, that candidate is in the
first-size record (program 3). When the trial's own signature contains a call, that call has its own row (program 5). I looked for a move whose image changes through a
constructor or conversion function while no found set of the first size changes, and found none; that is a search by hand, not a proof.

**Second size.** Items 1 to 3 as well. The sets are at hand in sema: `OvlMember::decls`, `converting_ctors` and `conversion_functions_all`, `AllocFns`. It needs more recording
places (not counted), rows for direct-initialization that do not exist today, and larger tables. It catches a class that gains a member, not a move.

**Rejected: accessor only.** Searching again at the end of the unit from the recorded associated set needs no record, but it lacks the ordinary part of
non-dependent calls, sees later declarations, and the end-of-unit search refuses units with modules (read).

## Separate finding, not this package

Main rejects valid code: an overloaded function with a deduced return type is not matched to a target type.

```cpp
struct Q {};
template <class T> struct Z { static auto h(int) { return Q{}; } static auto h(char) { return Q{}; } };
Q (*p)(int) = &Z<int>::h;
```

kiln at 22 and 19: "candidate function has different return type ('Q' expected but has 'auto')". Accepted by clang 22 and 19, g++ 13, 14 and 16.1.
Without the second overload, or in a class that is not a template, kiln accepts it.

## Not run, not proved

- (b) entirely, apart from the one count above. Modules in every part. Defaulted comparisons, literal operators and deduction guides were not probed.
- "No difference for named calls" (second search) and "no move through constructors alone" are searches by hand.
- The mark for viable losers was judged by its description; it is not in the code.
