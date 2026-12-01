// IR and mangling differential for array reference/pointer NTTPs with
// qualification and bound-dropping conversions (`cv` whole-object form vs
// `so` subobject form and no-conversion controls; WP-3914).
struct S { int x; };
struct H { int a[3]; };
int arr[3];
const int carr[3] = {};
int m[2][3];
const int cm[2][3] = {};
S sa[2];
const S csa[2] = {};
int *pa[3];
int *p;
H h;

template <const int (&R)[3]> int ira() { return R[0]; }
template <volatile int (&R)[3]> int irv() { return R[0]; }
template <const volatile int (&R)[3]> int ircv() { return R[0]; }
template <int (&R)[3]> int irm() { return R[0]; }
template <const int (*P)[3]> int ipa() { return (*P)[0]; }
template <volatile int (*P)[3]> int ipv() { return (*P)[0]; }
template <const volatile int (*P)[3]> int ipcv() { return (*P)[0]; }
template <int (*P)[3]> int ipm() { return (*P)[0]; }
template <const int (&R)[]> int iru() { return 0; }
template <const int (*P)[]> int ipu() { return (*P)[0]; }
template <const int *P> int ipe() { return *P; }
template <const int (&R)[2][3]> int mra() { return R[0][0]; }
template <const int (*P)[2][3]> int mpa() { return (*P)[0][0]; }
template <const S (&R)[2]> int sra() { return R[0].x; }
template <const S (*P)[2]> int spa() { return (*P)[0].x; }
template <const int *const (*P)[3]> int ppa() { return (*P)[0] != nullptr; }
template <const int *const *P> int pp1() { return *P != nullptr; }

int run() {
  return ira<arr>() + ira<carr>() + irv<arr>() + ircv<arr>() + irm<arr>()
       + ipa<&arr>() + ipa<&carr>() + ipv<&arr>() + ipcv<&arr>() + ipm<&arr>()
       + iru<arr>() + iru<carr>() + ipu<&arr>() + ipu<&carr>()
       + ipe<&arr[0]>() + ipe<arr>()
       + mra<m>() + mra<cm>() + mpa<&m>() + mpa<&cm>() + ipa<m>() + ipa<&m[0]>()
       + sra<sa>() + sra<csa>() + spa<&sa>() + spa<&csa>()
       + ppa<&pa>() + pp1<&p>() + pp1<pa>()
       + ira<h.a>() + ipa<&h.a>();
}
