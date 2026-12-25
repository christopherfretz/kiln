// p3-member-qualifier-array-object-pch-run.cpp through a module's declaration image
// (`-fkiln-bmi-image`).
//@ module: member_qualifier_array_object=Inputs/member_qualifier_array_object.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ std: c++20
//@ expect: run
//@ stdout: 1 2 4 5 6
import member_qualifier_array_object;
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
