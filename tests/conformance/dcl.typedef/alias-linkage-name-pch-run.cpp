// [dcl.typedef]/9 (WP-4237): PCH round-trip preserves `typedef_for_anon` on
// alias-named unnamed classes, unions, and enumerations at namespace, class,
// and class-template scope so out-of-line definitions and calls carry the
// exact Itanium ABI names.
//@ expect: run
//@ std: c++20
//@ pch: Inputs/alias-linkage-name.h
//@ stdout: 42 42 51 20 300 12 12 14 9 54
extern "C" int printf(const char *, ...);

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

int main() {
  L l{41};
  Outer::M m{10};
  U u;
  u.i = 7;
  S<false>::Rec rec{4};
  S<false>::Un un;
  un.i = 5;
  S<false>::In<3>::IR ir{4};
  printf("%d %d %d %d %d %d %d %d %d %d\n", l.g(), L::s(), take_l2(l),
         take_e(E::k_B), take_ef(EF::k_F), take_u(u), m.g(),
         S<false>::f(S<false>::k_Backward), S<false>::g(&rec, &un),
         S<false>::In<3>::h(S<false>::In<3>::i_A, &ir));
}
