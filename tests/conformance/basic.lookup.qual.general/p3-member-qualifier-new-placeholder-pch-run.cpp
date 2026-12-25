// [basic.lookup.qual.general]/2-3: the type of `new auto(h.z)` is not known at the definition, so
// `N` after an index with it is looked up again, also when the template comes from a precompiled
// header: that the type was a placeholder is stored (WP-6021).
// GCC keeps the definition's (docs/status/deviations.md, WP-6021).
//@ expect: run
//@ std: c++20
//@ pch: Inputs/member-qualifier-new-placeholder.h
//@ stdout: 50 50 4
extern "C" int printf(const char *, ...);
struct B2 { int m() { return 50; } };
struct X : B2 { struct N { using B = B2; }; };
int main() {
  C<X> c;
  c.a[0] = &c;
  printf("%d %d %d\n", c.f({0}), c.g({0}), c.k({0}));
}
