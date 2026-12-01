// [temp.param]/15, [temp.dep.type]/9, [temp.dep.constexpr]/2,
// [expr.prim.lambda.closure]/2: a default template argument substituted
// with dependent prior arguments (`p<T>` in an alias template) is still a
// template pattern: a lambda-expression in it gets a dependent closure
// type, so its call is value-dependent and is evaluated only when the
// arguments are known (`P<int>`, `P<A>`), as GCC 16.1 does (GCC PR
// c++/101181, g++.dg/cpp2a/lambda-uneval16.C). clang 19 and 22 give the
// closure a never-dependent type there and then fail to evaluate the
// body that still names the open parameter ("non-type template argument
// is not a constant expression"); WP-3845 pinned that rejection, WP-3860
// follows the standard (and GCC) for a default template argument as kiln
// and clang do for an alias template
// (lambda-in-alias-template-dependent-args.cpp). Each body form reached
// the Oven unsubstituted before WP-3845 (ICE) and WP-3860 (rejected).
//@ oracle: gcc
//@ skip(clang): clang 19/22 evaluate a lambda in a default template argument substituted with dependent arguments and reject the program
//@ std: c++20
//@ strict-diags
template <class T, bool = [] {
  if constexpr (requires { typename T::type; })
    return true;
  return false;
}()>
struct p {
  using type = void;
};
template <class T> struct p<T, true> {
  using type = typename T::type;
};
template <class T> using P = typename p<T>::type;

struct A {
  using type = char;
};
// Valid controls: the lambda returns false, then true.
using type1 = P<int>;
using type1 = void;
using type2 = P<A>;
using type2 = char;

// The other body forms, each with an instantiation.
template <class T, int = [] { return sizeof(T); }()> struct p1 {
  static constexpr int v = 1;
};
template <class T> using P1 = p1<T>;
template <class T, int = [] { int x = sizeof(T); return x; }()> struct p2 {
  static constexpr int v = 2;
};
template <class T> using P2 = p2<T>;
template <class T, int = [] { while (sizeof(T) > 100) {} return 1; }()> struct p3 {
  static constexpr int v = 3;
};
template <class T> using P3 = p3<T>;
template <class T, int = [] { switch (sizeof(T)) { default: return 1; } }()> struct p4 {
  static constexpr int v = 4;
};
template <class T> using P4 = p4<T>;
template <class T, int = [] { int s = 0; for (int x : T{}) s += x; return s; }()> struct p5 {
  static constexpr int v = 5;
};
template <class T> using P5 = p5<T>;
template <class T, int = [] { T::f(); return 0; }()> struct p6 {
  static constexpr int v = 6;
};
template <class T> using P6 = p6<T>;
template <class T, bool = [] { if (requires { typename T::type; }) return true; return false; }()>
struct p7 {
  static constexpr int v = 7;
};
template <class T> using P7 = p7<T>;

struct Range {
  int a[3] = {1, 2, 3};
  constexpr const int *begin() const { return a; }
  constexpr const int *end() const { return a + 3; }
};
struct F {
  static constexpr void f() {}
};
static_assert(P1<char>::v == 1 && __is_same(P1<char>, p1<char, 1>));
static_assert(P2<int>::v == 2 && __is_same(P2<int>, p2<int, sizeof(int)>));
static_assert(P3<int>::v == 3 && __is_same(P3<int>, p3<int, 1>));
static_assert(P4<int>::v == 4 && __is_same(P4<int>, p4<int, 1>));
static_assert(P5<Range>::v == 5 && __is_same(P5<Range>, p5<Range, 6>));
static_assert(P6<F>::v == 6 && __is_same(P6<F>, p6<F, 0>));
static_assert(P7<A>::v == 7 && __is_same(P7<A>, p7<A, true>));
static_assert(__is_same(P7<int>, p7<int, false>));

int main() {}
