#include "core.h"
extern template struct O<unsigned>;
int u3() {
  int r = 0;
  O<long>::I<int> a; r += a.k() + a.ki() + a.si + a.sc + a.vf() + a.tm<int>();
  O<long>::I<int>::J<double> j; r += j.nk() + j.jv();
  O<long> ol; r += ol.mt<int>() + ol.mt<long>() + Q<long>::v<int> + *&Q<long>::iv<int> + *&Q<long>::niv<int>;
  O<unsigned>::I<int> u; r += u.k() + u.vf(); O<unsigned> ou; r += ou.mt<int>();
  O<char>::I<short> c; r += c.k() + c.vf() + c.ool(); O<char> oc; r += oc.mt<char>() + oc.mt<int>();
  return r;
}
int O<char>::I<short>::ool() { return 52; }
template <> template <> int O<char>::mt<char>() { return 60; }
