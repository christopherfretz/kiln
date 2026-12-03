// [dcl.constexpr]/1, [dcl.inline], [temp.expl.spec] (CWG 727, WP-4159):
// Two-TU link and runtime test for explicit specializations of `constexpr`
// static member variable templates inside a class-scope explicit specialization
// (`O<char>::I<int>::vt<long>`, `O<char>::I<int>::Nn::nvt<long>`): must emit
// COMDAT definitions (`weak_odr` / `linkonce_odr`) so two TUs link cleanly with
// one object address and an unused `weak_odr` definition in TU1 satisfies a
// declaration-only reference from TU2.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 emit available_externally (undefined symbol) for out-of-line constexpr static member variable-template explicit specializations
//@ unit: Inputs/class-scope-member-vt-spec-tu2.cpp
//@ stdout: 1 1 1 1
//@ stdout: 91 92 93 94 95
#include "Inputs/class_scope_member_vt_spec.h"

extern "C" int printf(const char *, ...);

// Defined here without odr-using it in TU1; TU2 declares and odr-uses it.
template <> constexpr int O<char>::I<int>::vt_decl_only<long> = 93;

int main() {
  VtAddrs b = vt_from_tu2();
  printf("%d %d %d %d\n",
         b.vt == &O<char>::I<int>::vt<long>,
         b.ivt == &O<char>::I<int>::ivt<long>,
         b.cwg_vt == &O<char>::I<int>::cwg_vt<long>,
         b.nvt == &O<char>::I<int>::Nn::nvt<long>);
  printf("%d %d %d %d %d\n",
         *b.vt, *b.ivt, *b.vt_decl_only, *b.cwg_vt, *b.nvt);
  return 0;
}
