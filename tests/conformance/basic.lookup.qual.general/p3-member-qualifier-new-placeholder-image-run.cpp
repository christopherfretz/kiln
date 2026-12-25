// p3-member-qualifier-new-placeholder-pch-run.cpp through a module interface with
// `-fkiln-bmi-image`: the image has no place for the placeholder of `new auto(e)`, so this
// interface gets none and is read from its text (WP-6021).
//@ module: member_qualifier_new_placeholder=Inputs/member_qualifier_new_placeholder.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ std: c++20
//@ expect: run
//@ stdout: 50 50 4
import member_qualifier_new_placeholder;
extern "C" int printf(const char *, ...);
struct B2 { int m() { return 50; } };
struct X : B2 { struct N { using B = B2; }; };
int main() {
  C<X> c;
  c.a[0] = &c;
  printf("%d %d %d\n", c.f({0}), c.g({0}), c.k({0}));
}
