// Unit b of emission-w5-implicit-then-extern-run.cpp: under the explicit
// instantiation declaration it only references `TM<int>::h`.
#include "emission_w5.h"
extern template struct TM<int>;
int b() {
  TM<int> t{2};
  return t.h();
}
