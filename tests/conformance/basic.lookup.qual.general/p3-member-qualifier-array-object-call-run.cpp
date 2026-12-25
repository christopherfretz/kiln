// [temp.dep.type]/5.4: `A` of `a->A::m()` is found nowhere at the definition, and the class
// has a dependent base, so the instantiation C<X> finds the `A` of `X`: the call is valid,
// and so is the requirement (WP-5817). So does it for `a->N::Q::m()`, where the `N` of the
// definition has no `Q`, in clang 19 and 22; g++ 13, 14 and 16.1 reject that definition.
// For the definitions alone see p3-member-qualifier-array-object-uninstantiated-run.cpp.
//@ expect: run
//@ stdout: call 7 7, requirement 9 9
extern "C" int printf(const char *, ...);
namespace N {}
struct B1 { int m() { return 1; } };
struct B2 { int m() { return 7; } };
struct X : B1, B2 {
  using A = B2;
  struct N { using Q = B2; };
};
template <class T> struct C : T {
  int f() { C a[1]; return a->A::m(); }
  int second() { C a[1]; return a->N::Q::m(); }
  int r() { return requires(C (&a)[1]) { a->A::m(); } ? 9 : 4; }
  int r2() { return requires(C (&a)[1]) { a->N::Q::m(); } ? 9 : 4; }
};
int main() {
  C<X> c;
  printf("call %d %d, requirement %d %d\n", c.f(), c.second(), c.r(), c.r2());
}
