// WP-5039 r2 (spec/ast.md §18.9.3): a `BaseClause` key (D<int>'s base clause)
// reaches X<int> between its `f` and `g` attempts.
//
// Reused first: `X<int> x0;` instantiates X<int> before the key, which
// reuses it and reaches `h` only through X<int>'s caller events.
// The key's delegations must be f, h, g in source order in both files
// (`keys` lines byte-identical to nested-key-order-base-clause-keyed-first.cpp,
// same line layout): a reused instantiation queued lazily on a nested
// key scope takes its delegation slot when queued, not after the
// direct attempts.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: nested-key-order-base-clause-reused-first.refs

template<class T> auto f(int) -> typename T::type; template<class T> auto f(...) -> int;
template<class T> auto g(int) -> typename T::type; template<class T> auto g(...) -> int;
template<class T> auto h(int) -> typename T::type; template<class T> auto h(...) -> int;
template<class T> struct X { using t = decltype(h<T>(0)); };
X<int> x0; // X<int> instantiated before the key: reused under it
template<class A, class B, class C> struct Base {};
template<class T> struct D : Base<decltype(f<T>(0)), typename X<T>::t, decltype(g<T>(0))> {};
D<int> d;
