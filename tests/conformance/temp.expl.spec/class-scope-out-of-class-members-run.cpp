// [temp.expl.spec]/5 (CWG 727, WP-4056):
// Out-of-class member function and static data member definitions of an
// instantiated class-scope explicit specialization (`O<char>::I<int>::nf()`,
// `O<char>::I<int>::sd`, and zero-initialized `O<char>::I<int>::sd0`) are
// ordinary external definitions emitted even when unused in their defining TU.
//@ expect: run
//@ unit: Inputs/class-scope-out-of-class-members-def.cpp
//@ stdout: 3 4 0
#include "Inputs/class_scope_out_of_class_members.h"

extern "C" int printf(const char *, ...);

int main() {
  O<char>::I<int> a;
  printf("%d %d %d\n", a.nf(), a.sd, a.sd0);
  return (a.nf() == 3 && a.sd == 4 && a.sd0 == 0) ? 0 : 1;
}
