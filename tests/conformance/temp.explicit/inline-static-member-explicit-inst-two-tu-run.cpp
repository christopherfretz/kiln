// [temp.explicit]/3,10,12,14, [class.static.data]/3,4 (WP-4896): two-TU link
// and runtime test pairing `extern template` declarations for `static inline`
// and `static constexpr` static data members (constant init, dynamic init,
// zero init, `alignas`, aggregate, `constinit`, `thread_local`, nested class,
// and whole-class explicit instantiation) with explicit instantiation
// definitions in a second TU.
//@ expect: run
//@ std: c++20
//@ unit: Inputs/inline-static-member-explicit-inst-def.cpp

#include "Inputs/inline_static_member_explicit_inst.h"

extern template int Members<long>::i;
extern template int Members<long>::d;
extern template const int Members<long>::k;
extern template const int Members<long>::k2;
extern template const int Members<long>::ic;
extern template int Members<long>::zero;
extern template int Members<long>::aligned;
extern template Pair Members<long>::agg;
extern template const Pair Members<long>::cagg;
extern template int Members<long>::ci;
extern template int Members<long>::tl;

extern template int Outer<long>::Inner::i;
extern template const int Outer<long>::Inner::k;

extern template struct Whole<long>;

int main() {
  DefAddrs a = def_addrs();

  if (Members<long>::i != 4 || a.i != &Members<long>::i)
    return 1;
  if (Members<long>::d < 101 || Members<long>::d > 102 || a.d != &Members<long>::d)
    return 2;
  if (Members<long>::k != 7 || *&Members<long>::k != 7 || a.k != &Members<long>::k)
    return 3;
  if (Members<long>::k2 != 8 || *&Members<long>::k2 != 8 || a.k2 != &Members<long>::k2)
    return 4;
  if (Members<long>::ic != 11 || a.ic != &Members<long>::ic)
    return 5;
  if (Members<long>::zero != 0 || a.zero != &Members<long>::zero)
    return 6;
  if (Members<long>::aligned != 5 || a.aligned != &Members<long>::aligned)
    return 7;
  if ((reinterpret_cast<unsigned long>(&Members<long>::aligned) & 31UL) != 0)
    return 8;
  if (Members<long>::agg.a != 1 || Members<long>::agg.b != 2.5 || a.agg != &Members<long>::agg)
    return 9;
  if (Members<long>::cagg.a != 3 || Members<long>::cagg.b != 4.5 || a.cagg != &Members<long>::cagg)
    return 10;
  if (Members<long>::ci != 12 || a.ci != &Members<long>::ci)
    return 11;
  if (Members<long>::tl != 6 || a.tl != &Members<long>::tl)
    return 12;
  if (Outer<long>::Inner::i != 14 || a.inner_i != &Outer<long>::Inner::i)
    return 13;
  if (Outer<long>::Inner::k != 17 || a.inner_k != &Outer<long>::Inner::k)
    return 14;
  if (Whole<long>::i != 24 || a.whole_i != &Whole<long>::i)
    return 15;
  if (Whole<long>::d < 101 || Whole<long>::d > 102 || a.whole_d != &Whole<long>::d)
    return 16;
  if (Whole<long>::d == Members<long>::d || init_call_count() != 2)
    return 17;
  if (Whole<long>::k != 27 || *&Whole<long>::k != 27 || a.whole_k != &Whole<long>::k)
    return 18;

  return 0;
}
