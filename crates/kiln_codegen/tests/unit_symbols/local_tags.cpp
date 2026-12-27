// Abi tags in and around local entities.
int sink(int);
struct __attribute__((abi_tag("t"))) T { int v; T() { sink(1); } };
struct __attribute__((abi_tag("u"))) U { int v; };
template <class X> int take(X) { return 1; }
inline T a(int) {
    struct L { T g() { return T(); } U h() { return {}; } int i(T*) { return 1; } } l; l.h();
    l.i(0); take(l); auto f = [](int) { return T(); }; auto k = [](T) { return 1; }; f(1); k(T());
    take(f); take(k); return l.g();
}
inline int b(T*) {
    struct L { T g() { return T(); } U h() { return {}; } } l; l.g(); l.h(); static T s;
    { static T s; } static U u = l.h(); return s.v + u.v;
}
struct C {
    T m() { struct L { T g() { return T(); } }; return L().g(); }
    static T sm;
    T fld;
    static T sf(int) { static int c = sink(1); return T(); }
    __attribute__((abi_tag("t"))) T own() { return T(); }
    struct N { T g() { return T(); } };
};
T C::sm;
template <class X> struct D {
    X m() { struct L { X g() { return X(); } }; return L().g(); }
    X q(X*) { return X(); }
    T t() { return T(); }
    static X s;
    template <class Y> T mt(Y) { return T(); }
};
template <class X> X D<X>::s;
namespace { struct A { }; }
template <class X> struct E { T g() { return T(); } static T s; };
template <class X> T E<X>::s;
template <class X> T ft(X) { return T(); }
T fa(A*) { return T(); }
T ga;
__attribute__((abi_tag("t"))) T gt;
T (*pf())(int) { return nullptr; }
T* const cp = &ga;
extern T* const ecp = &ga;
T& rr = ga;
const T* ptc = &ga;
T* arr[2];
T C::* pm = nullptr;
namespace __attribute__((abi_tag("ns"))) q { }
inline namespace __attribute__((abi_tag("in"))) z { T zf() { return T(); } int zi() { return 1;
    } int zv = sink(1); struct Z { int g() { return 1; } }; Z zz() { return {}; } }
enum EE { e1 };
EE ef(int) { return e1; }
EE ev = e1;
enum class EC { a };
template <EC X> int en() { return 1; }
template <EE X> EE en2() { return X; }
int use() {
    a(1); b(0); C c; c.m(); C::sf(1); c.own(); C::N().g(); D<T> d; d.m(); d.q(0); d.t(); d.mt(1);
    D<int> di; di.t(); di.mt(T()); D<T>::s.v++; E<A> e; e.g(); E<A>::s.v++; E<T> et; et.g();
    E<T>::s.v++; ft(A()); ft(T()); ft(1); fa(0); Z().g(); en<EC::a>(); en2<e1>(); return cp->v;
}
// idle _ZN12_GLOBAL__N_11A{C1,C2}Ev _ZN1C{D1,D2,D5}Ev _ZN1C1N{C1,C2,C5}Ev
// idle _ZN1DI1TB1tE{C1,C2,C5,D1,D2,D5}Ev _ZN1DIiE{C1,C2,C5,D1,D2,D5}Ev _ZN1DIiE1mEv _ZN1DIiE1qEPi
// idle _ZN1DIiE1sE _ZN1EI1TB1tE{C1,C2,C5,D1,D2,D5}Ev _ZN1EIN12_GLOBAL__N_11AEE{C1,C2,D1,D2}Ev
// idle _ZN1TB1t{D1,D2,D5}Ev _ZN1UB1u{D1,D2,D5}Ev _ZN1z1Z{C1,C2,C5}Ev
// idle _ZZ1aB1tiEN1L{C1,C2,C5,D1,D2,D5}Ev _ZZ1bP1TB1tEN1L{C1,C2,C5,D1,D2,D5}Ev
// idle _ZZN1C1mB1tEvEN1L{C1,C2,C5}Ev _ZZN1DI1TB1tE1mEvEN1L{C1,C2,C5}Ev
// left _Z2faPN12_GLOBAL__N_11AE
// left _Z4takeIZ1aiE1LEiT_
// left _Z4takeIZ1aiEUl1TB1tE0_EiT_
// left _Z4takeIZ1aiEUl1TB1tE_EiT_
// left _Z4takeIZ1aiEUliE_EiT_
// left _ZGVZ1bP1TB1tE1sB1t
// left _ZGVZ1bP1TB1tE1sB1t_0
// left _ZL2cp
// left _ZN1EIN12_GLOBAL__N_11AEE1gEv
// left _ZN1EIN12_GLOBAL__N_11AEE1sE
// left _ZZ1aB1tiEN1L1gEv
// left _ZZ1aB1tiENKUl1TB1tE0_clES_
// left _ZZ1aB1tiENKUl1TB1tE_clES_
// left _ZZ1aB1tiENKUliE_clEi
// left _ZZ1bP1TB1tE1sB1t
// left _ZZ1bP1TB1tE1sB1t_0
// left _ZZ1bP1TB1tEN1L1gB1tEv
// left _ZZN1C1mB1tEvEN1L1gEv
// left _ZZN1DI1TB1tE1mEvEN1L1gEv
