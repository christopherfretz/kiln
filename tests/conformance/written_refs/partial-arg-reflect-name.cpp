// The name in a reflect-expression's operand has no entry. A match rejected
// on it commits a failed key that counts a miss at the name, and so does a
// completed match: neither key claims to be complete (WP-5613).
// [expr.reflect], [temp.spec.partial.match], [temp.deduct.general]/8.
//@ std: c++26
//@ args: -freflection -fkiln-written-ref-keys
//@ written-refs: partial-arg-reflect-name.refs
//@ skip(clang): clang does not implement P2996 reflection

struct S {
  int size;
  using type = int;
};

template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)^^T::size)> { static constexpr int v = 1; };
static_assert(P<S>::v == 1);
static_assert(P<int>::v == 0);

template <class T, class = void> constexpr int V = 0;
template <class T> constexpr int V<T, decltype((void)^^typename T::type)> = 1;
static_assert(V<S> == 1);
static_assert(V<int> == 0);

// A lookup recorded before the failing name: the failed key keeps it.
template <class...> using vt = void;
template <class T, class = void> struct Q { static constexpr int v = 0; };
template <class T> struct Q<T, vt<typename T::type, decltype(^^T::nope)>> { static constexpr int v = 1; };
static_assert(Q<S>::v == 0);
