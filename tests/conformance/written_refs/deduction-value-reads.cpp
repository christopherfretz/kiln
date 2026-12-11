// A failed or rejected Deduction key accounts the values its substitution
// reads by constant evaluation (spec/ast.md §18.14.11). `SV<long>::value`
// reads `TrB<long>::type`, whose selection rests on the unkeyed
// `noexcept(W<long>())`: with `W`'s noexcept over `sizeof(long)` the value
// flips and each deduction below succeeds, so each failed key charges
// (`unaccounted=1`) wherever the read sits: the trailing return type, a
// parameter type, a type default, a non-type default, and a callee deduced
// in the signature (both the inner and the outer key). The keyed callers
// charge too: `R` through the callee's signature, `BR` and the partial
// specialization of `P` through their delegation to the failed key.
// Controls that stay complete: a value that is a pure expression of the
// arguments (`SVc`), an explicit specialization's value (`SVx`), a value
// with a complete `var-init` key of its own (`SVd`, delegated to from a
// non-type default in `fd` and from the trailing return type in `fs`), a
// call with a complete `constexpr-body` key of its own (`cfn`, delegated
// to from the trailing return type in `b3`), and a clean sibling deduction
// next to a charged one in one alias (`fc` in `Both`). The answers are checked at the end against `Yes`, so the twin
// over `sizeof(long)` differs only in `W`.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: deduction-value-reads.refs

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
template <class T> struct SV { static constexpr int value = __is_same(typename TrB<T>::type, Meta) ? 1 : 2; };

// The trailing return type.
template <class T> auto f(T) -> typename EI<SV<T>::value == 1, int>::type;
long f(...);
using F1 = decltype(f(1L));

// A parameter type.
template <class T> int h(T, typename EI<SV<T>::value == 1, int>::type * = 0);
long h(...);
using H1 = decltype(h(1L));

// A type default and a non-type default.
template <class T, class = typename EI<SV<T>::value == 1, int>::type> int g(T);
long g(...);
using G1 = decltype(g(1L));
template <class T, int N = SV<T>::value, class = typename EI<N == 1, int>::type> int d(T);
long d(...);
using D1 = decltype(d(1L));

// A callee deduced in the signature.
template <class T> auto fo(T) -> typename EI<SV<T>::value == 1, int>::type;
template <class T> auto outer(T t) -> decltype(fo(t), 0);
long outer(...);
using O1 = decltype(outer(1L));

// Keyed callers.
template <class T> using R = decltype(f(T()));
template <class T> using BR = decltype(g(T()));
template <class T, class = int> struct P { static constexpr int v = 2; };
template <class T> struct P<T, decltype(g(T()))> { static constexpr int v = 1; };
using R1 = R<long>;
using BR1 = BR<long>;
constexpr int P1 = P<long>::v;

// Controls.
template <class T> struct SVc { static constexpr int value = __is_same(T, long) ? 1 : 2; };
template <class T> struct SVx { static constexpr int value = 2; };
template <> struct SVx<long> { static constexpr int value = 1; };
template <class T> auto fc(T) -> typename EI<SVc<T>::value == 1, int>::type;
long fc(...);
template <class T> auto fx(T) -> typename EI<SVx<T>::value == 1, int>::type;
long fx(...);
struct NoDef { NoDef(int); };
template <class T> struct SVd { static constexpr bool value = __is_constructible(T); };
template <class T> struct Tag { Tag(T); };
template <class T, typename EI<SVd<T>::value, bool>::type = true> int fd(Tag<T>);
long fd(...);
template <class T> auto fs(Tag<T>) -> typename EI<SVd<T>::value, int>::type;
long fs(...);
template <class T> constexpr int cfn() { return __is_same(T, int) ? 1 : 2; }
template <class T> auto b3(T) -> typename EI<cfn<T>() == 1, int>::type;
long b3(...);
static_assert(__is_same(decltype(fc(1)), long) && __is_same(decltype(fx(1)), long));
static_assert(__is_same(decltype(fc(1L)), int) && __is_same(decltype(fx(1L)), int));
static_assert(__is_same(decltype(fd(Tag<NoDef>(1))), long));
static_assert(__is_same(decltype(fd(Tag<int>(1))), int));
static_assert(__is_same(decltype(fs(Tag<NoDef>(1))), long));
static_assert(__is_same(decltype(b3(1L)), long) && __is_same(decltype(b3(1)), int));
template <class A, class B> struct Pair {};
template <class T> using Both = Pair<decltype(f(T())), decltype(fc(0))>;
using Both1 = Both<long>;

// The answers (clang 19 and 22): every deduction over `SV<long>` succeeds
// exactly when `W<long>()` is `noexcept`.
constexpr bool Yes = noexcept(W<long>());
template <bool B> using Pickd = typename Pick<B, int, long>::type;
static_assert(__is_same(F1, Pickd<Yes>) && __is_same(H1, Pickd<Yes>));
static_assert(__is_same(G1, Pickd<Yes>) && __is_same(D1, Pickd<Yes>));
static_assert(__is_same(O1, Pickd<Yes>) && __is_same(R1, Pickd<Yes>));
static_assert(__is_same(BR1, Pickd<Yes>) && P1 == (Yes ? 1 : 2));
static_assert(__is_same(Both1, Pair<Pickd<Yes>, long>));
