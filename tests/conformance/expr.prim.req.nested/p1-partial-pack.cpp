// [temp.variadic]/8, [temp.constr.op]/2: a skipped operand that names the pack
// of the fold around the requires-expression: it is not instantiated, and the
// fold has its length. clang 19 and 22 and GCC 13 and 16.1 accept (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6580, an operand that names a pack is always substituted
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <class T> constexpr bool no() { return false; }
template <class... Ts> constexpr bool call() {
  return (... || requires { requires no<X>() && sizeof(Bad<Ts>) > 0; });
}
static_assert(!call<int, int>() && !call<>());
