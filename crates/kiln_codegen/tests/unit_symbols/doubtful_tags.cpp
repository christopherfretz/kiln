// Abi tags the compilers place or copy apart.
#define TAG(x) __attribute__((abi_tag(x)))
int sink(int);
struct TAG("t") X { int v; };
inline namespace TAG("cxx11") c { struct Str { int v; }; }
// A member of a class template, defined outside of it.
template <class... T> struct Many { TAG("m") unsigned long unique(); TAG("m") int in() { return 1; } };
template <class... T> unsigned long Many<T...>::unique() { return 1; }
template <class T> struct One {
    TAG("m") unsigned long unique();
    TAG("m") int in() { return 1; }
    TAG("m") static int s;
    template <class U> TAG("m") int mt(U);
    struct In { TAG("m") int f(); };
};
template <class T> unsigned long One<T>::unique() { return 1; }
template <class T> int One<T>::s = sink(1);
template <class T> template <class U> int One<T>::mt(U) { return 1; }
template <class T> int One<T>::In::f() { return 1; }
// Of a primary template, a partial and an explicit specialization, and of a later declaration.
template <class T> struct TAG("pt") Pt { int g() { return 1; } };
template <class T> struct Pt<T*> { int g() { return 1; } };
template <> struct Pt<char> { int g() { return 1; } };
template <class T> struct Un { int g() { return 1; } };
template <class T> struct TAG("un") Un<T*> { int g() { return 1; } };
template <> struct TAG("un") Un<char> { int g() { return 1; } };
template <class T> struct Holder { template <class U> struct TAG("h") In { int g() { return 1; } }; };
// In the signature of a closure type.
template <class V> V& through(V& v0) { return [](V& v, ...) -> V& { return v; }(v0); }
struct R {
    static inline auto k = [](X& v) -> X& { return v; };
    static inline auto m = [](X) {};
};
inline auto iv = [](X& v) -> X& { return v; };
inline auto ig = [](auto& v) { return v; };
inline Str in(Str s) { return [](Str v) { return v; }(s); }
// Of the type deduced for a return type.
namespace n {
    template <class T> auto made(T) { return X(); }
    struct D { template <class T> auto made(T) { return Str(); } };
}
struct B { B(X) {} B(Str*) {} };
struct Inheriting : B { using B::B; };
int partial(Pt<int*>, Un<int*>, Un<char>, Pt<char>) { return 1; }
void use() {
    Pt<int>().g(); Pt<int*>().g(); Pt<char>().g(); Un<int>().g(); Un<int*>().g(); Un<char>().g();
    Holder<int>::In<char>().g();
    Many<int, char> l; l.unique(); l.in(); One<int> o; o.unique(); o.in(); One<int>::s++; o.mt('c');
    One<int>::In().f(); Str t{}; through(t); X x{}; through(x); R::k(x); R::m(x); iv(x); ig(x);
    in(t); n::made(1); n::D().made(1); Inheriting i(x); Inheriting j(&t);
}
// idle _ZN10Inheriting{C1,C2,C5}EOS_ _ZN10Inheriting{C1,C2,C5}ERKS_ _ZN10Inheriting{D1,D2,D5}Ev
// idle _ZN1B{C1,C2,C5}EOS_ _ZN1B{C1,C2,C5}ERKS_ _ZN1B{D1,D2,D5}Ev _ZN1XB1t{C1,C2,C5}EOS_
// idle _ZN1XB1t{C1,C2,C5}ERKS_ _ZN1XB1t{C1,C2,C5,D1,D2,D5}Ev _ZN1c3Str{C1,C2,C5}EOS0_
// idle _ZN1c3Str{C1,C2,C5}ERKS0_ _ZN1c3Str{C1,C2,C5,D1,D2,D5}Ev _ZN1n1D{C1,C2,C5}Ev
// idle _ZN2PtB2ptIPiE{C1,C2,C5}Ev _ZN2PtB2ptIiE{C1,C2,C5}Ev _ZN2UnIPiE{C1,C2,C5}Ev
// idle _ZN2UnIcE{C1,C2,C5}Ev _ZN2UnIiE{C1,C2,C5}Ev _ZN2igMUlRT_E_{D1,D2,D5}Ev
// idle _ZN3OneIiE{C1,C2,C5,D1,D2,D5}Ev _ZN3OneIiE2In{C1,C2,C5}Ev
// idle _ZN4ManyIJicEE{C1,C2,C5,D1,D2,D5}Ev
// left _Z7partial2PtB2ptIPiE2UnIS0_ES2_IcES_IcE
// left _ZGVN3OneIiE1sB1mE
// left _ZN10InheritingCI11BE1XB1t
// left _ZN10InheritingCI11BEPN1c3StrE
// left _ZN10InheritingCI21BE1XB1t
// left _ZN10InheritingCI21BEPN1c3StrE
// left _ZN10InheritingCI51BE1XB1t
// left _ZN10InheritingCI51BEPN1c3StrE
// left _ZN1R1kE
// left _ZN1R1mE
// left _ZN1n1D4madeIiEEDaT_
// left _ZN1n4madeIiEEDaT_
// left _ZN2PtB2ptIcE1gEv
// left _ZN3OneIiE1sB1mE
// left _ZN3OneIiE2In1fB1mEv
// left _ZN3OneIiE2inB1mEv
// left _ZN3OneIiE2mtB1mIcEEiT_
// left _ZN3OneIiE6uniqueB1mEv
// left _ZN4ManyIJicEE2inB1mEv
// left _ZN4ManyIJicEE6uniqueB1mEv
// left _ZN6HolderIiE2InB1hIcE1gEv
// left _ZNK1RUl1XB1tE_clES0_
// left _ZNK1RUlR1XB1tE_clES1_
// left _ZNK2igMUlRT_E_clI1XB1tEEDaS0_
// left _ZNK2igMUlRT_E_clI1XB1tEEDaS1_
// left _ZNK2ivMUlR1XB1tE_clES0_
// left _ZNK2ivMUlR1XB1tE_clES1_
// left _ZZ2inN1c3StrEENKUlS0_E_clES0_
// left _ZZ7throughI1XB1tERT_S2_ENKUlRS0_zE_clES3_z
// left _ZZ7throughIN1c3StrEERT_S3_ENKUlRS1_zE_clES4_z
