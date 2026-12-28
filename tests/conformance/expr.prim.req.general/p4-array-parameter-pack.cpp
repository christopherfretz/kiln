// [temp.variadic]/5, [expr.prim.req.general]/4: a parameter pack of arrays,
// `T (...t)[3]`, has one parameter per element, each a pointer (WP-6276).
//@ expect: compile-ok
//@ std: c++20
template <class A, class B> inline constexpr bool same = false;
template <class A> inline constexpr bool same<A, A> = true;
template <class... T> concept P = requires(T (...t)[3]) { 1; };
static_assert(P<> && P<int> && P<int, char>);
template <class... T> concept Unbounded = requires(T (...t)[]) { 1; };
static_assert(Unbounded<> && Unbounded<int> && Unbounded<int, char[2]>);
template <class... T> struct O { static constexpr bool x = requires(T (...t)[3]) { 1; }; };
static_assert(O<>::x && O<int>::x && O<int, char>::x);
template <class... T> concept Pointers = requires(T (...t)[3]) {
  requires sizeof...(t) == sizeof...(T);
  requires (... && same<decltype(t), T *>);
};
static_assert(Pointers<> && Pointers<int> && Pointers<int, const char>);
template <class... T> concept TwoBounds = requires(T (...t)[2][3]) { requires (... && same<decltype(t), T (*)[3]>); };
static_assert(TwoBounds<> && TwoBounds<int, char>);
template <class... T> concept Mixed = requires(int a, T (...t)[3], int b) { a = b; requires sizeof...(t) == 2; };
static_assert(Mixed<int, char> && !Mixed<int>);
// an element that is no array element type
static_assert(!P<int &> && !P<int, int &> && !Unbounded<int, void>);
// the pack is known first, the other parameter later, and the reverse
template <class... T> struct Outer {
  template <class U> static constexpr bool v = requires(T (...t)[3], U u) { u; requires sizeof...(t) == sizeof...(T); };
};
static_assert(Outer<>::v<int> && Outer<int, char>::v<int> && !Outer<int>::v<void>);
template <class U> struct Inner {
  template <class... T> static constexpr bool v = requires(U u, T (...t)[3]) {
    u;
    requires sizeof...(t) == sizeof...(T);
    requires (... && same<decltype(t), T *>);
  };
};
static_assert(Inner<int>::v<> && Inner<int>::v<int, char> && !Inner<int>::v<void> && !Inner<void>::v<int>);
