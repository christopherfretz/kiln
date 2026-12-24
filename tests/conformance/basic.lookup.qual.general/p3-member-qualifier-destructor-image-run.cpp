// p3-member-qualifier-destructor-pch-run.cpp through a module's declaration image
// (`-fkiln-bmi-image`).
//@ module: member_qualifier_destructor=Inputs/member_qualifier_destructor.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ std: c++20
//@ expect: run
//@ stdout: 2 2 2
import member_qualifier_destructor;
extern "C" int printf(const char *, ...);
struct X : B1, B2, HN {};
union U { X x; char c; U() : x() {} ~U() {} };
int main() {
  int d = 0;
  U u;
  u.x.p = u.x.q = &d;
  destroy(&u.x);
  int first = d;
  d = 0;
  U v;
  v.x.p = v.x.q = &d;
  destroy_local<X>(&v.x);
  printf("%d %d %d\n", first, d, call<X>(&u.x));
}
