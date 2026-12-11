# Where an attempt's charge goes when its home does not close as a key (WP-5107)

This document fixes the rule that routes the charge of a written-ref attempt key
(spec/ast.md §18.14.11, §18.14.12) when the attempt's home is not a key that closes: a
deduction that succeeds, an entity, or no home at all because a memo answered. It is
written against the tree that holds both the close-time closure test of WP-5101 and the
holder-total accounting of WP-5068; that tree is called "the combined tree" below, and
"the earlier tree" is the one with WP-5101 alone.

## 0. Summary

The three open forms have one cause: the charge of an attempt key was routed by the
attempt's **home** (the place where a consumer finds the attempt), and a home that is not
a closing key has no account to take it. The rule that closes them is to route a charge
by the attempt's **holder** (the innermost open key scope, entity extent or deduction
attempt that ran the substitution) and never by its home: *a charge follows the holder; a
place carries records, not charges*. This is exactly the holder-total accounting of
WP-5068 (rule K: a child key committed, reused or answered from a memo under an extent is
conserved into the extent's bit; the hand-off of a succeeded deduction; rule O: every
consumer of a memoized entity reads that entity's bit, on first use and on every hit).
On the combined tree all three open forms (§1) are closed in both twins at both
clang-compat levels, with no new mechanism and no new stored state: 0 open rows out of
336 in the test matrix (226 open on the earlier tree). **No new rule is needed in the
compiler; what remains is the spec wording, the tests, and three small follow-ups
(§10).** The alternatives "re-home upward" and "per-specialization record re-linked at
memo hits" are rejected (§3).

## 1. The problem: home against holder

A written-ref attempt key (PartialMatch, Satisfaction, DefaultArg, Deduction, Alias,
NttpType, BaseClause, VarInit) has two different owners.

- Its **home** (`NotedHome`: Unit, Entity, Key, Exempt) and its **places**
  (`SelectionPlace`: Written, Spec, TokenLess, Subst(key), SpecEntry) say where
  downstream refactoring tooling finds the attempt: under a parent key, at a row a scope
  recorded (`spec:expr@... in=g<int>`), or at an entity. A place is shared: the Spec
  place of a template-keyed row is the same for every key of that template, so a place
  cannot name the one consumer whose value depended on the attempt.
- Its **holder** (`extent_holder()`, `charge_target()`: the innermost open key scope,
  entity extent, or deduced-default attempt) is the computation that was running when
  the attempt was made, so it is the computation whose value relied on the attempt.

WP-5101 made a closing key test the closure of the attempts homed in it. That routes a
charge by home, and it loses the charge wherever the home is not a key that closes:

Throughout, `PS<T>` is a class template with a partial specialization whose pattern
argument is charged (it evaluates a concept over an unrecorded read), `fd` is
`template <class T> IC<int, PS<T>::value> fd(T);`, and the two "size twins" differ in a
macro `SZ` that flips that unrecorded read, so a key that is certified in one twin while
its value differs in the other is a fail-open.

- **F3, keyless successful close.** `template <class T> auto g(T t) -> decltype(fd(t));
  template <class T> using A = IC<int, decltype(g(T()))::value + 0>;` `g`'s deduction
  scope succeeds and commits no key; its attempts stay at the row `in=g<int>`. Nothing
  closes over them.
- **F4, entity home.** `template <class T> struct Box { static auto get() -> IC<int,
  PS<T>::value>; }; template <class T> using A = IC<int, decltype(Box<T>::get())::value
  + 0>;` `PS` is placed `in=Box<int>`; an entity never closes as a key.
- **F5 and the warm form, memo hit.** Two aliases `A` and `A2`, each
  `IC<int, decltype(fd(T()))::value + 0>`, or one alias after an earlier
  `static_assert(decltype(fd(0))::value > 0);`. The second deduction of `fd<int>`
  substitutes nothing, so there is no attempt at the new caller's row at all.

In all three the holder chain is intact: the consumer `A<int>` is an open key scope
while `g<int>`, `Box<int>` or `fd<int>` is formed or found. The charge only has to
travel along that chain.

## 2. The rule

**Rule H (the charge follows the holder).** Let C be a key that is committed, reused,
or answered from a memo or cache, and let H be the innermost open holder at that moment.

1. H is a **key scope that commits**: H records a delegation to C (or, for an operand
   with no record, takes the miss on its own account). Nothing changes here.
2. H is a **deduction scope that succeeds** (it commits no key): at its close its
   delegations and its misses are handed to the holder that ran the deduction
   (`hand_off_deduction`). A key scope that closes without a key after a charge hands
   the charge on in the same way (event (h), `UncommittedScope`).
3. H is an **entity extent** (a class, function or variable specialization, a member
   declaration, a template head under WP-5106, a declaration or part under WP-5105) or a
   deduced-default attempt: H has one bit. If C is not certified the bit is set (rule
   K, `conserve_child_key`, event (i)). If C's verdict is not final yet (a delegation
   whose target is still open, a cycle being decided) the edge waits in `ext.pending`
   and is decided when the extent ends (`resolve_extent_pending`). The one exemption is
   the BaseClause key of the extent's own class.
