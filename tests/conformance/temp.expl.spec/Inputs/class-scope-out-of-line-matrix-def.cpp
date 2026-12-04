#include "class_scope_out_of_line_matrix.h"

int O<char>::I<int>::sdm = 1;
int O<char>::I<int>::sdm0;
int O<char>::I<int>::f() { return 2; }
O<char>::I<int>::I() = default;
O<char>::I<int>::~I() = default;
O<char>::I<int>::operator int() const { return val + static_cast<int>(E::A); }
int O<char>::I<int>::kf() { return 20; }
int O<char>::I<int>::N::n = 3;
int O<char>::I<int>::N::g() { return 4; }
O<char>::I<int>::N::N() = default;
O<char>::I<int>::N::~N() = default;
int O<char>::I<int>::N::nv() { return 12; }
int O<char>::I<int>::N::Deep::d = 5;
int O<char>::I<int>::N::Deep::h() { return 6; }
int O<char>::I<int>::OutN::on = 7;
int O<char>::I<int>::OutN::og() { return 8; }
int O<char>::I<int>::OutN::ov() { return 9; }

int from_def_tu() {
  O<char>::I<int> a;
  a.val = 1;
  O<char>::I<int>::N n;
  O<char>::I<int>::OutN outn;
  O<char>::I<int> *pa = &a;
  O<char>::I<int>::N *pn = &n;
  O<char>::I<int>::OutN *po = &outn;
  return pa->kf() + pn->nv() + po->ov();
}
