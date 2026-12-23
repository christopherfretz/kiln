# WP-5824: a wrong `cert=1` over a variable of dependent type

Do not rely on `cert=1` of this shape. A variable template, or a static data member of a class template, declared with the
dependent type `T` (or `const T &`) whose initializer is not value-dependent and names a variable of another specialization that
something earlier in the unit has already instantiated (22: an enumerator, after another variable
template has evaluated the concept-id its initializer names).

```
template <class U> constexpr int wv = noexcept(U()) ? 1 : 2;
constexpr int earlier() { return wv<W>; }        // any earlier use
template <class T> constexpr T v = wv<W>;
template <class T> using R = I<v<T>>;            // the key of R<int> reads cert=1
```

What `wv<W>` substituted (the exception specification of a class template's constructor) is in no row and no
count of R's key. Without the earlier use (`-DALONE`), or with `v` declared `int` (`-DTYPE=int`), the same key
reads `cert=0`.

Each program compiles without a library header; its `static_assert` states the value, 2, or 1 with `-DFLIP`.
clang++-22, clang++-19 and g++ accept both sides of every program.

    kiln++ --target=x86_64-unknown-linux-gnu -std=c++20 -fclang-compat=22 -fsyntax-only \
      -fkiln-written-ref-keys -fkiln-dump-written-refs 01-noexcept.cpp | grep '^keys  key=alias:R@.*cert='

main is 074b58d6, pin is 93c1f65b; 22 and 19 are the compatibility levels. A certificate cell is `cert` without and
with `-DFLIP`. The last two columns hold for main and pin at both levels.

## A. Affected: `cert=1` and the value flips

01 to 09 vary the initializer of `wv<W>`; 11 to 22 vary the way it is named.

| program | what `v` names | main, 22 | main, 19 | pin, 22 | pin, 19 | value | value with `-DFLIP` | `-DALONE` | `-DTYPE=int` |
|---|---|---|---|---|---|---|---|---|---|
| `01-noexcept` | initializer `noexcept(U())` | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `03-concept-wrapped` | initializer: concept-id over a class template `NC<Wrap<U>>` | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `04-function-template` | initializer: call of a constexpr function template with an argument | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `05-function-concept` | initializer: call `f<U>()`, the body evaluates a concept | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `06-alias` | initializer: `sizeof` of an alias template specialization | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `07-default-argument` | initializer: member of a partial specialization chosen by a default template argument | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `08-requires` | initializer: `requires` expression | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `09-class-template` | initializer: `sizeof` of a class template specialization | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `11-nested-class` | static member of a nested class `S<W>::In::k` | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `12-static-member` | static data member of a class template `S<W>::k` | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `13-static-member-base` | the same through a base class `D::k` | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `14-member-template` | static data member template `S<W>::t<W>` | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `15-reference` | reference variable template `w<W>` | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `16-function-argument` | function argument `id(wv<W>)` | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `17-conditional` | conditional `true ? wv<W> : 0` | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `18-sum` | sum `0 + wv<W>` | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `19-member-of-variable` | member of a variable template specialization `w<W>.a`, its initializer calls a constexpr function template | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `20-array-element` | element of a variable template specialization `w<W>[0]`, its initializer calls a constexpr function template | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `21-static-class-member` | member of a static data member of class type `S<W>::p.a`, its initializer calls a constexpr function template | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `22-enumerator` | enumerator of a class template `E<W>::e`, after another variable template evaluated the concept-id its initializer names | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |

`23-kinds.cpp` has four keys instead of one: `v` as a static data member of a class template (`A`), of type `const T &`
(`B`) and as a partial specialization (`C`), and a concept as the reader (`sat:D`). All four read `cert=1` on main and
pin at both levels, with and without `-DFLIP`; each value flips. With `-DALONE` only `A` reads `cert=0`: it is the
first use, and the other three then come after it.

## B. Affected only when `W` is a plain class

A concept-id or a lambda as the initializer. With `W` a class template specialization both read `cert=0`. With a plain
class the value still flips with the class's own declaration `X() noexcept`.

| program | what `v` names | main, 22 | main, 19 | pin, 22 | pin, 19 | value | value with `-DFLIP` | `-DALONE` | `-DTYPE=int` |
|---|---|---|---|---|---|---|---|---|---|
| `31-concept-plain` | initializer: concept-id `NC<U>` | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |
| `32-lambda-plain` | initializer: call of a lambda | 1/1 | 1/1 | 1/1 | 1/1 | 2 | 1 | 0 | 0 |

## C. Not affected

Each of 41 to 46 was also tried with the ten initializers of A and B, for a class template specialization and for a plain
class, after an earlier use of the named entity and after an earlier use of the initializer's parts: always `cert=0`.
That is a test, not a proof. Also not affected in any program here: `v` declared `int`, and `v` with no earlier use.

| program | what `v` names | main, 22 | main, 19 | pin, 22 | pin, 19 | value | value with `-DFLIP` | `-DALONE` | `-DTYPE=int` |
|---|---|---|---|---|---|---|---|---|---|
| `41-auto-variable` | variable template declared `auto` | 0/0 | 0/0 | 0/0 | 0/0 | 2 | 1 | 0 | 0 |
| `42-structured-binding` | structured binding of a variable template specialization | 0/0 | 0/0 | 0/0 | 0/0 | 2 | 1 | 0 | 0 |
| `43-default-member-initializer` | default member initializer that reads `wv<W>` | 0/0 | 0/0 | 0/0 | 0/0 | 2 | 1 | 0 | 0 |
| `44-default-argument` | default function argument that reads `wv<W>` | 0/0 | 0/0 | 0/0 | 0/0 | 2 | 1 | 0 | 0 |
| `45-plain-variable` | plain variable initialized from `wv<W>` | 0/0 | 0/0 | 0/0 | 0/0 | 2 | 1 | 0 | 0 |
| `46-enumeration` | enumerator of a plain enumeration | 0/0 | 0/0 | 0/0 | 0/0 | 2 | 1 | 0 | 0 |
| `47-direct` | no other variable: `noexcept(W())` directly | 0/0 | 0/0 | 0/0 | 0/0 | 2 | 1 | 0 | 0 |
