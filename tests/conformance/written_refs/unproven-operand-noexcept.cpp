// A noexcept operand in a default template argument reads exception
// specifications that no row of the key records: the key charges
// although it has no rows (WP-5018). [expr.unary.noexcept], [temp.param]/10.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-noexcept.refs

template <class T, T v> struct IC { static constexpr T value = v; };
template <class T> T &&declval() noexcept;
void probe(int) noexcept;
void probe(long);
template <class T> struct Inner {
  template <class U = T> Inner() noexcept(noexcept(probe(declval<U>())));
};
template <class T> struct W { Inner<T> m; };
template <class T, bool B = noexcept(W<T>())> struct X : IC<bool, B> {};
template <class T> struct u : X<T> {};
static_assert(u<int>::value);
static_assert(!u<long>::value);
