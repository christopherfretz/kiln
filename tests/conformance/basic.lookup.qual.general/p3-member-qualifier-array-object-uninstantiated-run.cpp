// [temp.dep.type]/5.4: `C` is the current instantiation with a dependent base and the
// definition finds no `A`, so `A` of `a->A::m()` is looked up in the instantiation. Here
// none needs it: C<X>::f, valid because `X` has an `A`, is not instantiated, the `if
// constexpr` branch is discarded, and the requirement is not satisfied, as `Y` has no `A`
// ([expr.prim.req.general]/5). The call of C<X>::f is in
// p3-member-qualifier-array-object-call-run.cpp (WP-5792).
//@ expect: run
//@ stdout: f not called 1, discarded 2, requirement 4
extern "C" int printf(const char *, ...);
struct B2 { int m() { return 7; } };
struct X : B2 { using A = B2; };
struct Y {};
template <class T> struct C : T {
  int f() { C a[1]; return a->A::m(); }
  int g() { return 1; }
  template <int I> int h() {
    C a[1];
    if constexpr (I)
      return a->A::m();
    else
      return 2;
  }
  int r() { return requires(C (&a)[1]) { a->A::m(); } ? 9 : 4; }
};
int main() {
  C<X> x;
  C<Y> y;
  printf("f not called %d, discarded %d, requirement %d\n", x.g(), y.template h<0>(), y.r());
}
