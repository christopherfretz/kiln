// [temp.inst]/8: a trait can discard the computation of an exception specification.
//@ expect: compile-fail
//@ std: c++23
//@ diag: 6:56 error "invalid application of 'sizeof' to an incomplete type 'P'"
struct P;
template<class T> constexpr void bad() { static_assert(sizeof(T) > 0); }
template<class T> struct A { void (*i)() = &bad<T>; };
struct Z { A<P> p; };
template<class T> int f() { return __is_nothrow_constructible(Z); }
struct P {};
