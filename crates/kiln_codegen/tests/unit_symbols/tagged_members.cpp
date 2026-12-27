// Members of local classes with abi tags, by the linkage of the function.
int sink(int);
struct __attribute__((abi_tag("t"))) T { int v; T() { sink(1); } };
template <class X> int take(X) { return 1; }
void f1() {
    struct L { T g() { return T(); } T* h(T*) { return 0; } int i(T) { return 1; } static T j() {
        return T(); } };
    L().g(); L().h(0); L().i(T()); L::j(); auto l = [](int) { return T(); }; l(1);
}
inline void f2() {
    struct L { T g() { return T(); } static T j() { return T(); } }; L().g(); L::j();
    auto l = [](int) { return T(); }; l(1);
}
void f3() {
    struct M { int q(int x) { static T z; return z.v; } int w() { static int y = sink(1); return y;
        } };
    M().q(1); M().w();
}
static void f4() {
    struct K { T g() { return T(); } int w() { static T y; return y.v; } }; K().g(); K().w();
}
template <class X> void f5(X) {
    struct K { T g() { return T(); } int w() { static T y; return y.v; } }; K().g(); K().w();
}
template <> void f5<char>(char) {
    struct K { T g() { return T(); } int w() { static T y; return y.v; } }; K().g(); K().w();
}
struct C { void m() { struct K { T g() { return T(); } }; K().g(); } void n(); };
void C::n() { struct K { T g() { return T(); } }; K().g(); }
int glob = [] { struct K { T g() { return T(); } }; static T y; return K().g().v + y.v; }
();
inline int iglob = [] { struct K { T g() { return T(); } }; static T y; return K().g().v + y.v; }
();
struct __attribute__((abi_tag("u"))) U { T own() { return T(); } };
void f6() {
    struct R : U { T own2() { return T(); } }; R().own2();
    struct __attribute__((abi_tag("t"))) S { T own3() { return T(); } }; S().own3();
}
int use() { f1(); f2(); f3(); f4(); f5(1); f5('c'); C c; c.m(); c.n(); f6(); return glob + iglob; }
// idle _ZN1C{C1,C2,C5,D1,D2,D5}Ev _ZN1TB1t{D1,D2,D5}Ev _ZN1UB1u3ownB1tEv
// idle _ZN1UB1u{C1,C2,C5,D1,D2,D5}Ev _ZN4globMUlvE_4_FUNEv _ZN4globMUlvE_{D1,D2}Ev
// idle _ZN5iglobMUlvE_4_FUNEv _ZN5iglobMUlvE_{D1,D2,D5}Ev _ZNK4globMUlvE_cvPFivEEv
// idle _ZNK5iglobMUlvE_cvPFivEEv _ZZ2f1vEN1L{C1,C2}Ev _ZZ2f2vEN1L{C1,C2,C5}Ev
// idle _ZZ2f3vEN1M{C1,C2}Ev _ZZ2f5IcEvT_EN1K{C1,C2}Ev _ZZ2f5IiEvT_EN1K{C1,C2,C5}Ev
// idle _ZZ2f6vEN1R{C1,C2}Ev _ZZ2f6vEN1SB1t{C1,C2}Ev _ZZL2f4vEN1K{C1,C2}Ev
// idle _ZZN1C1mEvEN1K{C1,C2,C5}Ev _ZZN1C1nEvEN1K{C1,C2}Ev
// left _ZGVZNK4globMUlvE_clEvE1yB1t
// left _ZGVZZ2f3vEN1M1qEiE1z
// left _ZGVZZ2f5IcEvT_EN1K1wEvE1y
// left _ZGVZZL2f4vEN1K1wEvE1y
// left _ZZ2f1vEN1L1gEv
// left _ZZ2f1vEN1L1jEv
// left _ZZ2f1vENKUliE_clEi
// left _ZZ2f2vENKUliE_clB1tEi
// left _ZZ2f5IcEvT_EN1K1gEv
// left _ZZ2f6vEN1R4own2Ev
// left _ZZ2f6vEN1SB1t4own3Ev
// left _ZZL2f4vEN1K1gEv
// left _ZZN1C1nEvEN1K1gEv
// left _ZZNK4globMUlvE_clEvE1yB1t
// left _ZZNK4globMUlvE_clEvEN1K1gB1tEv
// left _ZZZ2f3vEN1M1qEiE1z
// left _ZZZ2f5IcEvT_EN1K1wEvE1y
// left _ZZZL2f4vEN1K1wEvE1y
