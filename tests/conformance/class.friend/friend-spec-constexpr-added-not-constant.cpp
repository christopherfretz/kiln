// [dcl.constexpr]/1, [expr.const]: a friend that names a function template
// specialization and adds `constexpr` or `consteval` changes nothing: the
// function is not constexpr, so it is not usable in a constant expression,
// and it is not an immediate function (GCC 13/14/16;
// docs/status/deviations.md). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ skip(clang): clang 19/22 take the friend's specifier, so the specialization becomes constexpr
//@ diag: 32:15 error "static assertion expression is not an integral constant expression"
//@ diag: 32:15 note "non-constexpr function 'f<int>' cannot be used in a constant expression"
//@ diag: 17:24 note "declared here"
//@ diag: 33:15 error "static assertion expression is not an integral constant expression"
//@ diag: 33:15 note "non-constexpr function 'g<int>' cannot be used in a constant expression"
//@ diag: 18:24 note "declared here"

template <class T> int f(T x) { return x; }
template <class T> int g(T x) { return x; }
template <class T> constexpr int h(T x) { return x; }
template <class T> struct A {
  friend constexpr int f<T>(T);
  friend consteval int g<T>(T);
  friend consteval int h<T>(T);
};
A<int> a;
template <int N> struct K {};
template <class T> concept F = requires { typename K<f(T(5))>; };
static_assert(!F<int>);
int run(int x) { return f(x) + g(x) + h(x); } // valid: none is immediate
int (*p)(int) = &g<int>;
int (*q)(int) = &h<int>;
static_assert(f(5) == 5);
static_assert(g(5) == 5);
static_assert(h(5) == 5); // valid
