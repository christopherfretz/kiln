// [temp.inst]/8: a dependent cast can discard the default argument it checked.
//@ expect: compile-fail
//@ std: c++23
//@ skip(clang): clang delays the cast itself until instantiation
//@ diag: 7:56 error "invalid application of 'sizeof' to an incomplete type 'P'"
struct P;
template<class T> constexpr void bad() { static_assert(sizeof(T) > 0); }
template<class T> struct A { constexpr A(int, void (*p)() = &bad<T>) {} };
template<int N> void f() { (void)A<P>(N); }
struct P {};
