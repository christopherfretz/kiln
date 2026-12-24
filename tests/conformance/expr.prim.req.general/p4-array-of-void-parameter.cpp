// [dcl.array]/4, [expr.prim.req.general]/4: a parameter declared `T t[]`
// has the invalid type "array of void" for `void`, although `void *`, to
// which it would be adjusted, is valid (WP-6276). GCC accepts it.
//@ expect: compile-ok
//@ std: c++20
template <class T> concept Unbounded = requires(T t[]) { 1; };
template <class T> concept Bounded = requires(T t[3]) { 1; };
static_assert(!Unbounded<void> && !Bounded<void>);
static_assert(Unbounded<int> && Bounded<int> && Unbounded<int[2]>);
template <class T> struct Outer {
  template <class U> static constexpr bool both = requires(T t[], U u[]) { 1; };
};
static_assert(Outer<int>::both<int> && !Outer<int>::both<void> && !Outer<void>::both<int>);
// nor is an array of an abstract class, of functions or of arrays of unknown
// bound a type; GCC accepts these too
struct Abstract { virtual void f() = 0; };
static_assert(!Unbounded<Abstract> && !Unbounded<int()> && !Unbounded<int[]>);
static_assert(!Bounded<Abstract> && !Bounded<int()>);
