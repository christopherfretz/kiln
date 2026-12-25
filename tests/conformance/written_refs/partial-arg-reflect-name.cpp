// The name in a reflect-expression's operand has a row. A match rejected on it
// commits a failed key with an unresolved row for the name, and a completed
// match a key with the row of what it found (WP-5613, WP-5560).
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

// A match rejected on such a name in a requirement keeps its failed key.
template <class T, class = void> struct R { static constexpr int v = 0; };
template <class T>
struct R<T, decltype((void)sizeof(int[requires { ^^T::size; } ? 1 : -1]))> {
  static constexpr int v = 1;
};
static_assert(R<S>::v == 1);
static_assert(R<int>::v == 0);

// The miss is at the name, not at the operator.
template <class T> T dv();
template <class T>
using al = decltype((void)([](auto *p) -> decltype(^^T::size) { return ^^T::size; }(dv<T *>())));
template <class T> constexpr int f(al<T> *) { return 1; }
template <class T> constexpr int f(...) { return 0; }
static_assert(f<int>((int *)nullptr) == 0);

// No miss while the operand is still dependent.
template <class T> struct M {
  template <class U, class = void> struct in { static constexpr int v = 0; };
  template <class U> struct in<U, decltype((void)^^U::size)> { static constexpr int v = 1; };
};
static_assert(M<S>::in<S>::v == 1);
static_assert(M<S>::in<int>::v == 0);

// Nor for a name in a pack expansion without elements.
constexpr int any(...) { return 0; }
template <class T, class... Ts>
constexpr auto pack(T *, Ts *...) -> decltype((any((Ts *)nullptr, ^^T::nope) + ... + 0)) { return 1; }
constexpr int pack(...) { return 0; }
static_assert(pack((S *)nullptr) == 1);
static_assert(pack((S *)nullptr, (int *)nullptr) == 0);
