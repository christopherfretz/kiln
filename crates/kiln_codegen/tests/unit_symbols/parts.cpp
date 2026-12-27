// Parts of objects, and parameters declared `auto`, of class templates.
struct A { int a; int b; };
struct D : A { int c; };
int arr[3];
A ga;
D gd;
int gx;
extern const char hello[];
const char hello[] = "hi";
extern const char h2[3];
const char h2[3] = "ab";
extern int undef[];
int fi(int) { return 1; }
struct M { int m; int f() { return 1; } };
template <int* P> int p() { return 1; }
template <int& P> int r() { return 1; }
template <const int* P> int cp() { return 1; }
template <const char* P> int cc() { return 1; }
template <auto P> struct AP { int g() { return 1; } };
template <class T, T P> struct TP { int g() { return 1; } };
template <class T, T* P> struct TQ { int g() { return 1; } };
template <auto... P> struct APP { int g() { return 1; } };
template <const int& P> struct CR { int g() { return 1; } };
template <const int* P> struct CP { int g() { return 1; } };
template <decltype(auto) P> struct DA { int g() { return 1; } };
template <int* P> struct IP { int g() { return 1; } };
template <void (*F)()> struct FV { int g() { return 1; } };
void nx() noexcept {}
int use() {
    return p<&ga.a>() + p<&ga.b>() + r<ga.a>() + r<arr[0]>() + p<&arr[0]>() + cp<arr>() +
        cc<hello>() + cc<h2>() + p<undef>() + p<&gd.b>() + AP<&gx>().g() + AP<fi>().g() +
        AP<&fi>().g() + AP<&M::m>().g() + AP<&M::f>().g() + AP<nullptr>().g() +
        AP<(int*)nullptr>().g() + AP<&arr[1]>().g() + AP<arr>().g() + AP<(const int*)&gx>().g() +
        TP<int*, &gx>().g() + TP<const int*, &gx>().g() + TP<int M::*, &M::m>().g() + TP<int M::*,
        nullptr>().g() + TQ<int, &gx>().g() + TQ<const int, &gx>().g() + APP<&gx, 1, 'c',
        &fi>().g() + CR<gx>().g() + CP<&gx>().g() + DA<(gx)>().g() + DA<&gx>().g() +
        IP<&ga.a>().g() + IP<nullptr>().g() + FV<nx>().g() + CP<nullptr>().g() + AP<'c'>().g() +
        AP<1.5>().g();
}
// idle _ZN1A{C1,C2,C5,D1,D2,D5}Ev _ZN1D{C1,C2,C5,D1,D2,D5}Ev _ZN1M1fEv _ZN2APILPi0EE{C1,C2,C5}Ev
// idle _ZN2APILc99EE{C1,C2,C5}Ev _ZN2APILd3ff8000000000000EE{C1,C2,C5}Ev
// idle _ZN2APIXadL_Z2fiiEEE{C1,C2,C5}Ev _ZN2APIXadL_Z2gxEEE{C1,C2,C5}Ev
// idle _ZN2APIXadL_ZN1M1fEvEEE{C1,C2,C5}Ev _ZN2APIXadL_ZN1M1mEEEE{C1,C2,C5}Ev
// idle _ZN2CPILPKi0EE{C1,C2,C5}Ev _ZN2DAIL_Z2gxEE{C1,C2,C5}Ev _ZN2DAIXadL_Z2gxEEE{C1,C2,C5}Ev
// idle _ZN2IPILPi0EE{C1,C2,C5}Ev _ZN2TPIM1MiLS1_0EE{C1,C2,C5}Ev
// idle _ZN2TPIM1MiXadL_ZNS0_1mEEEE{C1,C2,C5}Ev _ZN2TPIPiXadL_Z2gxEEE{C1,C2,C5}Ev
// idle _ZN2TQIiXadL_Z2gxEEE{C1,C2,C5}Ev _ZN3APPIJXadL_Z2gxEELi1ELc99EXadL_Z2fiiEEEE{C1,C2,C5}Ev
// idle undef
// left _Z1pIXadL_Z5undefEEEiv
// left _Z1pIXaddtL_Z2gaE1aEEiv
// left _Z1pIXaddtL_Z2gaE1bEEiv
// left _Z1pIXaddtL_Z2gdE1bEEiv
// left _Z1pIXadixL_Z3arrELl0EEEiv
// left _Z1rIXdtL_Z2gaE1aEEiv
// left _Z1rIXixL_Z3arrELl0EEEiv
// left _Z2ccIXadL_Z2h2EEEiv
// left _Z2ccIXadL_Z5helloEEEiv
// left _Z2cpIXadL_Z3arrEEEiv
// left _ZN2APILDnEE1gEv
// left _ZN2APIXadL_Z3arrEEE1gEv
// left _ZN2APIXadixL_Z3arrELl1EEE1gEv
// left _ZN2CPIXadL_Z2gxEEE1gEv
// left _ZN2CRIL_Z2gxEE1gEv
// left _ZN2FVIXadL_Z2nxvEEE1gEv
// left _ZN2IPIXaddtL_Z2gaE1aEE1gEv
// left _ZN2TPIPKiXadL_Z2gxEEE1gEv
// left _ZN2TQIKiXadL_Z2gxEEE1gEv