4. A holder that **relies on an entity**, whether it instantiates it now or finds it in
   a memo, reads the entity's bit and, if it is set, is charged like for any other
   unrecorded read (rule O, event (g), `ExtentSummary`): on its own account if it is a
   key scope, on its own bit if it is an extent.
5. With **no holder open** (namespace scope) nothing relies on the result yet, so no
   charge is owed. A memoized result computed there gets an extent of its own
   (`begin_memo_account`), so that the memo entry carries the bit for its later readers.

A place is never consulted for a charge and never changed because of one.

**Invariant I-H.** For every holder H and every key or entity X that H relied on
(directly, through a succeeded deduction, or through an entity formed now or found in a
memo): `Certified(H) ⇒ Certified(X)`, where an extent is certified when its bit is clear
and a key when its own account is zero and every key its delegations reach is certified.
By induction over the holder nest this is §18.14.11's sentence, in the form that is
actually true:

> A consumer that reads a key's own account and follows its delegations reaches every
> charge the key's value relied on, wherever the charged key was placed.

**Where each home kind hands its attempts on.**

| The attempt's home | Who held the substitution | Where the charge goes | Code |
|---|---|---|---|
| a key that commits (alias, satisfaction, default, partial, base clause, NTTP type, variable initializer, failed or rejected deduction) | that key scope | own account, or a delegation to the child; the certified walk also covers attempts at the key's own `Subst` place; WP-5101's close-time edge covers the call rows it recorded | `key_scope_delegate`, `key_certified_walk`, `delegate_charged_placed_children` |
| a row of a deduction scope that succeeded (F3) | the deduction scope, then the holder that ran it | delegations and misses handed on at the close; the specialization that was formed carries its bit | `hand_off_deduction`; `end_extent` of the function declaration |
| a key scope that closes without a key after a charge | the enclosing holder | event (h) on the enclosing holder | `note_extent_miss(.., UncommittedScope)` |
| an entity (F4): class member instantiation, function or variable specialization, member declaration | the entity's extent | the extent's bit, at the child's commit or at the extent's end | `conserve_child_key`, `resolve_extent_pending`, `templ.extent_miss` |
| none, because a memo answered (F5, warm) | the reader's holder | the reader reads the bit of the entity the memo names | `deduced_signature_missed` → `end_deduced_default_attempt`; `link_completion`; satisfaction-cache miss bit; alias and satisfaction reuse edges |
| the unit (namespace scope) | none | no charge owed; a memoized result gets an extent so the bit exists | `begin_memo_account` / `end_memo_account` |

How the three forms run under the rule:

- **F3.** `A<int>` is open. The call `g(T())` deduces `g<int>`; its signature deduces
  `fd<int>`; `fd<int>`'s declaration extent ends with its bit set, because the PS
  partial-match key committed under it is not certified (rule K). `g`'s deduction reads
  that bit when `fd`'s deduction ends (rule O) and sets `g<int>`'s bit; `A`'s deduction
  of `g` reads `g<int>`'s bit and charges `A<int>`'s own account. Dump: `alias:A<int>
  rows=3 unaccounted=1 cert=0` in both twins; the clean twin stays `unaccounted=0 cert=1`.
- **F4.** PS is committed under `Box<int>`'s extent (the member declaration's extent
  summarises into the class's); `A` reads the bit when it names `Box<int>::get`.
