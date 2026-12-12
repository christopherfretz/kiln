// A deduced callee's specialization keeps whether its signature evaluated
// an unproven operand, so a key whose call finds it formed earlier (here
// by the aliases, outside any key), directly, through a nested deduction,
// with explicit arguments or memoized as rejected, charges as the first
// deduction would (WP-5018 F2). [temp.deduct.general]/5.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-signature-warm.refs

template <class T, T v> struct IC { static constexpr T value = v; };
template <bool B, class T = void> struct EI {};
template <class T> struct EI<true, T> { using type = T; };
template <class T> T &&declval() noexcept;
void probe(int) noexcept;
void probe(long);
template <class T> struct Inner { template <class U = T> Inner() noexcept(noexcept(probe(declval<U>()))); };
template <class T> struct W { Inner<T> m; };
template <class T> IC<bool, noexcept(W<T>())> f(T);
template <class T> auto g(T t) -> decltype(f(t));
template <class T> typename EI<noexcept(W<T>()), IC<int, 1>>::type r(T);
IC<int, 2> r(...);
template <class T> IC<unsigned, sizeof(T)> c(T);
template <class T> IC<bool, noexcept(W<T>())> e();
using F0 = decltype(f(0));
using F1 = decltype(f(0L));
using G0 = decltype(g(0));
using G1 = decltype(g(0L));
using R1 = decltype(r(0L));
using C0 = decltype(c(0));
using E0 = decltype(e<int>());

template <class T, bool V = decltype(f(T{}))::value> struct F : IC<bool, V> {};
template <class T, bool V = decltype(g(T{}))::value> struct G : IC<bool, V> {};
template <class T, int V = decltype(r(T{}))::value> struct R : IC<int, V> {};
template <class T, bool V = decltype(e<T>())::value> struct E : IC<bool, V> {};
static_assert(F<int>::value && !F<long>::value);
static_assert(G<int>::value && !G<long>::value);
static_assert(R<int>::value == 1 && R<long>::value == 2);
static_assert(E<int>::value && !E<long>::value);

// Other key kinds.
template <class T> using A = IC<bool, decltype(f(T{}))::value>;
template <class T, IC<bool, decltype(g(T{}))::value> V = {}> struct N {
  static constexpr bool value = V.value;
};
template <class T> concept C = decltype(r(T{}))::value == 1;
static_assert(A<int>::value && !A<long>::value);
static_assert(N<int>::value && !N<long>::value);
static_assert(C<int> && !C<long>);

// Control: a fixed-layout sizeof stays complete when warm.
template <class T, unsigned V = decltype(c(T{}))::value> struct Cf : IC<unsigned, V> {};
template <class T> using AC = IC<unsigned, decltype(c(T{}))::value>;
static_assert(Cf<int>::value == 4 && AC<int>::value == 4);
