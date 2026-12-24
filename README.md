# Programs for WP-6056: a clause names something that is made from a template

Each program compiles with and without `-DFLIP`. `FLIP` adds one explicit specialization, and the answer of the constraint changes. The certificate does not show it: `alias:A<int>` reads `cert=1` both times.

- 48 programs in two forms: `written-*.cpp` (the clause of a written template-head) and `concept-*.cpp` (the same clause as a concept). 96 files.
- main is 301d44dbb. Head is WP-5645 at 5beb1b0dc6, run with a build of a0a52e930b, which has the same compiler code. Both at levels 22 and 19. clang is 19 and 22.
- **In all 96 files main and the head both certify wrongly**, at both levels. The answers of main, the head and both clangs are the same everywhere: satisfied without `FLIP`, not satisfied with it. Each file asserts its answers.
- These 96 files are what the head still gets wrong in a search over 89 programs in five forms: a written head, a concept, an `auto` parameter, a generic lambda and a constructor. Each ran with the clause alone and beside `Any<T>`. **In that search there is no program that the head gets wrong and main does not.** For the last three forms neither certifies any.
- The other 28 of the 76 programs that main certifies wrongly in a written head or a concept read `cert=0` on the head, for example those that name an enumeration, an enumerator, a variable or a plain class.
- `TI` is `typename Tr<int>::type`, `Any<T>` is always true.

Command: `kiln++ -std=c++20 -fclang-compat=<22 or 19> -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs [-DFLIP] <file>`

In the tables `V` is the template parameter, "yes/no" is the answer without / with `FLIP`, and "1/1" the certificate without / with it.

## A function, an operator or a literal operator

| files `written-` and `concept-` | declared beside the clause | clause | flipped by | answer: main, head, clang 19, clang 22 | `cert`: main | `cert`: head |
|---|---|---|---|---|---|---|
| function | `constexpr int k() { return n<int>; }` | `k() == 4` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| function-type | `TI k();` | `sizeof(k()) == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| function-auto | `constexpr auto k() { return TI(1); }` | `sizeof(k()) == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| function-noexcept | `void k() noexcept(n<int> == 4);` | `noexcept(k())` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| function-default-arg | `constexpr int k(int i = n<int>) { return i; }` | `k() == 4` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| static-fn | `struct S { static constexpr int k() { return n<int>; } };` | `S::k() == 4` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| fn-of-arg | `constexpr int ov(int) { return n<int>; }` | `ov(V()) == 4` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| fn-of-arg-type | `TI ov(int);` | `sizeof(ov(V())) == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| fn-of-arg-req | `TI ov(int);` | `requires (V v) { requires sizeof(ov(v)) == 4; }` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| fn-of-arg-default | `constexpr int ov(int, int i = n<int>) { return i; }` | `ov(V()) == 4` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| fn-of-arg-noexcept | `void ov(int) noexcept(n<int> == 4);` | `noexcept(ov(V()))` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| fn-of-arg-param | `struct A1 {}; template<class> struct Pc { using t = int; }; void ov(typename Pc<int>::t);` | `requires (V v) { ov(v); }` | `Pc<int>` | yes/no, all four | 1/1 | 1/1 |
| return-constraint | `TI ov(int); template<class T, class U> concept Sm = __is_same(T, U);` | `requires (V v) { { ov(v) } -> Sm<int>; }` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| decltype-fn-arg | `TI ov(int);` | `__is_same(decltype(ov(V())), int)` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| noexcept-op | `constexpr int k() noexcept(n<int> == 4) { return 1; }` | `noexcept(sizeof(V) + k())` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| operator | `struct O {}; constexpr int operator+(O, int) { return n<int>; }` | `O() + V() == 4` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| operator-type | `struct O {}; TI operator+(O, int);` | `sizeof(O() + V()) == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| udl | `constexpr int operator""_k(unsigned long long) { return n<int>; }` | `1_k == 4` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| fn-template | `template<class T> constexpr int ft() { return n<int>; }` | `ft<V>() == 4` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| fn-template-type | `template<class T> TI ft();` | `sizeof(ft<V>()) == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| fn-template-auto | `template<class T> constexpr auto ft() { return TI(1); }` | `sizeof(ft<V>()) == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| default-arg-fn | `template<class T, class U = TI> constexpr int zf() { return sizeof(U); }` | `zf<V>() == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |

## A typedef or an alias

| files `written-` and `concept-` | declared beside the clause | clause | flipped by | answer: main, head, clang 19, clang 22 | `cert`: main | `cert`: head |
|---|---|---|---|---|---|---|
| typedef | - | `sizeof(TI) == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| typedef-align | - | `alignof(TI) == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| trait-alias-arg | - | `__is_same(TI, V)` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| alias-template | `template<class T> using Al = TI;` | `sizeof(Al<V>) == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| alias-template-dep | `template<class T> using Al = typename Tr<T>::type;` | `sizeof(Al<int>) == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |

## A member of a plain class, its own or from a base

| files `written-` and `concept-` | declared beside the clause | clause | flipped by | answer: main, head, clang 19, clang 22 | `cert`: main | `cert`: head |
|---|---|---|---|---|---|---|
| member-type | `struct S { using t = TI; };` | `sizeof(S::t) == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| base-type | `struct S : Y<int> {};` | `sizeof(S::t) == 4` | `Y<int>` | yes/no, all four | 1/1 | 1/1 |
| base-static-var | `struct S : Y<int> {};` | `S::k == 4` | `Y<int>` | yes/no, all four | 1/1 | 1/1 |
| base-static-fn | `struct S : Y<int> {};` | `S::fk() == 4` | `Y<int>` | yes/no, all four | 1/1 | 1/1 |
| trait-class-arg | `struct K { TI t; };` | `__is_same(decltype(K::t), V)` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |

