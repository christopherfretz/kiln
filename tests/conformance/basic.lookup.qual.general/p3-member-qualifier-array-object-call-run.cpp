// [temp.dep.type]/5.4: `A` of `a->A::m()` is found nowhere at the definition, and the class
// has a dependent base, so the instantiation C<X> finds the `A` of `X`: the call is valid,
// and so is the requirement. The definition alone is accepted
// (p3-member-qualifier-array-object-uninstantiated-run.cpp).
//@ xfail(kiln): the instantiation does not look `A` up in the element's class (WP-5817)
//@ expect: run
//@ stdout: call 7, requirement 9
extern "C" int printf(const char *, ...);
struct B2 { int m() { return 7; } };
struct X : B2 { using A = B2; };
template <class T> struct C : T {
  int f() { C a[1]; return a->A::m(); }
  int r() { return requires(C (&a)[1]) { a->A::m(); } ? 9 : 4; }
};
int main() {
  C<X> c;
  printf("call %d, requirement %d\n", c.f(), c.r());
}
