# Written-reference keys: known fail-open shapes

Repros for written-reference keys that read `unaccounted=0` (complete) while
their value depends on a class that missed its extent. Each repro is an
`-int` / `-long` pair. The files are identical except for the operand of
`W<T>`'s `noexcept`, so the value flips between them and clang 19 and 22
agree on the flip. Every pair compiles with both clangs, and its static
assertions check the values. Each shape here is a **GAP** (still fail-open)
at commit `05e136606` (the variable-initialization read sets, on the class
declaration extents).

## Command

```
kiln++ -std=c++20 -fclang-compat=22 -fsyntax-only -fkiln-written-ref-keys \
  -fkiln-dump-written-refs fam-int.cpp | grep '^keys .*unaccounted='
```

The accounts are the same with `-fclang-compat=19`. Compare against
`clang++-19 -std=c++20 -fsyntax-only` and `clang++-22 -std=c++20 -fsyntax-only`
on both files of a pair. A sound key would read `unaccounted=1` in both files.

Values below are given as `-int` / `-long`.

## (a) Sibling static proofs

In `fam-*.cpp` and `cls-*.cpp`, `D6`'s base (`Meta` or `Other`) comes from
`noexcept(W<long>())` in `TrB<long>`'s member typedef. `D6` is in
`extent_miss` (`struct D6 : TrB<long>::type {}`), and `X(S{})` picks
`X(Meta *)` (value 1) or `X(Other *)` (value 2) by a base query of `D6`.
Each proof below accepts the part as a static proof over the built
expression and never sees that choice.

| Shape | Proof | Key | clang 19 / 22 | kiln |
|---|---|---|---|---|
| F1: function template body `f1<T>()` returns `X(S{}).v` | `function_body_is_proved` | `alias:A1<int>` | 2 / 1 | `rows=0 unaccounted=0` |
| F2: default argument `int x = X(S{}).v` of a function template | `default_arg_is_proved` | `alias:A2<int>` | 2 / 1 | `rows=0 unaccounted=0` |
| F3: default member initializer `int m = X(S{}).v` of a class template | `field_nsdmi_is_proved` | `alias:A3<int>` | 2 / 1 | `rows=0 unaccounted=0` |
| F5: enumerator `v = X(S{}).v` of a class template | `enum_part_is_proved` | `alias:A5<int>` | 2 / 1 | `rows=0 unaccounted=0` |
| F9: variable template initialized by `fx()`, a non-template constexpr function | non-template constexpr body (accepted as proved) | `alias:A9<int>` | 2 / 1 | `rows=0 unaccounted=0` |
| F10: variable template over `X2(0).v`, a non-template constructor's mem-initializer | non-template constexpr body (accepted as proved) | `alias:A10<int>` | 2 / 1 | `rows=0 unaccounted=0` |
| F11: `fx()` called directly in an alias template | non-template constexpr body (accepted as proved) | `alias:A11<int>` | 2 / 1 | `rows=0 unaccounted=0` |
| F12: non-dependent part of an alias template's own definition, `IC<int, X(S{}).v + 0 * sizeof(T)>` | evaluated once where the template is written; the key never re-reads it | `alias:A12<int>` | 2 / 1 | `rows=0 unaccounted=0` |
| C1: class template member with a non-value-dependent noexcept-specifier, `Z() noexcept(noexcept(Y(S{})))`, read by `__is_nothrow_constructible(Z<int>)` | `exception_spec_is_proved` | `alias:NI<Z<int>>` | false / true | `rows=0 unaccounted=0` |
| C2: `sizeof` of a non-template class whose array bound is `X(S{}).v` | `type_has_fixed_layout` | `alias:SZ2<int>` | 2 / 1 | `rows=0 unaccounted=0` |

Notes:

- F9 to F11 are the namespace-scope family: the reads of a non-template
  declaration made outside any holder.
- `exc_spec_is_fixed`, the address-probe predicate, was not probed. It has
  the same structure: it accepts a non-dependent `noexcept` expression as
  fixed.

## (b) The subobject walk does not see a charged base-clause key

`hb-*.cpp` uses
`template <class T> struct H : Pick<noexcept(W<T>()), Meta, Other>::type {}`
and `struct D6 : H<long> {}`.

- A base-clause key accounts `H<long>`'s base (`base-clause:H<long>`
  `rows=1 unaccounted=1`), so `H<long>`'s extent does not miss.
- So neither `H<long>` nor `D6` enters `extent_miss`. The memoized subobject
  walk (`operand_walk`) reads only `extent_miss`, so every read set that
  walks `D6` reads it as clean.

| Shape | Mechanism | Key | clang 19 / 22 | kiln |
|---|---|---|---|---|
| H1: variable template `v1 = X(S{}).v`, read by `IC<T, v1<T>>` | the variable's initialization read set walks `D6` | `alias:A1<int>` | 2 / 1 | `rows=0 unaccounted=0` |
| H2: trait `__is_convertible(D6 *, Meta *)` | the trait's read set walks `D6` | `alias:T7<Meta *>` | false / true | `rows=0 unaccounted=0` |

Control: give `H` a field `Dt<noexcept(W<T>())> d;`, where `Dt<false>` has a
deleted destructor. Then `H<long>` misses through its extent and both keys
read `unaccounted=1`.

## Shapes fixed at this head

These were fail-open before the variable-initialization read sets and now
charge, so they are not repeated here:

- the two variable template shapes: `X(S{}).v` through a conversion
  function's pointer result, and a cast `(D6 *)nullptr` read through an alias
  key;
- a static data member of a class template, with a dependent or a
  non-dependent initializer;
- a variable template partial specialization;
- an `int`-typed variable template;
- a trait in a variable's initializer;
- a namespace-scope variable;
- a static data member of a non-template class;
- a variable template that reads one of these.

The conformance test `written_refs/extent-var-init-reads.cpp` pins them. Its
known-gap rows are the F-shapes above.

## Index

- [`module-member-typedef/`](module-member-typedef/README.md): a module-instantiated member typedef trips the verifier in an image importer.