- **F5 and warm.** `fd<int>`'s bit was set when the specialization was first formed.
  Every later deduction of `fd<int>`, hit or not, ends in
  `deduced_signature_missed(ft, &r)`, one probe of `templ.extent_miss`, and charges its
  own caller. `A` and `A2` get the same verdict in either order.

## 3. The candidates, weighed

**(a) Re-home placed attempts upward on a keyless close.** Extends
`finish_scope_attempt_keys`'s else branch to move every attempt, not only those without
a place. It closes F3 on a cold run and nothing else. On a memo hit nothing closes, so
nothing is re-homed (F5, warm, and F3 whenever `g<int>` or `fd<int>` is already
formed). An entity home never closes while its consumer is open (F4). It also changes
what places mean: §18.14.12 uses a place to say where an attempt was tried, repeats are
linked per place, and a Spec place is shared by all keys of a template, so "upward" is
not well defined for it. It would move goldens in every written-ref test for a fix of
one sub-case. Rejected.

**(b) A per-specialization record of placed attempt keys, re-linked at every consumer
row, also on memo hits.** Sound, and it yields an edge that explains the charge. Costs:
a function-spec memo hit, today O(1), becomes O(record size), and the record has to be
transitive (g → fd → PS: either a closure stored per specialization or a recursive walk
per hit); class specializations have large records (every member's attempts); it is a
new carried table (PCH and BMI format bump, plus `truncate`, `drop_specs_since`,
`update_spec` handling for rollback and rekeying); and it contradicts §18.14.12's
decision that a successful memo hit is not a reuse of the nested keys. What it buys
over (c) is only the edge: the consumer's question is "is this key certified?", and one
bit answers that with the same result (§7: 0 open rows with the bit alone). Rejected
for cost on the hottest path.

**(c) An entity extent that consumers read.** One bit per specialization, set at the
extent's end, read by every consumer on first use and on every hit. It already exists
for the earlier events (a)–(h); rule K makes it total over child keys, rule O makes every
memo path read it. Chosen.

Ablation on the combined tree confirms which part carries the result (matrix, 336–338
rows; a row is one key of one case at one compat level, judged over the long, int and
clean worlds):

| build | open rows |
|---|---|
| the earlier tree (WP-5101 alone) | 226 |
| WP-5068 alone (no WP-5101) | 0 (230-row run) |
| combined | 0 |
| combined, WP-5101's close-time test off | 0 |
| combined, deduction hand-off off | 0 |
| combined, hand-off and close-time test off | 0 |
| combined, rule K conservation off | 220 |
| combined, rule K and hand-off off | 222 |
| combined, all three off | 268 |

Rule K with rule O is necessary and, for the verdict, sufficient. The hand-off and the
close-time test are each redundant for the verdict while rule K is on; they add
explanatory edges (§5).

## 4. The memo story

**What is stored per memo entry: nothing new.** The memo entry names a specialization
(function spec memo, class spec memo, variable spec) or a key (alias memo, satisfaction
cache). The charge state is

- one bit per specialization, the membership of its first declaration in
  `templ.extent_miss: FxHashSet<DeclId>` (already there, already carried);
- for the satisfaction cache, the cached answer's miss bit and its Satisfaction key;
- for the alias memo, the Alias key.

**How a hit re-links.** It does not re-link places. It reads the answer's charge:

| memo | on a hit | cost |
|---|---|---|
| function spec memo (`probe_function_spec_memo`) | `deduced_signature_missed` reads the spec's bit; `end_deduced_default_attempt` charges the caller key (`misses = 1`) or the enclosing holder | one `is_empty()` test, then at most one hash-set probe |
| class spec memo | `link_completion` reads the class's bit; partial keys are re-linked as before (`ensure_spec_partial_keys_cached`) | one probe |
| alias memo | reuse edge: the reader delegates to the committed Alias key, or under an extent conserves it (rule K) | one delegation push, or one memoized `key_certified` |
| satisfaction cache | cached miss bit charges the reader; reuse edge to the Satisfaction key | one bit test, one delegation push |

No walk and no allocation on any hit. `key_certified` is memoized per key and
invalidated by the account epoch. Measured cost in §8: not distinguishable from noise.

The same read happens on the first use (the miss path ends in the same call), which is
what makes the account order independent: `A` then `A2` and `A2` then `A` give the same
verdicts (`f5_two`, `f5_two_rev`), and so do a cold and a warm consumer.

## 5. Composition

**WP-5101's closure test.** It stays, as a corollary of rule H for holders that are
keys: a closing key delegates to the charged attempts at its `Subst` place and at the
rows it recorded. Under holder totality it changes no verdict (the `cert=` field of
every key in both census TUs is the same with it switched off, the matrix has 0 open
rows without it, and WP-5101's own conformance source is fully correct without it). It
is worth keeping for one reason: it keeps the delegation closure self-sufficient. With
it, "own account zero and no charged key reachable by delegations" equals the `cert=`
verdict on every key of both census TUs; without it 4 keys of the library-using TU are
only refused by the certified walk's look at attempts at the key's own `Subst` place. It
adds 26 edges in `bits/stdc++.h` and 149 in the library-using TU.
Its sentence "A call whose deduction is memoized places no attempt: a known limit"
goes away: the call's deduction reads the specialization's bit.

**WP-5068 rules K and O.** They are the rule. Nothing is added to them.

**WP-5105 §4.4** ("settle at the close", "reach at the name, not at the
instantiation"; extents delegate to keyed bodies). Compatible and complementary. The
bit summarises what the entity's declaration relied on; a body is a key
(ConstexprBody) reached where the name is used. When declarations and parts become
holders, rule H applies to them unchanged, with a part as the extent: a consumer that
reads only the base list of a class then reads only that part's bit. That is where the
remaining over-charges of §9 are recovered; this design does not attempt it.

**WP-5106 head holders** (rule H there: a template head is an extent; §3.1 "a child key
committed under it is conserved into it at key close"). The same rule with the head as
the extent. A default argument or constraint in a head that selects a charged partial
specialization sets the head's bit; every consumer of the template reads it. The
matrix forms `d_*`, `u_memtmpl_default*` and `f3_calleedefault` cover heads as far as
the current tree has them.

## 6. Carry through PCH and BMI images

Nothing new is carried. `templ.extent_miss` is part of the image; keys, accounts,
delegations and the satisfaction cache's miss bit are too. A consumer that finds a
specialization from an image runs the same hit path as a consumer in the same TU. No
format bump.

Verified on the combined tree: 11 warm forms (the producer in a header or module
interface, the consumer in the importing TU), three worlds, both compat levels, as a
whole TU, through a PCH and through a BMI: all verdicts equal the whole-TU ones.

## 7. Test matrix

The matrix has 152 cases. Each is compiled in three worlds (the two size twins and a
clean twin in which `PS` is fully keyed), at `-fclang-compat=19` and `22`, and its
acceptance is checked against clang 19 and clang 22. A row is OPEN if a key of interest is
certified in a world whose value flips against the other twin, OVER if it is charged in
the clean twin (a fully keyed PS), `ok` otherwise.

| family | cases | earlier tree (rows) | combined tree (rows) |
|---|---|---|---|
| `f3_*` keyless close: alias, concept, default argument, partial pattern, callee's own default, IC return, SFINAE'd inner callee, explicit arguments, three levels deep | 9 | 18 open | 18 ok |
| `f4_*` entity home: static member, member function, member template, typedef, base, field, nested class, variable, default argument, exception specification, each also in call form | 17 | 2 ok, 24 open, 8 over | 26 ok, 8 over |
| `f5_*` memo hits: two consumers in both orders, explicit earlier use, warm through `g`, class cold and warm, alias memo, satisfaction cache, partial, default, member function, variable | 17 | 16 ok, 24 open | 40 ok |
| `w_*` warm chains: every position of a three-level chain warmed first | 9 | 18 open | 18 ok |
| `x_*` further forms: lambdas (nested), requires-expressions (inline, type), member template deduction, operators, conversion, CTAD (guide, warm), address-of, body, variable initializer | 17 | 8 ok, 10 open, 18 over, 2 error | 18 ok, 18 over, 2 error |
| `c_*` requires-clauses and abbreviated templates; `d_*` class and function defaults; `s_*` overload sets; `v_*`, `q_*` (constrained) partials through entities; `r_*` recursion; `p_*` in-progress and CRTP reads; `t_*` traits over constructors and conversions, ADL, template template parameters, two callers, a failed deduction warmed first; `m_*` member aliases, friends, packs, enums, local classes, explicit instantiation and specialization, conversion operators, `auto` returns; `u_*` first-use order (body first, noexcept first, sizeof first, non-dependent first, static_assert in a class first) | 83 | 34 ok, 132 open, 22 over | 166 ok, 22 over |
| total | 152 cases, 336 rows | 60 ok, 226 open, 48 over, 2 error | 286 ok, 0 open, 48 over, 2 error |

The two compat levels agree on every row. The 48 over rows are the same rows on both
trees (§9.1). The 2 error rows are §9.2.

Also run: the conformance source of WP-5101 (`subst-child-charges.cpp`) in both size
twins at both compat levels: the earlier tree is wrong only on the memoized deduction
(`AH<int>`, the pinned gap); the combined tree is right on every label, with and
without the close-time test.

## 8. Measurements

Census, C++20, clang-compat 22, `-fkiln-written-ref-keys`. "Certified" is own account
zero and no charged key reachable (the `cert=` field where the build prints one; the
same closure computed from the printed delegations on the earlier tree).

| TU | build | keys | own account 0 | certified |
|---|---|---|---|---|
| `#include <bits/stdc++.h>` | earlier | 8809 | 8133 | 7100 |
| | combined | 8737 | 7804 | 6788 |
| | WP-5068 alone | 8737 | 7804 | 6788 |
| | combined, close-time test off | 8737 | 7804 | 6788 |
| | combined, rule K off | 8809 | 8066 | 6996 |
| library-using TU (containers, ranges, variant, optional, map, chrono, format, regex, futures) | earlier | 16143 | 14579 | 12633 |
| | combined | 16026 | 13945 | 12063 |
| | combined, rule K off | 16172 | 14561 | 12487 |

**Delta against the earlier tree: −312 certified keys in `bits/stdc++.h` (7100 → 6788: 252
certificates lost on keys both builds commit, 60 certified keys among 72 that are no
longer committed, 0 gained); −570 in the library-using TU (12633 → 12063: 492 lost, 26
gained, 104 certified keys among 117 no longer committed).** All of it is the holder-total accounting's:
WP-5068 alone gives the same key set and the same verdict on every key. This design
adds 0 lost certificates on top of it. (The 26 gained are base-clause keys of
`std::function<..>::_Callable` and `std::is_invocable_r` whose own-account miss on the
earlier tree is, on the combined tree, a pair of delegations to the default-argument and
partial-match keys of `__is_invocable_impl`; also WP-5068's.) Of the 252, rule K accounts for 148 (104 remain
with it off; those are rule O's reads on memo hits and the member bit, event (j)); in
the library-using TU 228 of 492.

Extent-charge events (`census-extent-charges`, `bits/stdc++.h`): earlier a=27 b=242 c=421
d=131 e=40 f=0 g=840 h=65; combined a=23 b=323 c=396 d=126 e=35 f=1 g=1585 h=56 i=296
j=146.

Time and peak RSS (debug build of the compiler, keys on, no dump, host under load
average 18; user plus system CPU seconds and peak RSS of three runs each):

| TU | earlier | combined | combined, close-time test off |
|---|---|---|---|
| `bits/stdc++.h` | 17.8 / 18.9 / 16.7 s; 145 / 140 / 146 MB | 18.5 / 17.9 / 16.6 s; 145 / 146 / 146 MB | 18.0 / 18.7 / 17.1 s; 146 / 146 / 140 MB |
| library-using TU | 27.6 / 25.1 / 22.2 s; 175 / 179 / 177 MB | 25.6 / 22.6 / 22.1 s; 177 / 179 / 179 MB | 26.6 / 22.6 / 22.2 s; 180 / 179 / 172 MB |

The differences are inside the run-to-run noise (the same binary varies by 10 % and
more between runs on this host); best of three is equal to within 1 % and peak RSS to
within 3 MB. There is no cost of this
design to measure: the hit path is one hash-set probe that the holder-total accounting
already does.

### 8.1 Every lost certificate, explained

A certificate is lost in exactly two ways:

| | `bits/stdc++.h` | library-using TU |
|---|---|---|
| the key's own account is newly charged: it read an entity whose bit is set (rule O) | 158 | 327 |
| the key delegates, directly or deeper, to such a key | 94 | 165 |

No lost certificate comes from a new edge to a key that the earlier tree already
charged, and none from WP-5101's close-time edges. So the explanation reduces to: why
is each entity's bit set? A cause trace in a measurement build printed, for every rule-K
charge of an extent, the child key that caused it; the table classifies the child by
what the earlier tree said about it:

| the child key behind a rule-K charge | `bits/stdc++.h` (277 causes, 234 entities) | library-using TU (542 causes, 457 entities) |
|---|---|---|
| root: the earlier tree already charged it on its own account | 115 | 209 |
| root: the earlier tree already reached a charged key from it | 116 | 264 |
| chain: certified on the earlier tree, now charged by a bit it reads | 35 | 47 |
| chain: certified on the earlier tree, now reaches such a key | 11 | 22 |

Every chain ends in a root, and every root is a key that the earlier tree itself
reports as not certified. The lost certificates are therefore the keys whose value was
computed through an entity that relied on an uncertified key, where the earlier tree
dropped the charge at the entity's boundary. That is the F4 shape, and each family
below has a matrix form that is open on the earlier tree (certified while its value
flips) and closed on the combined tree.

| child family (count in `bits/stdc++.h`) | the entity that relied on it | what is read | matrix form |
|---|---|---|---|
| `sat:std::formatter` (22), `sat:std::__detail::__iter_concept_impl` (15+4), `sat:std::incrementable_traits` (8+4), `sat:std::indirectly_readable_traits` (8+4), `sat:std::__iterator_traits` (6), `sat:std::ranges::__imove::_IterMove::__result` (10), `sat:std::__format::_Iter_sink` (4) | the class specialization being selected | the constraint of a constrained partial specialization, itself charged | `q_cpartial*`, `v_partial_entity*` |
| `alias:std::__detail::__iter_concept` (17), `alias:std::iter_difference_t` (4), `alias:std::__detail::__synth3way_t` (8), `alias:std::common_type_t` (4), `alias:std::__atomic_impl::_Diff` (2) | `__normal_iterator<..>`, `_Iter_sink<..>`, `operator<=>` and `from_utc` specializations | a member alias or a signature that names an uncertified alias | `m_memalias*`, `f4_typedef*`, `f4_fn_decl` |
| `alias:std::_Require` (15), `alias:std::_Hashtable_enable_default_ctor` (4) | `hh_mm_ss<..>`, `_Hashtable<..>` | a member template's default argument or a base clause that evaluates trait values | `u_memtmpl_default*`, `f4_base*` |
| `sat:std::pair<..>::pair` (7+5+5), `sat:std::basic_string_view<..>::basic_string_view` (3), `sat:std::__unicode::_Utf_iterator` (4), `sat:..::__max_size_type::__max_size_type` (6+3), `sat:std::vformat_to` (8), `sat:std::chrono::operator<=>` (8) | the constructor, function or operator specialization | its own requires-clause, satisfied through a charged concept | `t_ctor_req*`, `c_req*`, `x_oper*`, `s_over*` |
| `partial:std::__common_reference_impl` (4), `partial:std::__common_ref_impl` (2), `partial:std::__is_invocable_impl` (3) | the class specialization | a partial selection whose pattern argument is charged (this is F4 itself) | `f4_*`, `v_partial_entity*` |
| `sat:std::ranges::range_reference_t`, `range_value_t` (2+6), the deduction guide for `span` | `_Utf_view<..>`, the guide's specialization | a constrained alias in a member or a guide | `x_ctad_guide`, `m_memalias*` |
| `default:std::__atomic_ref` (2) | `__tree_barrier` | a class template default argument used in a member | `d_clsdefault_entity` |

The 104 certificates that are lost with rule K switched off (rule O and the member bit
alone) sit in five families, all trait chains: `base-clause:std::__and_` (36 + 10
through an edge), `alias:std::_Require` (16 + 15), `alias:std::__common_ref` (4 + 18),
`alias:std::function<..>::_Requires` (2), `base-clause:std::__invoke_result` (1 + 2).
Traced example: `_Require<__not_<__is_tuple_like<string_view>>,
is_move_constructible<string_view>, is_move_assignable<string_view>>` is
`__enable_if_t<__and_<..>::value>`. On the earlier tree it has one row and account 0. Its value
is `__and_<..>::value`, decided in `__and_<..>`'s base clause by
`is_move_constructible<string_view>::value`, a builtin trait that runs overload
resolution over `string_view`'s constructors, which no row records. The earlier tree
charged that inside `__and_<..>` and nowhere above; the combined tree charges `_Require` when it
reads `__and_<..>` (dump: `unaccounted-misses=1`, a delegation to
`__enable_if_t<true, void>`). Change a `string_view` constructor and `_Require`'s
value changes with none of its rows changing: a real dependency (`t_ctor_trait*`,
`t_conv_trait`).

The 72 keys that are no longer committed are all variable-initializer keys of trait
form (`is_constructible_v`, `is_convertible_v`, `is_default_constructible_v`,
`is_nothrow_*_v`) over two class families whose bit rule K now sets
(`std::__unicode::_Utf_iterator` 50, `std::formatter` 22; 60 of the 72 were certified on
the earlier tree). As the code reads, a
trait-form initializer over a class with a set bit is re-evaluated in its reader, which
takes the charge, instead of committing a key of its own (the trait-form rule of
WP-5059); with rule K off the 72 keys return.

One caveat on "real": the bit is per entity, not per fact. A consumer that reads only a
class's base list inherits a charge raised by a member declaration. Every lost
certificate is a real dependency of the key on the entity; whether it is a dependency
on the charged *part* of the entity is the precision question WP-5105 answers with
parts as holders.

## 9. Known limits and findings outside the rule

1. **Over-charges in clean twins (48 rows, 24 forms), unchanged from the earlier tree:**
   `f4_defarg`, `f4_excspec`, `f4_static`, `f4_static_call`, `x_addr`, `x_body*`,
   `x_ctad_guide`, `x_ctad_warm`, `x_lambda_nested`, `x_requires_inline`, `x_varinit*`,
   `m_auto*`, `m_enum`, `m_local`, `m_sizeof*`, `c_abbrev`, `t_ctor_req*`,
   `t_ctor_sfinae*`. These are on-demand parts and unproved bodies (events (b)–(e)),
   not attempts. They belong to WP-5105.
2. **A debug assertion, on both trees:** CTAD inside an alias
   whose implicit guide's default NTTP selects a partial specialization, with keys on,
   fails `I5: collector home changed without a home boundary` (left `Key{scope 0}`,
   right `Unit`) in `route_attempt` (matrix case `x_ctad`). It is a placement bug (an attempt routed across a guide
   synthesis without a home boundary), independent of charges. Release behaviour not
   checked. Needs its own package.
3. **A bit carries no explanation.** A key charged through a bit shows
   `unaccounted=1` and no edge to the key that caused it. The edges that do appear are
   best effort and can differ between orders and twins (`f3_alias`: no edge in the long
   twin, an edge to `partial:PS` in the int twin, the same verdict). Tooling must
   decide on the verdict, never on the presence of an edge. The cause trace of §8.1
   shows what an explanation would need: one `(entity, child key)` pair per rule-K
   charge (277 in `bits/stdc++.h`), kept off the hit path. Not proposed now.
4. **A late charge does not reach a settled bit.** `mark_subst_diverged` can charge a
   committed key after an extent that conserved it as certified has ended (the account
   epoch exists for exactly this). A key consumer sees it through its edge; an entity's
   consumers do not. No case is known (the matrix has a failed
   deduction warmed first, `t_failed_warm`, and it is right), and WP-5101's close-time
   test has the same snapshot property for kinds other than failed deductions. §10 step
   6 adds a counter so the census can show whether it ever happens.
5. **Observation, not analysed:** a SFINAE on the completeness of a class gives two
   aliases with different values before
   and after the class is completed, both certified and with no Deduction key, on
   both trees. It concerns what a point-of-instantiation completeness
   read records, not where a charge goes.

## 10. Implementation plan

The holder-total accounting is the rule; the steps below are what is left once it and
the close-time test are in one tree.

1. **Order.** The holder-total accounting lands first. The close-time test is combined
   with it afterwards: in `crates/kiln_sema/src/written_keys.rs` both changes are kept
   (at the deduction close the `delegate_charged_placed_children` call for failed and
   rejected closes stays in front of the hand-off of a succeeded one); in
   `crates/kiln_ast/src/written_refs_subst.rs` the attempt header keeps the `cert=`
   verdict.
2. **Tests of the close-time rule assert the verdict, not the exact own account.**
   `subst_child_charges_reach_their_parent` (`crates/kiln_parse/tests/written_refs.rs`)
   asserts `own == Some(want)` per label; under rule K `alias:AA<long>` has own account
   1 where the table says 0, because it reads a charged entity. Assert `charged == true`
   for every label of `SUBST_CHILD_CHARGED` and `(Some(0), false)` for
   `SUBST_CHILD_COMPLETE`; delete the known-gap pin and move `alias:AH<int>` into the
   charged table. The same change in `subst_child_charges_carry_through_pch_and_bmi`
   (`crates/kiln_driver/tests/written_refs_carry.rs`).
3. **Spec, `spec/ast.md`.**
   - §18.14.11, replace "A call whose deduction is memoized places no attempt
     (§18.14.12): a known limit, WP-5107." with: "A call whose deduction is memoized
     places no attempt (§18.14.12); the deduction reads the bit of the specialization
     it finds, as a first deduction reads the bit of the one it forms (rule O)."
   - §18.14.11, in front of "**A charged child placed under its parent.**" add the rule:
     "**A charge follows its holder, never its place.** The holder of an attempt is the
     innermost key scope, extent or deduction attempt open when it is made. A key
     holder delegates to it or takes the miss; a succeeded deduction hands its
     delegations and misses to the holder that ran it; an extent holder takes an
     uncertified child into its bit (rule K); a holder that relies on an entity, formed
     now or found in a memo, reads its bit (rule O). A place records where an attempt
     is found and carries no charge." Then mark the close-time paragraph as the
     corollary for key holders ("For a holder that is a key this is also visible as an
     edge: ...") and reword its closing claim to "A consumer that reads a key's own
     account and follows its delegations reaches every charge the key's value relied
     on, wherever the charged key was placed."
   - §18.14.12, replace "Nor does the hit re-link the attempt keys its signature placed,
     so a recording key whose call hits the memo records no delegation to a charged one
     (§18.14.11): a known limit, WP-5107." with: "The hit does not re-link the attempt
     keys its signature placed; a charge among them reaches the caller through the
     specialization's bit (§18.14.11, rule O)."
4. **The matrix becomes conformance tests.** One source per family under
   `tests/conformance/written_refs/` (suggested names `holder-charges-keyless.cpp`,
   `-entity.cpp`, `-memo.cpp`, `-forms.cpp`), each compiled in the two size twins and
   the clean twin at both compat levels by one Rust test that asserts per label:
   charged in both size twins, certified in the clean twin. For the 24 over-charged
   forms pin "charged in the clean twin" with a comment naming WP-5105, so that work
   sees them flip. Add order twins (two consumers in both orders; every position of a
   three-level chain warmed first) and, in `written_refs_carry.rs`, the 11 warm forms
   through a PCH and a BMI.
5. **Late-charge counter.** In census builds keep the set of keys that some extent
   conserved as certified; in `mark_subst_diverged` count a key that is in it, and
   print the count on a `census-` line. Expect 0 on both census TUs; a nonzero count
   is a finding with a repro, and the fix is then to treat that key kind as pending
   until the unit ends.
6. **Separately: the `I5` assertion** of §9.2, with the `x_ctad` form as its test.
7. **Gate.** The matrix has 0 open rows; the `bits/stdc++.h` C++20 certified count
   stays at the holder-total accounting's number (6788 here); the two census TUs show
   no time or RSS change beyond noise.

Keep `delegate_charged_placed_children` as it is (§5). Removing it would save a
bounded closure walk per key close, lose 26 + 149 edges, break
`wp4994_base_clause_partials_packs_and_delegations`, and make 4 keys depend on the
place walk; there is no measured gain to pay for that.

## 11. Risks

- **Precision.** −312 certified keys in `bits/stdc++.h` against the earlier tree is
  the price of holder totality; none is added by this rule. Recovering the per-part
  over-charges is WP-5105.
- **No explanation for bit charges** (§9.3) and **late charges** (§9.4).
- **The `I5` assertion** (§9.2) is reachable with keys on in a debug build.
- **The close-time test is redundant for verdicts.** It is kept for the
  self-sufficient delegation closure and its explanatory edges (§5); anyone removing
  it later must first move that guarantee into the certified walk's contract.
