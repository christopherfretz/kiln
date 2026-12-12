// The noexcept operand selects another overload for each argument but
// both are noexcept, so the value is the same: the key still charges,
// since the selection is not recorded by the key (WP-5018).
// [expr.unary.noexcept], [over.match.best].
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-same-value.refs

template <class T, T v> struct IC { static constexpr T value = v; };
template <class T> T &&declval() noexcept;
void probe(int) noexcept;
void probe(long) noexcept;
template <class T> struct Inner {
  template <class U = T> Inner() noexcept(noexcept(probe(declval<U>())));
};
template <class T> struct W { Inner<T> m; };
template <class T, bool B = noexcept(W<T>())> struct X : IC<bool, B> {};
template <class T> using A = IC<bool, noexcept(W<T>())>;
static_assert(X<int>::value && X<long>::value);
static_assert(A<int>::value && A<long>::value);
