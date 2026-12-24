// [temp.dep.type]/5.4: `C` is the current instantiation with a dependent base and the
// definition finds no `A`, so `A` of `a->A::m()` is looked up in the instantiation. clang
// 19 and 22 also leave `N::Q` to it, where the `N` of the definition has no `Q`; g++
// rejects that. Here none of them is needed: C<X>::f and C<X>::second, valid because `X`
// has the names, are not instantiated, the `if constexpr` branches are discarded, and the
// requirements are not satisfied, as `Y` has none of the names
// ([expr.prim.req.general]/5). The call of C<X>::f is in
// p3-member-qualifier-array-object-call-run.cpp (WP-5792).
//@ expect: run
//@ stdout: f not called 1, discarded 2 3, requirement 4 5 6
extern "C" int printf(const char *, ...);
namespace N {}
struct S {};
struct B2 { int m() { return 7; } };
struct X : B2 {
  using A = B2;
  struct N { using Q = B2; };
};
struct Y {};
template <class T> struct C : T {
  int f() { C a[1]; return a->A::m(); }
  int second() { C a[1]; return a->N::Q::m(); }
  int g() { return 1; }
  template <int I> int h() {
    C a[1];
    if constexpr (I)
      return a->A::m();
    else
      return 2;
  }
  template <int I> int h2() {
    C a[1];
    if constexpr (I)
      return a->N::Q::m() + a->S::Q::m();
    else
      return 3;
  }
  int r() { return requires(C (&a)[1]) { a->A::m(); } ? 9 : 4; }
  int r2() { return requires(C (&a)[1]) { a->N::Q::m(); } ? 9 : 5; }
  int r3() { return requires(C (&a)[1]) { a->S::Q::m(); } ? 9 : 6; }
};
int main() {
  C<X> x;
  C<Y> y;
  printf("f not called %d, discarded %d %d, requirement %d %d %d\n", x.g(), y.template h<0>(),
         y.template h2<0>(), y.r(), y.r2(), y.r3());
}
