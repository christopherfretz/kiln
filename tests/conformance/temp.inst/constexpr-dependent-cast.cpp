// [temp.inst]/11: checking a dependent cast can discard its list of
// uses. Keep the check of the default argument's constexpr body.
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang delays the cast itself until instantiation
//@ diag: 8:48 error "invalid application of 'sizeof' to an incomplete type 'P'"
struct P;
template<class T> constexpr int bad() { return sizeof(T); }
template<class T> struct A { constexpr A(int, int n = bad<T>()) {} };
template<int N> void f() { (void)A<P>(N); }
