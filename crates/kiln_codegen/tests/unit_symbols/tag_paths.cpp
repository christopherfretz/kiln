// Abi tags of a type that a name reaches in many ways.
#define TAG(...) __attribute__((abi_tag(__VA_ARGS__)))
struct TAG("t") X { int m; static int s; struct In {}; enum E { e };
    template <class T> struct TI {}; using Al = int; typedef int Td; };
template <class T> struct TAG("tt") TX {}; template <class T> struct U {};
template <template <class> class T> struct TT {}; template <class... T> struct P {};
template <class T> using AX = X; template <class T> using ATX = TX<T>;
template <class T> using AU = U<TX<T>>; using XX = X;
namespace n { inline namespace TAG("nt") v { struct S {}; enum class E { a };
    template <class T> struct TS {}; } } namespace na = n;
AX<int> a1() { return {}; } ATX<int> a2() { return {}; } AU<int> a3() { return {}; }
XX a4() { return {}; } U<X::In> a5() { return {}; } X::TI<int> a6() { return {}; }
X::Al a7() { return 1; }
TT<TX> b1() { return {}; } TT<n::TS> b2() { return {}; } P<int, X, char> b3() { return {}; }
P<U<X>, TX<X>> b4() { return {}; } n::E b5() { return n::E::a; } na::S b6() { return {}; }
n::TS<X> b7() { return {}; }
X* c1() { return 0; } X (&c2())[3] { return *(X(*)[3])0; } X (*c3())(int) { return 0; }
int (*c4())(X) { return 0; } int X::*c5() { return 0; } void (X::*c6())() { return 0; }
const X&& c7(); X** c8() { return 0; }
X v1; X v2[3]; U<X> v3; TX<int>* v4; int (*v5)(X); int X::*v6; const X v7{}; static X v8;
thread_local X v9; n::S v10; X (*v11)(); X::In v12; AX<int> v13;
struct O { operator X() { return {}; } operator TX<int>*() { return 0; }
    X operator+(int) { return {}; } X m() { return {}; } static X sm;
X operator()(X) { return {}; } template <class T> X tm(T) { return {}; }
template <class T> T t2(X) { return T(); } };
X O::sm; TX<int> operator""_q(unsigned long long) { return {}; } X operator-(O, O) { return {}; }
inline X f1() { static X l; static int i;
    struct L { X m() { return {}; } int k() { static X l2; static int i2; return 1; } }; L().k();
L().m(); return l; }
inline int f2(X) { static X l; static U<X> u; static int i; return i; }
TAG("own") inline X f3() { static X l; static int i; return l; }
TAG("t") inline X f4() { return {}; }
template <class T> T g1(T) { static T l; return l; } template <class T> X g2(T) { return {}; }
template <class T> auto g3(T) { return X(); } template <class T> U<T> g4(T) { return {}; }
template <class T, class R = X> R g5(T) { return R(); }
struct TAG("a") Tw { struct TAG("b") Iw { int m() { return 1; } X n() { return {}; } static Tw s;
    }; }; Tw Tw::Iw::s;
struct TAG("z", "a", "m") Multi { int f() { return 1; } }; Multi m1() { return {}; } Multi m2;
auto d1() { return X(); } auto d2() -> X { return {}; } decltype(auto) d3() { return X(); }
auto d4() { return U<X>(); }
void use() { O o; (X)o; (TX<int>*)o; o + 1; o.m(); o(X()); o.tm(1); o.t2<int>(X()); o.t2<X>(X());
    f1(); f2(X()); f3(); f4(); g1(X()); g1(1); g2(1); g3(1); g4(X()); g5(1); Tw::Iw().m();
Tw::Iw().n(); Multi().f(); g1(m2); }
// idle _Z2c7B1tv _ZN1O{C1,C2,C5,D1,D2,D5}Ev _ZN1UI1XB1tE{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN1XB1t{C1,C2,C5}EOS_ _ZN1XB1t{C1,C2,C5}ERKS_ _ZN1XB1t{C1,C2,C5,D1,D2,D5}Ev _ZN1XB1t1sE
// idle _ZN1XB1t2In{C1,C2,C5,D1,D2,D5}Ev _ZN1n1v1S{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN2TwB1a{C1,C2,C5,D1,D2,D5}Ev _ZN2TwB1a2IwB1b{C1,C2,C5}Ev
// idle _ZN5MultiB1aB1mB1z{C1,C2,C5}EOS_ _ZN5MultiB1aB1mB1z{C1,C2,C5}ERKS_
// idle _ZN5MultiB1aB1mB1z{C1,C2,C5,D1,D2,D5}Ev _ZZ2f1B1tvE1i _ZZ2f1B1tvEN1L{C1,C2,C5}Ev
// idle _ZZ2f3B3ownB1tvE1i _ZZZ2f1B1tvEN1L1kEvE2i2
// left _Z2b1v
// left _Z2b2v
// left _Z2g3IiEDaT_
// left _ZL2v7
// left _ZL2v8
// left _ZZ2f1B1tvE1l
// left _ZZ2f1B1tvEN1L1mEv
// left _ZZ2f3B3ownB1tvE1l
// left _ZZ2g1I1XB1tET_S1_E1lB1t
