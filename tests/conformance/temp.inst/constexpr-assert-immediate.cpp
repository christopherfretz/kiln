// [temp.inst]/8: a consteval function needs the definition immediately.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 6:56 error "invalid application of 'sizeof' to an incomplete type 'P'"
struct P;
template<class T> constexpr void bad() { static_assert(sizeof(T) > 0); }
consteval int g() { bad<P>(); return 1; }
struct P {};
