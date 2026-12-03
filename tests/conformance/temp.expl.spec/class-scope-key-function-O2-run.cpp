// [temp.expl.spec]/5, Itanium C++ ABI 5.2.3 (CWG 727, WP-4056):
// An instantiated class-scope explicit specialization (`O<char>::I<int>`) keeps
// its key function (`virtual int kf();`): the defining TU emits `kf`, the
// vtable, and RTTI strongly (even at -O2), while another TU references the
// external vtable and links cleanly.
//@ expect: run
//@ args: -O2
//@ unit: Inputs/class-scope-key-function-def.cpp
//@ stdout: 6 1
#include "Inputs/class_scope_key_function.h"

extern "C" int printf(const char *, ...);

struct Derived : O<char>::I<int> {
  int kf() override { return 10; }
};

int main() {
  O<char>::I<int> a;
  O<char>::I<int> *p = &a;
  Derived d;
  O<char>::I<int> *bp = &d;
  int rtti_ok = dynamic_cast<Derived *>(bp) == &d && dynamic_cast<Derived *>(p) == nullptr;
  int sum = p->kf() + p->inl() + use_in_def_tu();
  printf("%d %d\n", sum, rtti_ok);
  return (sum == 6 && rtti_ok == 1) ? 0 : 1;
}
