// p3-member-qualifier-array-object-uninstantiated-run.cpp with the templates in a
// precompiled header: what the definition leaves to the instantiation (`A` of `a->A::`,
// `N::Q` of `a->N::Q::`) is in the stored qualifier (WP-5792).
//@ expect: run
//@ std: c++20
//@ pch: Inputs/member-qualifier-array-object.h
//@ stdout: 1 2 4 5 6
extern "C" int printf(const char *, ...);
struct B2 { int m() { return 7; } };
struct X : B2 {
  using A = B2;
  struct N { using Q = B2; };
};
struct Y {};
int main() {
  C<X> x;
  C<Y> y;
  printf("%d %d %d %d %d\n", x.g(), y.template h<0>(), y.r(), y.r2(), y.r3());
}
