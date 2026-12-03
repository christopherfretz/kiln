// [temp.expl.spec]/14, [dcl.constexpr]/1 (CWG 727, WP-4159):
// Two-TU link and runtime test for out-of-line static data member explicit
// specializations of a nested member class inside a class-scope explicit
// specialization (`O<char>::I<int>::Nn::*`): declaration-only `const`
// declarations link without duplicate strong definitions, while `constexpr` and
// `inline constexpr` definitions deduplicate across TUs via COMDAT.
//@ expect: run
//@ std: c++20
//@ unit: Inputs/class-scope-nested-static-member-tu2.cpp
//@ stdout: 1 1 1 1
//@ stdout: 71 74 72 73 75 8
#include "Inputs/class_scope_nested_static_member.h"

extern "C" int printf(const char *, ...);

// Defined in TU1 only; declared in both TUs via the shared header.
const int O<char>::I<int>::Nn::x_decl = 71;
const int O<char>::I<int>::Nn::z_no_inclass = 74;
// Defined here without odr-using it in TU1; TU2 declares and odr-uses it.
constexpr int O<char>::I<int>::Nn::cx_tu1_only = 75;

int main() {
  NnAddrs b = from_tu2();
  printf("%d %d %d %d\n",
         b.x_decl == &O<char>::I<int>::Nn::x_decl,
         b.z_no_inclass == &O<char>::I<int>::Nn::z_no_inclass,
         b.cx_def == &O<char>::I<int>::Nn::cx_def,
         b.icx_def == &O<char>::I<int>::Nn::icx_def);
  printf("%d %d %d %d %d %d\n",
         *b.x_decl, *b.z_no_inclass, *b.cx_def, *b.icx_def, *b.cx_tu1_only, b.y_val);
  return 0;
}
