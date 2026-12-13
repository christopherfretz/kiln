# WP-5165: discarded alias template arguments in selection coverage
\nPrototype (clause A with the row gate still on): `wp-5165-discarded-alias.prototype.diff`, applies to the WP-5165 PR head 3655abaca. Repro units: `wp-5165-discarded-alias-repro/`.

## 1. Problem

kiln expands an alias template-id when it forms it. Where the result is kept as sugar (a return type, a parameter
type) the substituter later re-substitutes the written arguments. Where the result is canonicalized (an argument of a
variable template-id, a constant operand, a default template argument) the written arguments are gone, and a dependent
name written in an argument that the expansion does not use is never substituted. The language requires that
substitution (CWG 1558). Until sema performs it, `selection_coverage` must not answer `Complete` for a site whose
substitution may have been skipped.

Deciding per alias which arguments are discarded is not sound. Each alias below names every parameter in its
definition and still drops `typename T::a` from `T1<...>`; clang 19 and 22 reject each use with a type that has no
member `a`, kiln accepts it:

    template<bool C, class I, class E> using CondT = typename Cond<C>::template type<I, E>;  // CondT<true, int, typename T::a*>
    template<class... Ts> using Count = Sel<sizeof...(Ts) == 0>;                            // Count<int, typename T::a*>
    template<template<class...> class TT, class... Ts> using Ap = TT<Ts...>;                // Ap<First, int, typename T::a*>
    template<int N> using SzN = Sel<sizeof(N) == 0>;                                        // SzN<sizeof(typename T::a)>

Rows do not help either: with `template<bool B> struct K { template<class T, class = Sel<T1<CondT<B, int, typename
T::a*>>>> void d(T); };` the site gets a row from `K<false>` and is skipped in `K<true>`. The rule below therefore
uses no per-alias analysis, no source text and no rows.

## 2. Rule (text for spec section 18.18)

**Argument-list spans.** While the table is on, the parser records for every template argument list it parses the
triple (*head*, *lo*, *hi*): *head* is the location of the token before `<`, *lo* and *hi* are the table length before
`<` is consumed and after the closing `>`. A triple with *lo* = *hi* is dropped. Rolling back a tentative parse drops
every triple with *hi* above the restored length. Triples travel in snapshot and module images with the entries they
index.

**Clear and opaque lists.** A list is *clear* when at least one entry starts at *head* and every entry that starts at
*head* is resolved, not dependent, and names a class template (or its injected-class-name), a variable template, a
function template or a concept. Every other list is *opaque*: the head is an alias template, a template template
parameter, a dependent template name (`T::template M<...>`), a builtin template, a using-declaration, unresolved, or
has no entry.

**Clause A, `discarded-alias-arg`.** A dependent entry whose id lies in [*lo*, *hi*) of at least one opaque list
answers `Incomplete(Uncovered(discarded-alias-arg))`. Nesting follows from containment: one opaque list around the
entry is enough, at any depth.

**Clause B, `spliced-pattern`.** A dependent entry that lies in the type-id of an alias template, in the default
argument of a template parameter, or in the declared type of a non-type template parameter (including declarations
nested in those, such as a lambda) answers `Incomplete(Uncovered(spliced-pattern))`. These are the patterns kiln
substitutes with arguments that are still dependent and splices into the place of use; if that place is in an opaque
list the result is dropped, and the site was substituted without a row.

**No exemption.** Rows of the entry's group or of a twin do not clear either clause. The clauses are tested after the
existing `Uncovered` kinds; the first kind that applies is reported.

**Twin pairing (Leg 1).** Two roots pair only if their opaque lists correspond in order and each pair holds the same
number of entries with equal spelled names and flags.

Soundness argument: a dependent entry outside every opaque list and outside every spliced pattern is written in a
position where kiln keeps the dependent node: in a clear list (a class, variable, function template or concept keeps
its canonical arguments) or in no list. It is substituted in place by every instantiation of its declaration and
records a row or a miss there.

## 3. Data

One `Vec<(Loc, u32, u32)>` in the selection-coverage state of the written-reference table: 12 bytes per non-empty
argument list, only while the table is on (11,257 lists, about 135 KiB, for the ten libstdc++ headers of section 7).
The index joins a list to its head by the entries that start at *head*; a join that finds nothing makes the list
opaque. Clause B needs no new data: it reads the pattern part of the entry. Nothing is recorded in sema.

## 4. Cases

