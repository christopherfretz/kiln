// Array reference and pointer non-type template arguments with qualification
// conversions (`const`, `volatile`, `const volatile`, multi-dimensional
// arrays, struct arrays, multi-level pointer conversions, unknown-bound
// arrays) mangle as whole-object `cv` conversions rather than `so` subobjects,
// while element-0 / member-array subobjects keep `so` and no-conversion
// controls emit no `cv` (WP-3914).
struct S { int x; };
struct H { int a[3]; };
struct Hp { int *p[3]; };

int arr[3];
const int carr[3] = {};
int m[2][3];
const int cm[2][3] = {};
S sa[2];
const S csa[2] = {};
int *pa[3];
int *p;
H h;
Hp hp;

struct BoxP { const int (*p)[3]; };
struct BoxR { const int (&r)[3]; };

template <const int (&R)[3]> int ira() { return 0; }
template <volatile int (&R)[3]> int irv() { return 0; }
template <const volatile int (&R)[3]> int ircv() { return 0; }
template <int (&R)[3]> int irm() { return 0; }

template <const int (*P)[3]> int ipa() { return 0; }
template <volatile int (*P)[3]> int ipv() { return 0; }
template <const volatile int (*P)[3]> int ipcv() { return 0; }
template <int (*P)[3]> int ipm() { return 0; }

template <const int (&R)[]> int iru() { return 0; }
template <int (&R)[]> int irum() { return 0; }
template <const int (*P)[]> int ipu() { return 0; }
template <int (*P)[]> int ipum() { return 0; }

template <const int *P> int ipe() { return 0; }
template <int *P> int ipem() { return 0; }

template <const int (&R)[2][3]> int mra() { return 0; }
template <volatile int (&R)[2][3]> int mrv() { return 0; }
template <const volatile int (&R)[2][3]> int mrcv() { return 0; }
template <int (&R)[2][3]> int mrm() { return 0; }
template <const int (*P)[2][3]> int mpa() { return 0; }
template <volatile int (*P)[2][3]> int mpv() { return 0; }
template <const volatile int (*P)[2][3]> int mpcv() { return 0; }
template <int (*P)[2][3]> int mpm() { return 0; }

template <const S (&R)[2]> int sra() { return 0; }
template <const S (*P)[2]> int spa() { return 0; }
template <S (&R)[2]> int srm() { return 0; }
template <S (*P)[2]> int spm() { return 0; }

template <const int *const (*P)[3]> int ppa() { return 0; }
template <const int *const *P> int pp1() { return 0; }

template <BoxP B> int fbp() { return (*B.p)[0]; }
template <BoxR B> int fbr() { return B.r[0]; }

int run() {
  return ira<arr>() + ira<carr>() + irv<arr>() + ircv<arr>() + irm<arr>()
       + ipa<&arr>() + ipa<&carr>() + ipv<&arr>() + ipcv<&arr>() + ipm<&arr>()
       + iru<arr>() + iru<carr>() + irum<arr>()
       + ipu<&arr>() + ipu<&carr>() + ipum<&arr>()
       + ipe<&arr[0]>() + ipe<arr>() + ipem<&arr[0]>() + ipem<arr>()
       + mra<m>() + mra<cm>() + mrv<m>() + mrcv<m>() + mrm<m>()
       + mpa<&m>() + mpa<&cm>() + mpv<&m>() + mpcv<&m>() + mpm<&m>()
       + ipa<m>() + ipa<&m[0]>()
       + sra<sa>() + sra<csa>() + spa<&sa>() + spa<&csa>() + srm<sa>() + spm<&sa>()
       + ppa<&pa>() + pp1<&p>() + pp1<pa>() + pp1<&pa[0]>()
       + ira<h.a>() + ipa<&h.a>() + ppa<&hp.p>()
       + fbp<BoxP{&arr}>() + fbp<BoxP{&carr}>() + fbr<BoxR{arr}>() + fbr<BoxR{carr}>();
}
