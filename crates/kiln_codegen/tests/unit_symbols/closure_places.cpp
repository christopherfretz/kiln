// Lambdas in every place of a declaration. Only those in a body are answered.
int sink(int);
template <class F> int call(F f) { return f(1); }
template <class F> struct Bx { int g() { return 1; } };
struct S {
    void m(int x = [] { static int w; return ++w; }()) {}
    static void sm(int x = [](int) { return 1; }(1)) {}
    int o(int x = [](char) { return 1; }(1));
    int two(int x = [](char, int) { return 1; }(1, 1),
        int y = [](char, char) { return 1; }(1, 1)) { return x; }
    S(int, int = [](short) { return 1; }(1)) {}
    S() {}
    int f = [](long) { return 1; }(1);
    template <class T> int mt(T, int x = [](T) { return 1; }(1)) { return 1; }
    bool operator()(int, int x = [](int, int) { return 1; }(1, 1)) { return x; }
    friend int fr(S, int x = [](long, long) { return 1; }(1, 1)) { return x; }
    struct In { int i(int x = [](unsigned) { return 1; }(1)) { return x; } };
};
int S::o(int) { return 1; }
template <class T> struct TS {
    void m(int x = [](T) { return 1; }(1)) {}
    int f = [](T, T) { return 1; }(1, 1);
    template <class U = decltype([](T, int) { return 1; })> int d() { return U{}(1, 1); }
};
template <class T = decltype([] { return 1; })> void dt() { static int y; y += T{}(); }
template <auto L = [] { return 2; }> int dv() { static int z; return z += L(); }
template <class T = decltype([](int, char) { return 1; })> struct CT {
    int g() { return T{}(1, 1); } };
template <class T, class U = Bx<decltype([](T) { return 1; })>> int nested(T) { return U().g(); }
void fd(int x = [](float) { return 1; }(1)) {}
template <class T> void ftd(T, int x = [](double) { return 1; }(1)) {}
inline int deep(int x = call([](int) {
    return call([](int) { static int s = sink(1); return s; }); })) { return x; }
namespace n { inline int fn(int x = [](float) { return 1; }(1)) { return x; } }
struct Dv : Bx<decltype([](int) { return 1; })> {};
using Al = decltype([](char) { return 1; });
inline int al(Al) { return 1; }
Bx<decltype([](int, char) { return 1; })> ta;
template <class T> requires (sizeof(decltype([](short) { return 1; })) > 0) int rq(T) { return 1;
    }
inline void ne() noexcept(noexcept([](int, int) { return 1; }(1, 1))) {}
int sized[sizeof([](float) { return 1; })];
inline int in_body() {
    Bx<decltype([](int) { return 1; })> b; auto l = [](int x) { return x; };
    void block(int = [](int) { return 1; }(1));
    struct L { int f = [](int) { return 1; }(1);
        int g(int x = [](int) { return 1; }(1)) { return x; } };
    auto k = [](int a, int x = [](int) { return 1; }(1)) { return a + x; };
    return b.g() + call(l) + L().g() + k(1) + sizeof([](int) { return 1; });
}
inline int only_type() { Bx<decltype([](int) { return 1; })> b; return b.g(); }
inline int only_member() { struct L { int f = [](int) { return 1; }(1); }; return L().f; }
inline int only_default() { struct L { int g(int x = [](int) { return 1; }(1)) { return x; } };
    return L().g(); }
inline int only_param() { auto k = [](int a, int x = [](int) { return 1; }(1)) { return a + x; };
    return k(1); }
