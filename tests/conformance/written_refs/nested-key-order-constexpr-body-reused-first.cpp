// WP-5039 r2 (spec/ast.md §18.9.3): a `ConstexprBody` key (cf<int>'s body, evaluated in W<int>'s
// base clause; withheld, so W<int>'s key carries its delegations)
// reaches X<int> between its `f` and `g` attempts.
// Reused first: `X<int> x0;` instantiates X<int> before the key, which
// reuses it and reaches `h` only through X<int>'s caller events.
// The key's delegations must be f, h, g in source order in both files
// (`keys` lines byte-identical to nested-key-order-constexpr-body-keyed-first.cpp,
// same line layout): a reused instantiation queued lazily on a nested
// key scope takes its delegation slot when queued, not after the
// direct attempts.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: nested-key-order-constexpr-body-reused-first.refs

template<class T> auto f(int) -> typename T::type; template<class T> auto f(...) -> int;
template<class T> auto g(int) -> typename T::type; template<class T> auto g(...) -> int;
template<class T> auto h(int) -> typename T::type; template<class T> auto h(...) -> int;
template<class T> struct X { using t = decltype(h<T>(0)); };
X<int> x0; // X<int> instantiated before the key: reused under it
template<class T, T v> struct IC { static constexpr T value = v; };
struct Tag {};
template<class T> constexpr bool cf(Tag) {
  return (sizeof(f<T>(0)) + sizeof(X<T>) + sizeof(g<T>(0))) == 1;
}
template<class T> struct W : IC<bool, cf<T>(Tag{})> {};
static_assert(!W<int>::value, "");
