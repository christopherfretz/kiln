// [temp.variadic]/7: p1-skipped-operand-pack.cpp in a generic lambda of a
// function template, whose own pack the skipped operand names (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 and 22 do not end
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <class T> concept No = sizeof(T) == 99;
template <class T> constexpr bool no() { return false; }

template <class T> constexpr bool outer() {
  return [](auto... u) { return (... || requires { requires No<T> && sizeof(u) > 0; }); }(1, 2);
}
template <class T> constexpr bool skipped() {
  return [](auto... u) { return (... || requires { requires no<T>() && sizeof(Bad<T>) > sizeof(u); }); }(1, 2);
}
template <class T> constexpr bool none() {
  return [](auto... u) { return (... || requires { requires no<T>() && sizeof(Bad<T>) > sizeof(u); }); }();
}
template <class T> constexpr bool all() {
  return [](auto... u) { return (... && requires { requires no<T>() || sizeof(u) > 0; }); }(1, 2);
}
static_assert(!outer<X>() && !skipped<X>() && !none<X>() && all<X>());
