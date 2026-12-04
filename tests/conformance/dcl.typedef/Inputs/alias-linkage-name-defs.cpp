// Second TU for ../alias-linkage-name-run.cpp and
// ../alias-linkage-name-pch-run.cpp (WP-4237):
// 1) Defines L::g(), L::s(), and Outer::M::g() directly from the shared header,
//    verifying that the compiler emits external symbols (_ZN1L1gEv, _ZN1L1sEv,
//    _ZN5Outer1M1gEv) rather than internal $_N symbols.
// 2) Provides asm-labeled definitions under the exact Itanium ABI names for
//    take_l2, take_e, take_ef, take_u, and S<false> members so the program
//    links only if callers mangle every alias-named tag identically to clang.
#include "alias-linkage-name.h"

int L::g() { return x + 1; }
int L::s() { return 42; }
int Outer::M::g() { return y + 2; }

int take_l2_def(L2 v) __asm__("_Z7take_l21L");
int take_l2_def(L2 v) { return v.x + 10; }

int take_e_def(int e) __asm__("_Z6take_e1E");
int take_e_def(int e) { return e * 10; }

int take_ef_def(int e) __asm__("_Z7take_ef2EF");
int take_ef_def(int e) { return e * 100; }

int take_u_def(U u) __asm__("_Z6take_u1U");
int take_u_def(U u) { return u.i + 5; }

int sf_def(int d) __asm__("_ZN1SILb0EE1fENS0_9DirectionE");
int sf_def(int d) { return d * 7; }

int sg_def(int *r, int *u) __asm__("_ZN1SILb0EE1gEPNS0_3RecEPNS0_2UnE");
int sg_def(int *r, int *u) { return *r + *u; }

int sh_def(int e, int *w) __asm__("_ZN1SILb0EE2InILi3EE1hENS2_2IEEPNS2_2IRE");
int sh_def(int e, int *w) { return e * 10 + *w; }
