//@ std: c++17
//@ expect: compile-ok
//@ skip(clang): clang 19 and 22 go on behind the deleted call, look up the operator and instantiate Trap<int> (docs/status/deviations.md, WP-5745)
// [temp.deduct.general]/8: a call of a deleted function is ill-formed, so the
// substitution fails in the operand, and nothing around it is substituted.
template <class T> struct Trap {
  static_assert(sizeof(T) == 0, "instantiated behind the failure");
  using type = int;
};
struct B {};
template <class T> struct S {};
int del(B) = delete;
template <class T> typename Trap<T>::type operator+(int, S<T>);

template <class T> auto q(T t) -> decltype(del(t) + S<int>());
char (&q(...))[7];
static_assert(sizeof(q(B())) == 7);
