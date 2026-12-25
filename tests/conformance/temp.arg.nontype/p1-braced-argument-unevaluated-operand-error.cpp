// [temp.arg.nontype]/1, [expr.context]/1: after a braced template argument,
// also one that is ill-formed, the rest of an unevaluated operand is
// unevaluated again: the static member it names is not instantiated, so
// `Bad<int>::value` is no second error (WP-6030). clang 19 and 22 agree.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 11:29 error "expected expression"
template <int N> struct Num {};
template <class U> struct Bad { static constexpr int value = U::nope; };
using A = decltype(Num<{1 + }>());
using B = decltype(Bad<int>::value);
