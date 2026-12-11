#include "inline_static_member_explicit_inst.h"

static int g_calls = 0;

int next_init_value() {
  ++g_calls;
  return 100 + g_calls;
}

int init_call_count() { return g_calls; }

template int Members<long>::i;
template int Members<long>::d;
template const int Members<long>::k;
template constexpr int Members<long>::k2;
template const int Members<long>::ic;
template int Members<long>::zero;
template int Members<long>::aligned;
template Pair Members<long>::agg;
template const Pair Members<long>::cagg;
template int Members<long>::ci;
template int Members<long>::tl;

template int Outer<long>::Inner::i;
template const int Outer<long>::Inner::k;

template struct Whole<long>;

DefAddrs def_addrs() {
  return {
      &Members<long>::i,
      &Members<long>::d,
      &Members<long>::k,
      &Members<long>::k2,
      &Members<long>::ic,
      &Members<long>::zero,
      &Members<long>::aligned,
      &Members<long>::agg,
      &Members<long>::cagg,
      &Members<long>::ci,
      &Members<long>::tl,
      &Outer<long>::Inner::i,
      &Outer<long>::Inner::k,
      &Whole<long>::i,
      &Whole<long>::d,
      &Whole<long>::k,
  };
}
