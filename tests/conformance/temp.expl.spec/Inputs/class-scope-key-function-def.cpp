#include "class_scope_key_function.h"

int O<char>::I<int>::kf() { return 1; }

int use_in_def_tu() {
  O<char>::I<int> a;
  O<char>::I<int> *p = &a;
  return p->kf() + p->inl();
}
