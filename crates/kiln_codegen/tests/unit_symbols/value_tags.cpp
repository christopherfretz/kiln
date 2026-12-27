// Abi tags that only a value argument brings into a name.
#define TAG(x) __attribute__((abi_tag(x)))
struct TAG("t") X { int m; static int s; enum E { e }; int f(); static int sf(); };
int X::s; int X::f() { return 1; } int X::sf() { return 1; }
namespace n { inline namespace TAG("nt") v { int e; int fn() { return 1; } } }
template <class T> TAG("vt") int V = 1;
template <class T> struct Vs { TAG("mt") static int v; }; template <class T> int Vs<T>::v = 1;
TAG("own") int tagged; TAG("fown") int tagged_fn() { return 1; }
template <X* P> struct HP {}; template <int* P> struct HI {}; template <int X::* P> struct HM {};
template <void (X::*P)()> struct HF {}; template <X::E E> struct HE {};
template <int (*P)()> struct HFn {};
template <int& R> struct HR {}; template <X** P> struct HPP {}; template <auto A> struct HA {};
template <class T, T* P> struct HT {}; template <HP<nullptr>* P> struct HN {};
template <class... T> struct Pk {}; template <int*... P> struct HPk {};
template <int* P> using Al = HI<P>; template <class T> using Id = T;
HP<nullptr> r1() { return {}; } HI<&X::s> r2() { return {}; } HM<&X::m> r3() { return {}; }
HF<nullptr> r4() { return {}; }
HE<X::e> r5() { return {}; } HFn<&X::sf> r6() { return {}; } HR<X::s> r7() { return {}; }
HPP<nullptr> r8() { return {}; }
HA<&X::s> r9() { return {}; } HT<X, nullptr> r10() { return {}; } HN<nullptr> r11() { return {}; }
Pk<int, HP<nullptr>> r12() { return {}; } HPk<&X::s, nullptr> r13() { return {}; }
Al<&X::s> r14() { return {}; }
Id<HP<nullptr>>* r15() { return nullptr; } HI<&n::e> r16() { return {}; }
HFn<&n::fn> r17() { return {}; }
HI<&tagged> r18() { return {}; } HFn<&tagged_fn> r19() { return {}; }
HI<&V<int>> r20() { return {}; }
HI<&V<X>> r21() { return {}; } HI<&Vs<int>::v> r22() { return {}; }
HM<nullptr> r23() { return {}; }
int (*r24())(HP<nullptr>) { return nullptr; } HP<nullptr> X::* r25() { return nullptr; }
HP<nullptr> v1; HI<&X::s> v2; HM<&X::m> v3; HE<X::e> v4; HFn<&X::sf> v5; HI<&V<int>> v6;
HI<&n::e> v7; HI<&tagged> v8;
HP<nullptr>* v9; HA<&X::m> v10; HM<nullptr> v11; HPk<&X::s> v12;
namespace n { HP<nullptr> r1() { return {}; } HI<&X::s> v2;
    struct C { HP<nullptr> m() { return {}; } static HP<nullptr> s; }; HP<nullptr> C::s; }
inline int sl() { static HP<nullptr> a; static HI<&X::s> b; static HE<X::e> c;
    return sizeof(a) + sizeof(b) + sizeof(c); }
void p1(HP<nullptr>) {} void p2(HI<&X::s>) {} void p3(HM<&X::m>) {} void p4(HE<X::e>) {}
void p5(HI<&tagged>) {}
template <class T> HP<nullptr> t1(T) { return {}; } template <class T> void t2(T) {}
void use() { n::r1(); n::C().m(); sl(); t1(1); t2(HP<nullptr>()); t2(HI<&X::s>());
    t2(HI<&V<int>>()); Vs<int>::v++; }
// idle _ZN1n1C{C1,C2,C5}Ev
// left _Z2p12HPILP1XB1t0EE
// left _Z2p22HIIXadL_ZN1XB1t1sEEEE
// left _Z2p32HMIXadL_ZN1XB1t1mEEEE
// left _Z2p42HEILN1XB1t1EE0EE
// left _Z2p52HIIXadL_Z6taggedB3ownEEE
// left _Z2r1v
// left _Z2r2v
// left _Z2r3B1tv
// left _Z2r4v
// left _Z2r5v
// left _Z2r6v
// left _Z2r7v
// left _Z2r8v
// left _Z2r9v
// left _Z2t1IiE2HPILP1XB1t0EET_
// left _Z2t2I2HIIXadL_Z1VIiEEEEEvT_
// left _Z2t2I2HIIXadL_ZN1XB1t1sEEEEEvT_
// left _Z2t2I2HPILP1XB1t0EEEvT_
// left _Z2v3B1t
// left _Z3r10B1tv
// left _Z3r11v
// left _Z3r12v
// left _Z3r13v
// left _Z3r14v
// left _Z3r15v
// left _Z3r16v
// left _Z3r17v
// left _Z3r18v
// left _Z3r19v
// left _Z3r20v
// left _Z3r21v
// left _Z3r22v
// left _Z3r23v
// left _Z3r24v
// left _Z3r25B1tv
// left _Z3v10B1t
// left _ZN1n1C1mEv
// left _ZN1n1C1sE
// left _ZN1n2r1Ev
// left _ZN1n2v2E
// left _ZN2VsIiE1vB2mtE