| Written form | Verdict |
|---|---|
| Non-type argument with `<`, `>>`, parentheses: `G<1 < 2, typename T::a*>`, `G<(1 > 2), ...>` | The parser closed the list; `G` is an alias: opaque, A |
| Function type, pointer, array, member pointer in the argument: `First<int, void(typename T::a)>` | A; the shape of the argument is not looked at |
| Lambda, requires-expression, `decltype`, `sizeof`, `noexcept` in the argument | A for every entry the parser appended inside the list, declarations included |
| Pack or pack expansion: `Count<int, typename T::a*>`, `Void<typename Ts::a...>` | A |
| Default argument of the alias: `template<class A, class B = typename A::a> using F = A;` | B (default argument); `F<T>` itself holds no dependent entry |
| Alias of an alias: `Fwd<int, typename T::a*>` | A at the use; the type-id of `Fwd` is under B |
| Member alias of a specialization: `typename C<int>::template A<x, y>` | Head resolves to an alias: A |
| Member alias of a dependent class: `typename C<T>::template A<x, y>`, `U::template M<...>` | Dependent head: opaque, A |
| Template template parameter head: `TT<int, typename T::a>` | Opaque, A (it can be bound to an alias in an earlier substitution stage) |
| Template template argument: `Ap<First, int, typename T::a*>`, `Ap1<A9, V>` | A for the entries in the list; the type-id of `A9` is under B |
| Macro-expanded template-id: `#define APPLY(F) T1<F<int, void(typename T::a)>>` | A; the triple comes from the parser, after expansion |
| Clear list in an opaque one: `Void<Box<typename T::a>>`; opaque in clear: `Box<Void<typename T::a>>` | A in both |
| Transparent alias: `bool_constant<T::value>`, `index_sequence_for<Ts...>` | A (over-refusal, section 7) |
| Clear lists only: `Box<typename T::a>`, `T1<typename T::a*>`, `Sel<sizeof(typename T::a) == 4>` | Not marked; answered as before |

## 5. Implementation

1. `kiln_ast/src/written_refs.rs`: add `arg_lists: Vec<(Loc, u32, u32)>` to `SelectionCoverageState` with
   `note_arg_list(head, lo, hi)`; in `truncate` keep the triples with `hi <= m.entries`. Carry the vector in
   `written_refs_carry.rs` beside `image_entries`, rebased like entry ids; bump the image format so no image lacks it.
2. `kiln_parse/src/templ.rs`, `parse_template_arg_list_in` (the only caller of `parse_template_argument`): take
   `prev_lo()` and `written_ref_len()` before consuming `<`, call `note_arg_list` after the closing `>`. A list-depth
   counter there and a `debug_assert` in `parse_template_argument` keep a future second caller from skipping the record.
3. `kiln_ast/src/written_refs_selcov_alias.rs`: delete `AliasParamUsage`, `AliasUsageCache`, the `collect_used_in_*`
   walkers, `DiscardedTargets`, `AliasArgTargets`, `matches_node`, `skip_ws_and_comments`,
   `definitely_not_template_id`, `scan_template_arg_ranges` and `positively_retained_by_nodes`.
   `collect_discarded_alias_entries` becomes the join (map `range.lo` to entries, classify each list, mark the
   dependent entries of opaque lists) and no longer takes the source manager. `roots_discarded_aliases_match` compares
   the opaque lists of the two roots as in section 2. The file shrinks from about 2,200 lines to about 150.
4. `kiln_ast/src/written_refs_selcov.rs`: remove the `!has_row`, `twin_has_row` and `!group_has_row` conditions on
   `discarded_alias_arg`; add `Uncovered::SplicedPattern` (dump name `spliced-pattern`), decided from the pattern part
   of the entry and of the declarations that enclose its owner.
5. Under `KILN_VERIFY_WRITTEN_REFS`, check that a dependent entry located between the `<` and `>` of a recorded list
   written in the same file has its id in [*lo*, *hi*). Spec section 18.18 gets section 2 and two `Uncovered` rows.

## 6. Tests

