// [dcl.constexpr]/1, [dcl.inline], [temp.expl.spec]: a `constexpr` static data
// member variable-template explicit specialization (`template<> template<>
// constexpr int O<char>::v<long> = 32;`) is implicitly `inline` from C++17 and
// must be emitted in a COMDAT section so two translation units including the
// specialization link without multiple-definition errors and observe the same
// object address, while a definition unused in TU1 still satisfies a
// declaration-only reference from TU2 (WP-4071).
//@ expect: run
//@ std: c++20
//@ oracle: gcc
//@ skip(clang): clang 19 and 22 emit available_externally (undefined symbol) for out-of-line constexpr static member variable-template explicit specializations
//@ unit: Inputs/constexpr-member-var-template-spec-tu2.cpp
//@ stdout: 1 1 1 1 1 1 1 1 1 1 1
//@ stdout: 32 52 63 41 47 74 85 96 107 118 129 140
#include "Inputs/constexpr-member-var-template-spec-two-tu.h"

extern "C" int printf(const char *, ...);

// Defined here without odr-using it in TU1; TU2 declares and odr-uses it.
template <> template <> constexpr int O<char>::v_decl_only<long> = 140;

int main() {
  Addrs b = from_tu2();
  printf("%d %d %d %d %d %d %d %d %d %d %d\n",
         b.o_v == &O<char>::v<long>,
         b.o_iv == &O<char>::iv<long>,
         b.o_m == &O<char>::m<long>,
         b.s_v == &S::v<long>,
         b.spec_o_v == &SpecO<char>::v<long>,
         b.g_ic_p == &g_ic<int>,
         b.g_i_p == &g_i<int>,
         b.m_s == &M<char>::s,
         b.m_is == &M<char>::is,
         b.cspec_s == &CSpec<char>::s,
         b.cspec_redecl_s == &CSpecRedecl<char>::s);
  printf("%d %d %d %d %d %d %d %d %d %d %d %d\n",
         *b.o_v, *b.o_iv, *b.o_m, *b.s_v, *b.spec_o_v, *b.g_ic_p,
         *b.g_i_p, *b.m_s, *b.m_is, *b.cspec_s, *b.cspec_redecl_s,
         *b.o_v_decl_only);
}
