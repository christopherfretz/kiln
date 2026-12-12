// A function template's default template argument evaluated while a
// call in a key's region is deduced: a noexcept operand, or a variable
// template read outside the pure forms, charges the caller's key once
// the default is accepted (WP-5018, WP-4636). [temp.deduct.general]/5,
// [expr.unary.noexcept].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-deduced-default.refs

template <class T, T v> struct IC { static constexpr T value = v; };
template <class T> T &&declval() noexcept;
void probe(int) noexcept;
void probe(long);
template <class T> struct Inner {
  template <class U = T> Inner() noexcept(noexcept(probe(declval<U>())));
};
template <class T> struct W { Inner<T> m; };
template <class B, class D> constexpr bool base_of_v = __is_base_of(B, D);
struct Base {};
struct Yes : Base {};
struct No {};
template <class T, bool B = noexcept(W<T>())> IC<bool, B> f(T);
template <class T, bool B = base_of_v<Base, T>> IC<bool, B> g(T);
template <class T, bool V = decltype(f(T{}))::value> struct F : IC<bool, V> {};
template <class T, bool V = decltype(g(T{}))::value> struct G : IC<bool, V> {};
static_assert(F<int>::value && !F<long>::value);
static_assert(G<Yes>::value && !G<No>::value);
