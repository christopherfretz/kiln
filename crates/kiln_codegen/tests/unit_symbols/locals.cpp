// Local classes and closures.
int sink(int);
namespace n { template <class T> struct B { T v; int g() { return 1; } B() { sink(1); } }; }
template <class T> int take(T t) { return 1; }
template <class T> int takep(T*) { return 1; }
template <class F> int call(F f) { return f(1); }
int a1() {
    struct L { int g() { return 1; } L() { sink(1); } ~L() { sink(2); } struct In { int h(L*) {
        return 1; } }; enum E { e }; int e1(E) { return 1; } };
    enum LE { x }; L l; L::In i; i.h(&l); l.e1(L::e); n::B<L> b; b.g();
    { struct L { int g() { return 2; } }; L k; k.g(); take(k); n::B<L> bb; } takep(&l); take(x);
    return l.g();
}
inline int a2(int q) {
    struct L { int g() { return 1; } } l; auto f = [](int x) { return x; };
    auto h = [&](auto x) { return q; }; { struct L { int g() { return 1; } } l; l.g(); }
    { struct M {} m; take(m); } { struct M {} m; take(m); }
    return l.g() + call(f) + call(h) + call([=](int) { return q; });
}
template <class T> int a3(T q) {
    struct L { T g() { return T(); } } l; auto f = [&](int x) { return x; }; takep(&l);
    return l.g() + call(f);
}
struct C {
    int m() {
        struct L { int g() { return 1; } } l; return l.g() + call([this](int) { return 1; });
    }
    int m2(int) const { return call([](int) { return 2; }); }
    C() { struct L { int g() { return 1; } } l; l.g(); call([](int) { return 1; }); }
    ~C() { call([](int) { return 1; }); }
    int d = call([](int) { return 4; });
    static int s;
    template <class T> int mt(T) { return call([](T) { return 1; }); }
    int out();
};
int C::out() { return call([](int) { return 1; }); }
int C::s = call([](int) { return 9; });
template <class T> struct D {
    int m() { struct L { int g(T) { return 1; } } l; return l.g(T()) + call([](T) { return 1; }); }
    D() { call([](int) { return 1; }); }
    static int s;
};
template <class T> int D<T>::s = call([](int) { return 1; });
int gl = call([](int) { return 1; });
inline int il = call([](int) { return 1; });
static int sl = call([](int) { return 1; });
namespace n {
    int nl = call([](int) { return 1; });
    inline int inl = call([](int) { return call([](int) { return 1; }); });
}
template <class T> int vt = call([](T) { return 1; });
auto glam = [](int) { return 1; };
inline auto ilam = [](int) { return 1; };
const auto clam = [](int x, auto y) { return 1; };
static int sf() {
    struct L { int g() { return 1; } } l; return l.g() + call([](int) { return 1; });
}
namespace {
    int anf() { struct L { int g() { return 1; } } l; return l.g() + call([](int) { return 1; }); }
}
int nest() {
    return call([](int) { struct L { int g() { return 1; } } l; auto i = [](int) { return 2; };
        return l.g() + call(i) + call([](int) { return 3; }); });
}
int defarg(int x = call([](int) { return 1; })) { return x; }
int use() {
    C c; C c2; D<int> d; D<char> dc; a1(); a2(1); a3(1); a3('c'); c.m(); c.m2(1); c.mt(1);
    c.mt('c'); d.m(); dc.m(); glam(1); ilam(1); clam(1, 2); take(glam); take(ilam); nest(); sf();
    anf(); defarg(); return gl + il + sl + vt<int> + vt<char> + D<int>::s + sink(C::s);
}
// idle _ZN1C1dMUliE_4_FUNEi _ZN1C1dMUliE_{D1,D2,D5}Ev _ZN1DIcE1sE _ZN1DIcE{D1,D2,D5}Ev
// idle _ZN1DIiE1sMUliE_{D1,D2,D5}Ev _ZN1DIiE{D1,D2,D5}Ev _ZN1n2nlMUliE_4_FUNEi
// idle _ZN1n2nlMUliE_{D1,D2}Ev _ZN1n3inlMUliE_4_FUNEi _ZN1n3inlMUliE_{D1,D2,D5}Ev
// idle _ZN2glMUliE_4_FUNEi _ZN2glMUliE_{D1,D2}Ev _ZN2ilMUliE_4_FUNEi _ZN2ilMUliE_{D1,D2,D5}Ev
// idle _ZN2vtIcEUlcE_4_FUNEc _ZN2vtIcEUlcE_{D1,D2,D5}Ev _ZN2vtIiEUliE_4_FUNEi
// idle _ZN2vtIiEUliE_{D1,D2,D5}Ev _ZN4glamMUliE_4_FUNEi _ZN4glamMUliE_{C1,C2,D1,D2}Ev
// idle _ZN4glamMUliE_{C1,C2}EOS0_ _ZN4glamMUliE_{C1,C2}ERKS0_ _ZN4ilamMUliE_4_FUNEi
// idle _ZN4ilamMUliE_{C1,C2,C5,D1,D2,D5}Ev _ZN4ilamMUliE_{C1,C2,C5}EOS0_
// idle _ZN4ilamMUliE_{C1,C2,C5}ERKS0_ _ZNK1C1dMUliE_cvPFiiEEv _ZNK1n2nlMUliE_cvPFiiEEv
// idle _ZNK1n3inlMUliE_cvPFiiEEv _ZNK2glMUliE_cvPFiiEEv _ZNK2ilMUliE_cvPFiiEEv
// idle _ZNK2vtIcEUlcE_cvPFicEEv _ZNK2vtIiEUliE_cvPFiiEEv _ZNK4glamMUliE_cvPFiiEEv
// idle _ZNK4ilamMUliE_cvPFiiEEv _ZNKL2slMUliE_cvPFiiEEv _ZNL2slMUliE_4_FUNEi
// idle _ZNL2slMUliE_{D1,D2}Ev _ZNL4clamMUliT_E_{D1,D2}Ev _ZZ2a2iEN1L{C1,C2,C5,D1,D2,D5}E_0v
// idle _ZZ2a2iEN1L{C1,C2,C5,D1,D2,D5}Ev _ZZ2a2iEN1M{C1,C2,C5,D1,D2,D5}E_0v
// idle _ZZ2a2iEN1M{C1,C2,C5,D1,D2,D5}Ev _ZZ2a2iEN1M{C1,C2,C5}EOS_ _ZZ2a2iEN1M{C1,C2,C5}ERKS_
// idle _ZZ2a2iEN1M{C1,C2,C5}E_0OS_ _ZZ2a2iEN1M{C1,C2,C5}E_0RKS_ _ZZ2a2iENUlT_E_{C1,C2,C5}EOS0_
// idle _ZZ2a2iENUlT_E_{C1,C2,C5}ERKS0_ _ZZ2a2iENUlT_E_{D1,D2,D5}Ev _ZZ2a2iENUliE0_{D1,D2,D5}Ev
// idle _ZZ2a2iENUliE_{C1,C2,C5,D1,D2,D5}Ev _ZZ2a2iENUliE_{C1,C2,C5}EOS_
// idle _ZZ2a2iENUliE_{C1,C2,C5}ERKS_ _ZZ2a3IcEiT_EN1L{C1,C2,C5,D1,D2,D5}Ev
// idle _ZZ2a3IcEiT_ENUliE_{C1,C2,C5}EOS1_ _ZZ2a3IcEiT_ENUliE_{C1,C2,C5}ERKS1_
// idle _ZZ2a3IcEiT_ENUliE_{D1,D2,D5}Ev _ZZ2a3IiEiT_EN1L{C1,C2,C5,D1,D2,D5}Ev
// idle _ZZ2a3IiEiT_ENUliE_{C1,C2,C5}EOS1_ _ZZ2a3IiEiT_ENUliE_{C1,C2,C5}ERKS1_
// idle _ZZ2a3IiEiT_ENUliE_{D1,D2,D5}Ev _ZZ4nestvENKUliE_cvPFiiEEv _ZZ4nestvENUliE_4_FUNEi
// idle _ZZ4nestvENUliE_{D1,D2}Ev _ZZL2sfvEN1L{C1,C2,D1,D2}Ev _ZZL2sfvENKUliE_cvPFiiEEv
// idle _ZZL2sfvENUliE_4_FUNEi _ZZL2sfvENUliE_{D1,D2}Ev
// idle _ZZN12_GLOBAL__N_13anfEvEN1L{C1,C2,D1,D2}Ev _ZZN12_GLOBAL__N_13anfEvENKUliE_cvPFiiEEv
// idle _ZZN12_GLOBAL__N_13anfEvENUliE_4_FUNEi _ZZN12_GLOBAL__N_13anfEvENUliE_{D1,D2}Ev
// idle _ZZN1C1mEvEN1L{C1,C2,C5,D1,D2,D5}Ev _ZZN1C1mEvENUliE_{D1,D2,D5}Ev
// idle _ZZN1C2mtIcEEiT_ENUlcE_{D1,D2,D5}Ev _ZZN1C2mtIiEEiT_ENUliE_{D1,D2,D5}Ev
// idle _ZZN1C3outEvENKUliE_cvPFiiEEv _ZZN1C3outEvENUliE_4_FUNEi _ZZN1C3outEvENUliE_{D1,D2}Ev
// idle _ZZN1CC4EvENUliE_{D1,D2,D5}Ev _ZZN1CD4EvENUliE_{D1,D2,D5}Ev
// idle _ZZN1C{C4,D4}EvENKUliE_cvPFiiEEv _ZZN1C{C4,D4}EvENUliE_4_FUNEi
// idle _ZZN1DIcE1mEvEN1L{C1,C2,C5,D1,D2,D5}Ev _ZZN1DIcE1mEvENUlcE_{D1,D2,D5}Ev
// idle _ZZN1DIcEC4EvENKUliE_cvPFiiEEv _ZZN1DIcEC4EvENUliE_4_FUNEi
// idle _ZZN1DIcEC4EvENUliE_{D1,D2,D5}Ev _ZZN1DIiE1mEvEN1L{C1,C2,C5,D1,D2,D5}Ev
// idle _ZZN1DIiE1mEvENUliE_{D1,D2,D5}Ev _ZZN1DIiEC4EvENKUliE_cvPFiiEEv
// idle _ZZN1DIiEC4EvENUliE_4_FUNEi _ZZN1DIiEC4EvENUliE_{D1,D2,D5}Ev
// idle _ZZNK1C2m2EiENUliE_{D1,D2,D5}Ev _ZZNK1n3inlMUliE_clEiENKUliE_cvPFiiEEv
// idle _ZZNK1n3inlMUliE_clEiENUliE_4_FUNEi _ZZNK1n3inlMUliE_clEiENUliE_{D1,D2,D5}Ev
// idle _ZZZ4nestvENKUliE_clEiENKUliE0_cvPFiiEEv _ZZZ4nestvENKUliE_clEiENKUliE_cvPFiiEEv
// idle _ZZZ4nestvENKUliE_clEiENUliE0_4_FUNEi _ZZZ4nestvENKUliE_clEiENUliE0_{D1,D2}Ev
// idle _ZZZ4nestvENKUliE_clEiENUliE_4_FUNEi _ZZZ4nestvENKUliE_clEiENUliE_{C1,C2,D1,D2}Ev
// idle _ZZZ4nestvENKUliE_clEiENUliE_{C1,C2}EOS0_ _ZZZ4nestvENKUliE_clEiENUliE_{C1,C2}ERKS0_
// left _Z4callIN1CUliE_EEiT_
// left _Z4callIUliE0_EiT_
// left _Z4takeIZ2a1vE1L_0EiT_
// left _Z5takepIZ2a1vE1LEiPT_
// left _ZN1n1BIZ2a1vE1LE1gEv
// left _ZN1n1BIZ2a1vE1LEC1Ev
// left _ZN1n1BIZ2a1vE1LEC2Ev
// left _ZN1n1BIZ2a1vE1LED1Ev
// left _ZN1n1BIZ2a1vE1LED2Ev
// left _ZN1n1BIZ2a1vE1L_0EC1Ev
// left _ZN1n1BIZ2a1vE1L_0EC2Ev
// left _ZNK1CUliE_clEi
// left _ZNKUliE0_clEi
// left _ZZ2a1vEN1L1gE_0v
// left _ZZ2a1vEN1L1gEv
// left _ZZ2a1vEN1L2In1hEPS_
// left _ZZ2a1vEN1L2e1EZ2a1vENS_1EE
// left _ZZ2a1vEN1LC1Ev
// left _ZZ2a1vEN1LC2Ev
// left _ZZ2a1vEN1LD1Ev
// left _ZZ2a1vEN1LD2Ev
// left _ZZN1CC4EvEN1L1gEv
// left _ZZZ4nestvENKUliE_clEiEN1L1gEv
