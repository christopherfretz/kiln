#include "extern_template_constexpr_tls.h"

int dyn_calls = 0;
int dtor_calls = 0;
int next_val() { return 10 + dyn_calls++; }

template struct A<int>;
template constexpr int vce<int>;
template thread_local int vt_dyn<int>;

DefAddrs def_addrs() {
  return {&A<int>::v, &A<int>::t_const, &A<int>::t_dyn, &vce<int>, &vt_dyn<int>};
}
