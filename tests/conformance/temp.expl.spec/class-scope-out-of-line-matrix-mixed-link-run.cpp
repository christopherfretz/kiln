// [temp.expl.spec]/5, Itanium C++ ABI 5.2.3 (WP-4138):
// Mixed-link execution test (clang-compiled defining TU linked with kiln-compiled
// user TU) covering out-of-line members, defaulted specials, member enums,
// nested `N`/`N::Deep`, out-of-line `OutN`, strong key-function vtables for
// `O<char>::I<int>` and `OutN`, `linkonce_odr` vtable for in-class `N`, and
// friend function calls.
//@ expect: run
//@ std: c++20
//@ clang-unit: Inputs/class-scope-out-of-line-matrix-def.cpp
//@ stdout: 105 41 1 1 1
#include "Inputs/class_scope_out_of_line_matrix.h"

extern "C" int printf(const char *, ...);

struct DerivedI : O<char>::I<int> {
  int kf() override { return 100; }
};
struct DerivedN : O<char>::I<int>::N {
  int nv() override { return 101; }
};
struct DerivedOutN : O<char>::I<int>::OutN {
  int ov() override { return 102; }
};

int main() {
  O<char>::I<int> a;
  a.val = 1;
  O<char>::I<int>::N n;
  O<char>::I<int>::N::Deep deep;
  O<char>::I<int>::OutN outn;

  O<char>::I<int> *pa = &a;
  O<char>::I<int>::N *pn = &n;
  O<char>::I<int>::OutN *po = &outn;

  int total = O<char>::I<int>::sdm + O<char>::I<int>::sdm0 + a.f() + a.inl() + a.expl_inl() +
              static_cast<int>(a) + pa->kf() + O<char>::I<int>::N::n + n.g() + pn->nv() +
              O<char>::I<int>::N::Deep::d + deep.h() + O<char>::I<int>::OutN::on + outn.og() +
              po->ov() + fr(a);

  DerivedI di;
  DerivedN dn;
  DerivedOutN dout;
  O<char>::I<int> *bdi = &di;
  O<char>::I<int>::N *bdn = &dn;
  O<char>::I<int>::OutN *bdout = &dout;
  int rtti_i = dynamic_cast<DerivedI *>(bdi) == &di && dynamic_cast<DerivedI *>(pa) == nullptr;
  int rtti_n = dynamic_cast<DerivedN *>(bdn) == &dn && dynamic_cast<DerivedN *>(pn) == nullptr;
  int rtti_o =
      dynamic_cast<DerivedOutN *>(bdout) == &dout && dynamic_cast<DerivedOutN *>(po) == nullptr;

  int def_sum = from_def_tu();
  printf("%d %d %d %d %d\n", total, def_sum, rtti_i, rtti_n, rtti_o);
  return (total == 105 && def_sum == 41 && rtti_i == 1 && rtti_n == 1 && rtti_o == 1) ? 0 : 1;
}
