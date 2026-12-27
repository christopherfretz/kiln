// p3-member-qualifier-dependent-base-module-run.cpp through the module's declaration
// image (`-fkiln-bmi-image`).
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ std: c++20
//@ expect: run
//@ module: member_qualifier_dependent_base=Inputs/member_qualifier_dependent_base.cppm
//@ stdout: 50 50 50 50 50 50 50 50
import member_qualifier_dependent_base;
extern "C" int printf(const char *, ...);
struct X : B2 { using A = B2; struct M { using Q = B2; }; };
int main() {
  C<X> c;
  P<X *> p;
  printf("%d %d %d %d %d %d %d %d\n", c.f(), c.g(&c), c.data(), c.id(), c.arrow(c), c.dmi, p.f(), object(c));
}