template <class T> int body_template(T) { Bx<decltype([](T) { return 1; })> b; return b.g(); }
// Operands that are not evaluated, and a default argument the function itself uses.
namespace std { struct type_info { int a; }; }
inline int in_noexcept() {
    bool b = noexcept([](int) { return 1; }(1));
    return b + call([](int x) { return x; });
}
inline int in_typeid() {
    const void* p = &typeid([](int) { return 1; }(1));
    return (p != nullptr) + call([](int x) { return x; });
}
struct Again {
    int m(int n, int x = [](int) { static int w; return ++w; }(1)) { return n ? m(0) : x; }
};
int use_operands() { return in_noexcept() + in_typeid() + Again().m(1); }
void use() {
    S s; s.m(); S::sm(); s.o(); s.two(); S s2(1); s.mt(1); s(1); fr(s); S::In().i();
    TS<int>().m(); dt(); dv(); CT<>().g();
    nested(1); fd(); ftd(1); ftd('c'); deep(); n::fn(); Dv().g(); al(Al()); ta.g(); rq(1); ne();
    in_body();
    only_type(); only_member(); only_default(); only_param(); body_template(1);
}
// idle _Z5blocki _ZN1S1fMUllE_4_FUNEl _ZN1S1fMUllE_{D1,D2,D5}Ev _ZN1S2In{C1,C2,C5}Ev
// idle _ZN1S{C1,C2,C5}EOS_ _ZN1S{C1,C2,C5}ERKS_ _ZN1S{D1,D2,D5}Ev _ZN2Dv{C1,C2,C5}Ev
// idle _ZN2TSIiE1fMUliiE_4_FUNEii _ZN2TSIiE1fMUliiE_{D1,D2,D5}Ev _ZN5Again{C1,C2,C5}Ev
// idle _ZNK1S1fMUllE_cvPFilEEv _ZNK2TSIiE1fMUliiE_cvPFiiiEEv _ZZ12only_defaultvEN1L{C1,C2,C5}Ev
// left _Z2alUlcE_
// left _Z2dtIUlvE1_Evv
// left _Z2dvIXtlUlvE2_EEEiv
// left _Z4callIUliE_EiT_
// left _Z4callIZ11in_noexceptvEUliE0_EiT_
// left _Z4callIZ7in_bodyvEUliE0_EiT_
// left _Z4callIZ9in_typeidvEUliE0_EiT_
// left _Z4callIZNKUliE_clEiEUliE_EiT_
// left _Z6nestedIi2BxIUliE1_EEiT_
// left _ZGVZZNKUliE_clEiENKUliE_clEiE1s
// left _ZN2BxIN2DvUliE0_EE1gEv
// left _ZN2BxIUliE1_E1gEv
// left _ZN2BxIUlicE0_E1gEv
// left _ZN2BxIZ13body_templateIiEiT_EUliE_E1gEv
// left _ZN2BxIZ7in_bodyvEUliE_E1gEv
// left _ZN2BxIZ9only_typevEUliE_E1gEv
// left _ZN2CTIUlicE1_E1gEv
// left _ZNK1nUlfE0_clEf
// left _ZNKUldE0_clEd
// left _ZNKUldE1_clEd
// left _ZNKUlfE_clEf
// left _ZNKUliE_clEi
// left _ZNKUlicE1_clEic
// left _ZNKUlvE1_clEv
// left _ZNKUlvE2_clEv
// left _ZZ10only_paramvENKUliE_clEi
// left _ZZ10only_paramvENKUliiE_clEii
// left _ZZ11in_noexceptvENKUliE0_clEi
// left _ZZ11only_membervENK1L1fMUliE_clEi
// left _ZZ2dtIUlvE1_EvvE1y
// left _ZZ2dvIXtlUlvE2_EEEivE1z
// left _ZZ2fr1SiEd_NKUlllE_clEll
// left _ZZ7in_bodyvENK1L1fMUliE_clEi
// left _ZZ7in_bodyvENKUliE0_clEi
// left _ZZ7in_bodyvENKUliE2_clEi
// left _ZZ7in_bodyvENKUliiE_clEii
// left _ZZ9in_typeidvENKUliE0_clEi
// left _ZZN1S1mEiEd0_NKUlvE_clEv
// left _ZZN1S1oEiEd_NKUlcE_clEc
// left _ZZN1S2In1iEiEd_NKUljE_clEj
// left _ZZN1S2mtIiEEiT_iEd_NKUliE_clEi
// left _ZZN1S2smEiEd_NKUliE_clEi
// left _ZZN1S3twoEiiEd0_NKUlciE_clEci
// left _ZZN1S3twoEiiEd_NKUlccE_clEcc
// left _ZZN1SC4EiiEd_NKUlsE_clEs
// left _ZZN1SclEiiEd_NKUliiE_clEii
// left _ZZN2TSIiE1mEiEd_NKUliE_clEi
// left _ZZN5Again1mEiiEd_NKUliE_clEi
// left _ZZNKUliE_clEiENKUliE_clEi
// left _ZZZ12only_defaultvEN1L1gEiEd_NKUliE_clEi
// left _ZZZ7in_bodyvEN1L1gEiEd_NKUliE_clEi
// left _ZZZN1S1mEiEd0_NKUlvE_clEvE1w
// left _ZZZN5Again1mEiiEd_NKUliE_clEiE1w
// left _ZZZNKUliE_clEiENKUliE_clEiE1s
