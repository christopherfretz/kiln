// [temp.param]/10, [expr.prim.lambda.closure]/2, [temp.deduct.funcaddr],
// Itanium ABI §5.1.8 (WP-4899): taking the address of a function template with
// a default template argument lambda emits the same mangled symbol across
// translation units (pointer equality for linkonce_odr specializations in
// namespaces and classes, and direct link against clang's exact mangled name).
//@ std: c++20
//@ expect: run
//@ unit: Inputs/lambda-default-arg-address-tu2.cpp
//@ stdout: 1 1 1 1 1 7 15 23 107
#include "Inputs/lambda-default-arg-address.h"
extern "C" int printf(const char *, ...);

namespace Ext {
template <class T, class U = decltype([] {})> int f(T);
}

int (*tu2_b_direct())(int, long);
int (*tu2_b_retarget())(int, long);
int (*tu2_n_exp())(int);
int (*tu2_n_ded())(int);
int (*tu2_c_mem())(int);

int main() {
  constexpr int (*p_b_direct)(int, long) = &B::h<int, long>;
  int (*p_b_retarget)(int, long) = []() {
    using namespace A;
    using namespace B;
    constexpr int (*p)(int, long) = &h<int>;
    return p;
  }();
  int (*p_n_exp)(int) = &N::g<int>;
  int (*p_n_ded)(int) = &N::g;
  int (*p_c_mem)(int) = &C::m<int>;
  int (*p_ext)(int) = &Ext::f<int>;

  int eq1 = (p_b_direct == tu2_b_direct()) ? 1 : 0;
  int eq2 = (p_b_retarget == tu2_b_retarget()) ? 1 : 0;
  int eq3 = (p_n_exp == tu2_n_exp()) ? 1 : 0;
  int eq4 = (p_n_ded == tu2_n_ded()) ? 1 : 0;
  int eq5 = (p_c_mem == tu2_c_mem()) ? 1 : 0;
  int v1 = p_b_direct(3, 4L);
  int v2 = p_n_exp(5);
  int v3 = p_c_mem(3);
  int v4 = p_ext(7);
  printf("%d %d %d %d %d %d %d %d %d\n", eq1, eq2, eq3, eq4, eq5, v1, v2, v3, v4);
  return (eq1 && eq2 && eq3 && eq4 && eq5 && v1 == 7 && v2 == 15 && v3 == 23 && v4 == 107)
             ? 0
             : 1;
}
