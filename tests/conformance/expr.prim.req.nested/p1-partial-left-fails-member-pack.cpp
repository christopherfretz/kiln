// [expr.prim.req.nested]/1, [temp.constr.op]/3, [temp.variadic]/8:
// p1-partial-left-fails-pack.cpp in a member function template: the fold is
// true (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6580, the fold is false
struct X {};
template <class T> concept Four = sizeof(T) == 4;
template <class T> struct M {
  template <class... U> static constexpr bool g() {
    return (... || ((void)sizeof(U), requires { requires (sizeof(typename T::q) > 0) || Four<U>; }));
  }
};
static_assert(M<X>::g<int, int>());