## A concept

| files `written-` and `concept-` | declared beside the clause | clause | flipped by | answer: main, head, clang 19, clang 22 | `cert`: main | `cert`: head |
|---|---|---|---|---|---|---|
| concept-inner | `template<class T> concept Kq = sizeof(typename Tr<T>::type) == 4;` | `Kq<int>` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| default-arg-concept | `template<class T, class U = TI> concept Zc = sizeof(U) == 4;` | `Zc<V>` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |

## A type that a trait or a cast computes from an enumeration

| files `written-` and `concept-` | declared beside the clause | clause | flipped by | answer: main, head, clang 19, clang 22 | `cert`: main | `cert`: head |
|---|---|---|---|---|---|---|
| enum-trait | `enum G : TI {};` | `__is_same(__underlying_type(G), int)` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| trait-with-arg | `enum G : TI {};` | `__is_same(__underlying_type(G), V)` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |
| cast-enum | `enum G : TI {};` | `Any<V> && sizeof((G)V()) == 4` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |

## A member of a specialization

| files `written-` and `concept-` | declared beside the clause | clause | flipped by | answer: main, head, clang 19, clang 22 | `cert`: main | `cert`: head |
|---|---|---|---|---|---|---|
| spec-member-type | - | `sizeof(typename Y<int>::t) == 4` | `Y<int>` | yes/no, all four | 1/1 | 1/1 |
| spec-static | - | `Y<int>::k == 4` | `Y<int>` | yes/no, all four | 1/1 | 1/1 |
| spec-fn | - | `Y<int>::fk() == 4` | `Y<int>` | yes/no, all four | 1/1 | 1/1 |
| pack-size | `template<class... T> struct Pk { static constexpr int s = n<int>; };` | `Pk<V>::s == 4` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| class-tmpl-static | `enum G : TI {}; template<class T> struct Q { static constexpr bool value = sizeof(G) == 4; };` | `Q<V>::value` | `Tr<int>` | yes/no, all four | 1/1 | 1/1 |

## Near by, probably other packages: a variable template named with fixed arguments (WP-6079), a trait or `noexcept` behind a name or a constructor (WP-5834)

| files `written-` and `concept-` | declared beside the clause | clause | flipped by | answer: main, head, clang 19, clang 22 | `cert`: main | `cert`: head |
|---|---|---|---|---|---|---|
| var-template | - | `n<int> == 4` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| conditional-bound | - | `sizeof(V) == (n<int> == 4 ? 4 : 1)` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| ternary | - | `(n<int> == 4 ? true : false)` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| sizeof-arr-of-arg | - | `sizeof(V[n<int>]) == 16` | `n<int>` | yes/no, all four | 1/1 | 1/1 |
| class-tmpl-trait | `template<class> struct W {}; template<class T> struct Q { static constexpr bool value = __is_empty(T); };` | `!Q<V>::value` | `Q<int>` | yes/no, all four | 1/1 | 1/1 |
| class-noexcept | `template<class> struct Z { Z() noexcept; }; struct K : Z<int> {};` | `noexcept(K())` | `Z<int>` | yes/no, all four | 1/1 | 1/1 |
