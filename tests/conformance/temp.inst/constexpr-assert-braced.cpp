// [temp.inst]/8: a braced element in an unevaluated operand can need the body.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 6:56 error "invalid application of 'sizeof' to an incomplete type 'P'"
struct P;
template<class T> constexpr void bad() { static_assert(sizeof(T) > 0); }
using X = decltype((void(*[1])()){&bad<P>});
struct P {};
