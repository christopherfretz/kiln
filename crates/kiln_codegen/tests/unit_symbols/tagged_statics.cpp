// Static locals with abi tags, by the linkage of their function.
int sink(int);
struct __attribute__((abi_tag("t"))) T { int v; T() { sink(1); } };
template <class X> struct Bx { X v; };
void f1() {
    static T a1; static Bx<T> a2; static T* a3 = nullptr; sink(a1.v);
    auto l = [] { static T a4; return a4.v; }; l();
    struct L { int g() { static T a5; return a5.v; } }; L().g();
}
inline void f2() {
    static T b1; auto l = [] { static T b4; return b4.v; }; l();
    struct L { int g() { static T b5; return b5.v; } }; L().g();
}
template <class X> void f3(X) { static T c1; }
template <> void f3<char>(char) { static T c2; }
template void f3<long>(long);
template <> inline void f3<short>(short) { static T c3; }
struct C {
    void g();
    void h() { static T d1; }
    static void s();
    template <class X> void t(X) { static T d3; }
};
void C::g() { static T d2; }
void C::s() { static T d4; }
template <class X> struct D { void g(); };
template <class X> void D<X>::g() { static T e1; }
template <> void D<char>::g() { static T e2; }
constexpr int cf(int x) { return x; }
extern "C" void ec() { static T g1; }
__attribute__((weak)) void wk() { static T g2; }
void f4() { static thread_local T h1; sink(h1.v); }
__attribute__((abi_tag("q"))) void f5() { static T i1; }
T f6() { static T j1; return j1; }
inline T* f7(T*) { static Bx<T> k1; return nullptr; }
int use() {
    f1(); f2(); f3(1); f3('c'); f3((short)1); C c; c.g(); c.h(); C::s(); c.t(1); D<int>().g();
    D<char>().g(); ec(); wk(); f4(); f5(); f6(); f7(0); return 0;
}
// idle _Z2cfi _ZN1C{C1,C2,C5,D1,D2,D5}Ev _ZN1DIcE{C1,C2,C5}Ev _ZN1DIiE{C1,C2,C5}Ev
// idle _ZN1TB1t{C1,C2,C5}EOS_ _ZN1TB1t{C1,C2,C5}ERKS_ _ZN1TB1t{D1,D2,D5}Ev
// idle _ZN2BxI1TB1tE{D1,D2,D5}Ev _ZZ2f1vEN1L{C1,C2}Ev _ZZ2f1vENKUlvE_cvPFivEEv
// idle _ZZ2f1vENUlvE_4_FUNEv _ZZ2f1vENUlvE_{D1,D2}Ev _ZZ2f2vEN1L{C1,C2,C5}Ev
// idle _ZZ2f2vENUlvE_{D1,D2,D5}Ev
// left _ZGVZ2ecE2g1
// left _ZGVZ2f1vE2a1
// left _ZGVZ2f1vE2a2
// left _ZGVZ2f3IcEvT_E2c2
// left _ZGVZ2f4vE2h1
// left _ZGVZ2f5B1qvE2i1
// left _ZGVZ2f6B1tvE2j1
// left _ZGVZ2f7P1TB1tE2k1B1t
// left _ZGVZ2wkvE2g2
// left _ZGVZN1C1gEvE2d2
// left _ZGVZN1C1sEvE2d4
// left _ZGVZN1DIcE1gEvE2e2
// left _ZGVZZ2f1vEN1L1gEvE2a5
// left _ZGVZZ2f1vENKUlvE_clEvE2a4
// left _ZZ2ecE2g1
// left _ZZ2f1vE2a1
// left _ZZ2f1vE2a2
// left _ZZ2f1vE2a3
// left _ZZ2f3IcEvT_E2c2
// left _ZZ2f4vE2h1
// left _ZZ2f5B1qvE2i1
// left _ZZ2f6B1tvE2j1
// left _ZZ2f7P1TB1tE2k1B1t
// left _ZZ2wkvE2g2
// left _ZZN1C1gEvE2d2
// left _ZZN1C1sEvE2d4
// left _ZZN1DIcE1gEvE2e2
// left _ZZZ2f1vEN1L1gEvE2a5
// left _ZZZ2f1vENKUlvE_clEvE2a4
