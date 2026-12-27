// A key's account does not follow what else the unit declares (WP-5824,
// spec/ast.md §18.14.11): `Y<int>`'s constructor is instantiated and no row
// or key names it, so both readers of `v` are charged after a
// charged class that they do not read, as in extent-var-init-order-alone.cpp.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-order-before.refs

struct X { X(); };
template <class U> struct Y { int i; constexpr Y() : i(noexcept(X()) ? 1 : 2) {} };
template <int N> struct I { static constexpr int n = N; };
template <class T> struct W { W() noexcept(sizeof(T) == 8); };
template <bool B> struct Q {};
struct Unrelated : Q<noexcept(W<long>())> {};
template <class T> constexpr int v = Y<int>().i;
template <class T> using R = I<v<T>>;
template <class T> concept C = v<T> == 1;
static_assert(R<int>::n == 2);
static_assert(!C<int>);
