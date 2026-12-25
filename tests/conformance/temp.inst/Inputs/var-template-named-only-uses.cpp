#include "var-template-named-only.h"
static int wrong(int line, const P &p, int id) { return p.id == id ? 0 : line; }
int used() {
  if (int l = wrong(1, plain<1>, 1)) return l;
  if (int l = wrong(2, constant<1>, 1)) return l;
  if (int l = wrong(3, inl<1>, 1)) return l;
  if (int l = wrong(4, tls<1>, 1)) return l;
  if (int l = wrong(5, itls<1>, 1)) return l;
  if (int l = wrong(6, arr<1>[1], 2)) return l;
  if (int l = wrong(7, agg<1>.p, 1)) return l;
  if (int l = wrong(8, part<short *>, 2)) return l;
  if (kept<1> != 1) return 9;
  if (int l = wrong(10, M::in<1>, 1)) return l;
  if (int l = wrong(11, M::out<1>, 1)) return l;
  if (int l = wrong(12, M::tl<1>, 1)) return l;
  if (int l = wrong(13, S<int>::m, 8)) return l;
  if (int l = wrong(14, S<int>::im, 7)) return l;
  return 0;
}
