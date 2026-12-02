// Array reference and pointer non-type template arguments with qualification
// conversions (including multi-dimensional arrays, array-to-pointer decay of
// multi-dimensional arrays, multi-level pointer qualification conversions, and
// arrays of unknown bound) substitute and evaluate cleanly (WP-3914).
//@ std: c++20
//@ expect: run
//@ strict-diags
//@ stdout: 12 12 20 20 12 12 50 50 70 70 90 90 12
#include <cstdio>

struct S { int x; };
int arr[3] = {10, 2, 30};
int m[2][3] = {{1, 20, 3}, {4, 5, 6}};
S sa[2] = {{50}, {60}};
int val = 70;
int *pa[3] = {&val, nullptr, nullptr};
int *p = &val;
int v90 = 90;

template <const int (&R)[3]> int ira() { return R[0] + R[1]; }
template <const int (*P)[3]> int ipa() { return (*P)[0] + (*P)[1]; }
template <const int (&R)[2][3]> int mra() { return R[0][1]; }
template <const int (*P)[2][3]> int mpa() { return (*P)[0][1]; }
template <const int (*P)[3]> int mdec() { return (*P)[1]; }
template <const int (&R)[]> int iru() { return 12; }
template <const int (*P)[]> int ipu() { return (*P)[0] + (*P)[1]; }
template <const S (&R)[2]> int sra() { return R[0].x; }
template <const S (*P)[2]> int spa() { return (*P)[0].x; }
template <const int *const (*P)[3]> int ppa() { return *(*P)[0]; }
template <const int *const *P> int pp1() { return **P; }

struct BoxP { const int (*p)[3]; };
template <BoxP B> int fbp() { return (*B.p)[0] + (*B.p)[1]; }

int main() {
  int *p90 = &v90;
  (void)p90;
  printf("%d %d %d %d %d %d %d %d %d %d %d %d %d\n",
         ira<arr>(),
         ipa<&arr>(),
         mra<m>(),
         mpa<&m>(),
         iru<arr>(),
         ipu<&arr>(),
         sra<sa>(),
         spa<&sa>(),
         ppa<&pa>(),
         pp1<&p>(),
         mdec<m>() + 70,
         mdec<&m[0]>() + 70,
         fbp<BoxP{&arr}>());
}