Every listed site must answer the stated kind. For every file, the variant that instantiates with a type lacking `a`
must be rejected by clang 19 and 22; that is the ground truth.

    // v5r.cpp: discarded-alias-arg at 5:70 6:73 7:74 8:78 9:70 10:65
    template<class A, class B> using First = A;
    template<class> constexpr bool T1 = false;
    template<class> struct Box {};
    struct X { using a = int; };
    template<class T> void h1(T) noexcept(T1<First<int, void(typename T::a)>>) {}
    template<class T> void h2(T) noexcept(T1<First<int, int (*)(typename T::a)>>) {}
    template<class T> void h3(T) noexcept(T1<First<int, Box<void(typename T::a)>>>) {}
    template<class T> void h4(T) { static_assert(!T1<First<int, void(typename T::a)>>); }
    template<class T> constexpr bool v5 = T1<First<int, void(typename T::a)>>;
    template<class T> void h6(T) noexcept(T1<First<int, typename T::a*>>) {}
    void u() { h1(X{}); h2(X{}); h3(X{}); h4(X{}); (void)v5<X>; h6(X{}); }
    // lt.cpp: discarded-alias-arg at 6:68 7:63 8:64 9:71
    template<bool> struct Sel {};
    template<bool C, class B = void> using G = Sel<C>;
    template<bool C, class... B> using GP = Sel<C>;
    template<class> constexpr bool T1 = false;
    struct X { using a = int; };
    template<class T> void l1(T) noexcept(T1<G<1 < 2, void(typename T::a)>>) {}
    template<class T> void l2(T) noexcept(T1<G<1 < 2, typename T::a*>>) {}
    template<class T> void l3(T) noexcept(T1<GP<1 < 2, typename T::a*>>) {}
    template<class T> void l4(T) { static_assert(!T1<G<1 < 2, typename T::a>>); }
    void u() { l1(X{}); l2(X{}); l3(X{}); l4(X{}); }
    // mac.cpp: discarded-alias-arg at 4:45 5:41
    template<class A, class B> using First = A;
    template<class> constexpr bool T1 = false;
    struct X { using a = int; };
    #define APPLY(F) T1<F<int, void(typename T::a)>>
    #define APPLY2(F) T1<F<int, typename T::a*>>
    template<class T> void m1(T) noexcept(APPLY(First)) {}
    template<class T> void m2(T) noexcept(APPLY2(First)) {}
    void u() { m1(X{}); m2(X{}); }

Further required cases, one site each: the four aliases of section 1 and `Fwd` (A); `K<B>` of section 1 with
`K<false>` and `K<true>` both instantiated (A although the site has a row); `template<template<class...> class TT>
struct Z { template<class T, class = Sel<T1<TT<int, typename T::a>>>> void d(T); };` with `Z<Box>` and `Z<First>` (A);
the same with head `typename U::template Mem` (A); a generic lambda parameter `Sel<T1<TT<int, typename
decltype(x)::a>>>*` (A); `template<class T> using A2 = typename T::a;` used as `noexcept(T1<First<int, A2<U>>>)` (B at
the site in `A2`); the same through `template<class U> using A8 = Box<A5<U>>;`, through `Ap1<A9, V>` and through
`typename U::template MA<T>` bound to a member alias (B in `A5`, `A9`, `MA`); `template<class T, class = typename
T::a> struct D2 {};` and `template<class T, typename T::a = 0> struct D3 {};` named with a dependent argument in an
opaque list (B); a lambda in an alias type-id (B). Controls: the clear-only row of section 4 stays `complete` with its
rows. Census: on the headers of section 7 the two kinds together stay under 3.5% of the dependent entries, and no
entry outside an opaque list or a spliced pattern changes its answer.

## 7. Cost

Measured on `type_traits`, `ranges`, `memory`, `tuple`, `functional`, `vector`, `string`, `optional`, `variant` and
`algorithm` of libstdc++ (16,947 dependent entries): today 40 entries (0.24%) answer `discarded-alias-arg`. Clause A
marks at most 239 (1.4%): 231 in 144 alias-headed lists, 8 in 7 dependent-headed lists (`rebind`), none under a
template template parameter. By alias: `__void_t` 45, `enable_if_t` 41, `__enable_if_t` 32, `__bool_constant` 22,
`__conditional_t` 21, `__optional_relop_t` 18, `index_sequence` 11, others under 10. Clause B covers 331 (216 in alias
type-ids, 115 in default template arguments). Together under 520 (3.0%). In user code, names written in
`enable_if_t`/`void_t`/`conditional_t` arguments and in alias template bodies no longer answer `Complete`. Aliases
that discard only some arguments are rare (two uses in these headers), so per-argument precision would buy nothing.

## 8. Limits and later refinements

- Not marked: instantiations that a discarded argument would have caused (overload resolution of a call in a discarded
  `decltype`). kiln never substituted those sites; `Complete` describes the instantiations kiln performed.
- Same symptom without an alias, needs its own kind: a dependent name in an operand that folds without it,
  `T1<Sel<sizeof(sizeof(typename T::a)) == 0>>` and `T1<int[sizeof(sizeof(typename T::a))]>`, is `complete rows=0` today.
- Refinements, each with its own tests, none needed for soundness: (1) a transparency allow-list that makes an alias
  head clear when its type-id forces every parameter (clears `bool_constant`, `index_sequence`; leaves about a third
  of clause A); (2) a row exemption for clause A in a declaration with one template parameter level outside spliced
  patterns; (3) clause B only for templates named in an opaque list, closed over the templates their spliced patterns
  name, plus a sema mark for names bound during instantiation.
- The cure is in sema: keep and substitute the written arguments of an alias template-id with instantiation-dependent
  arguments in canonical positions. Both kinds then disappear.
