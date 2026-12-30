// [expr.const.imm]: a delayed body can reveal an immediate function.
// gnu_inline suppresses the ordinary undefined-inline check.
//@ expect: compile-fail
//@ std: c++23
//@ skip(clang): clang 19 and 22 diagnose an immediate call at the reference
//@ diag: 12:25 error "immediate function 'f<P>' used before it is defined"
//@ diag: 11:50 note "'f<P>' defined here"
struct P;
consteval int identity(int i) { return i; }
template<class T>
__attribute__((gnu_inline)) inline constexpr int f(int n) { return identity(n); }
int use(int n) { return f<P>(n); }
struct P {};
