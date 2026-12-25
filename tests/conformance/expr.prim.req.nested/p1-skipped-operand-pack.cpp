// [temp.variadic]/7-8, [temp.constr.op]/2, /3: a skipped operand that names
// the pack of the expansion around it still gives the expansion its length,
// also when no other part of the pattern names a pack. GCC 14 does not see
// the pack inside the requires-expression (WP-5771).
//@ expect: compile-ok
//@ std: c++20
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <class T> concept No = sizeof(T) == 99;
template <class T> constexpr bool no() { return false; }

template <class... Ts> constexpr bool call() {
  return (... || requires { requires no<X>() && sizeof(Bad<Ts>) > 0; });
}
static_assert(!call<int, int>() && !call<>());

template <class T, class... Ts> constexpr bool all() {
  return (... && requires { requires sizeof(T) == 1 || sizeof(Bad<Ts>) > 0; });
}
static_assert(all<X, int, long>());

template <class T> constexpr bool local(auto... u) {
  return (... || requires { requires (No<T> && (sizeof(u) > 0)); });
}
static_assert(!local<X>(1, 2));

template <class T, class... Ts> concept Any = (... || requires { requires No<T> && sizeof(Bad<Ts>) > 0; });
static_assert(!Any<X, int, int>);

template <class... A> struct P {
  template <class... B> static constexpr bool f() {
    return (... || requires { requires sizeof(A) == 99 && sizeof(B) > 0; });
  }
};
static_assert(!P<int, int>::f<int, int>() && !P<>::f<>());

// The pack is named in a lambda.
template <class T, class... Ts> constexpr bool lambda() {
  return (... || requires { requires No<T> && [](auto) { return sizeof(Ts) > 0; }(1); });
}
template <class T, class... Ts> constexpr bool lambda_or() {
  return (... && requires { requires sizeof(T) == 1 || [](auto) { return sizeof(Ts) == 0; }(1); });
}
static_assert(!lambda<X, int, long>() && lambda_or<X, int, long>());
