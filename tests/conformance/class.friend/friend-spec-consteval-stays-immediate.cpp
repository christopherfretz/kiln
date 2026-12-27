// [dcl.constexpr]/1, [expr.const.imm]: a friend that names a specialization
// of a consteval function template and leaves the specifier out, or writes
// `constexpr`, does not take `consteval` away: the specialization is still
// an immediate function (clang 22 and GCC 13/14/16 reject the same uses).
// WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ skip(clang): clang 19/22 take the friend's specifier, so the specialization has no constant value
//@ diag: 27:18 error "cannot take address of consteval function 'f<int>' outside of an immediate invocation"
//@ diag: 19:34 note "declared here"
//@ diag: 28:25 error "call to consteval function 'f<int>' is not a constant expression"
//@ diag: 28:27 note "function parameter 'x' with unknown value cannot be used in a constant expression"
//@ diag: 28:13 note "declared here"
//@ diag: 29:26 error "call to consteval function 'g<int>' is not a constant expression"
//@ diag: 29:28 note "function parameter 'x' with unknown value cannot be used in a constant expression"
//@ diag: 29:14 note "declared here"

template <class T> consteval int f(T x) { return x; }
template <class T> consteval int g(T x) { return x; }
template <class T> struct A {
  friend int f<T>(T);
  friend constexpr int g<T>(T);
};
A<int> a;
static_assert(f(5) + g(5) == 10); // valid
int (*p)(int) = &f<int>;
int use(int x) { return f(x); }
int use2(int x) { return g(x); }
