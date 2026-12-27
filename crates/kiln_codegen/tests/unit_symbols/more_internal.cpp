// Internal linkage and unnamed namespaces, with local and unnamed classes.
int sink(int);
template <class X> int take(X) { return 1; }
template <class X> struct W { int g() { return 1; } static int s; W() { sink(1); } };
template <class X> int W<X>::s = sink(1);
namespace {
    struct A {
        int g() { return 1; }
        struct { int m() { return 1; } } u;
        enum { p, q } e;
        template <class T> int t(T) { return 1; }
        static int sf(int) { return 1; }
        A() { sink(1); }
    };
    enum E { e0 };
    enum class EC { a };
    template <class T> struct B { int g() { return 1; } template <class U> int h(U) { return 1; } };
    template <class T> static int st(T) { return 1; }
    template <int N> int nt() { return N; }
    template <E X> int et() { return 1; }
    int ov(int) { return 1; }
    int ov(char) { return 1; }
    constexpr int cf(int x) { return x; }
    inline int in(int) { static int z = sink(1); return z; }
    extern "C" { int ecf(int) { return 1; } int ecv; static int scf(int) { return 1; } }
    int operator+(A, A) { return 1; }
    struct F { friend int frd(F) { return 1; } };
    namespace nn {
        inline namespace ii { int x = sink(1); int fx() { return 1; } }
        struct NS { int g() { return 1; } };
    }
    union Un { int i; int g() { return 1; } };
    typedef struct { int g() { return 1; } } Td;
    int uninit;
    int arr[3];
    A* ap;
    const A* cap;
    A* const acp = nullptr;
    const char* str = "a";
    const char* const cstr = "a";
    const char ca[] = "abc";
    static const char* const scstr = "b";
    auto lam = [](int) { return 1; };
    const auto clam = [](int) { return 1; };
}
namespace m {
    namespace {
        int f() { return 1; }
        int v = sink(1);
        const int c = sink(1);
        struct S { int g() { return 1; } };
    }
    static int s() {
        struct L { int g() { return 1; } } l; static int q = sink(1); static const int cq = sink(1);
        return l.g() + take(l) + q + cq;
    }
    namespace o { static int t() { return 1; } }
    static const char* const cs = "a";
    static int arr[2] = {sink(1)};
}
static int loc() {
    enum LE { a }; struct L { int g(L*) { return 1; } struct M { int h() { return 1; } }; } l;
    W<L> w; w.g(); W<L>::s++; W<LE> e; e.g(); L::M().h(); return l.g(0) + take(a) + take(&l);
}
struct { int a; int g() { return 1; } } anon;
static struct { int a; } sanon;
struct Ho { struct { int g() { return 1; } } u; };
static union { int ua; float ub; };
namespace { static union { int uc; float ud; }; }
int use() {
    A a; a.g(); a.u.m(); take(a); take(&a); take(a.u); take(a.e); a.t(1); a.t(a); A::sf(1);
    take(e0); take(EC::a); B<int> b; b.g(); b.h(1); B<A> c; c.g(); c.h(a); st(1); st(a); nt<3>();
    et<e0>(); ov(1); ov('c'); cf(1); in(1); ecf(1); scf(1); a + a; frd(F()); nn::fx(); nn::NS().g();
    Un un; un.g(); Td td; td.g(); take(td); uninit++; arr[1]++; ap = nullptr; cap = nullptr;
    str = nullptr; lam(1); clam(1); m::f(); m::S().g(); m::s(); m::o::t(); loc(); W<A> w; w.g();
    W<A>::s++; W<W<A>> ww; ww.g(); W<B<A>>().g(); W<decltype(lam)>().g(); take(lam); anon.g();
    Ho().u.g(); ua = 1; uc = 2; m::arr[1]++; sanon.a++;
    return nn::x + ecv + m::v + m::c + (acp != nullptr) + ca[sink(1)] + *cstr + *scstr + *m::cs;
}
// idle _ZN12_GLOBAL__N_11A{C1,C2}EOS0_ _ZN12_GLOBAL__N_11A{C1,C2}ERKS0_
// idle _ZN12_GLOBAL__N_11A{D1,D2}Ev _ZN12_GLOBAL__N_11BINS_1AEE{C1,C2,D1,D2}Ev
// idle _ZN12_GLOBAL__N_11BIiE{C1,C2,D1,D2}Ev _ZN12_GLOBAL__N_11F{C1,C2}Ev
// idle _ZN12_GLOBAL__N_12Td{C1,C2,D1,D2}Ev _ZN12_GLOBAL__N_12Td{C1,C2}EOS0_
// idle _ZN12_GLOBAL__N_12Td{C1,C2}ERKS0_ _ZN12_GLOBAL__N_12Un{C1,C2,D1,D2}Ev
// idle _ZN12_GLOBAL__N_12nn2NS{C1,C2}Ev _ZN12_GLOBAL__N_13lamMUliE_4_FUNEi
// idle _ZN12_GLOBAL__N_13lamMUliE_{C1,C2,D1,D2}Ev _ZN12_GLOBAL__N_13lamMUliE_{C1,C2}EOS1_
// idle _ZN12_GLOBAL__N_13lamMUliE_{C1,C2}ERKS1_ _ZN1WIN12_GLOBAL__N_11AEE{D1,D2}Ev
// idle _ZN1WIN12_GLOBAL__N_11BINS0_1AEEEE1sE _ZN1WIN12_GLOBAL__N_13lamMUliE_EE1sE
// idle _ZN1WIS_IN12_GLOBAL__N_11AEEE1sE _ZN1WIS_IN12_GLOBAL__N_11AEEE{D1,D2}Ev
// idle _ZN1WIZL3locvE1LE{D1,D2}Ev _ZN1WIZL3locvE2LEE1sE _ZN1WIZL3locvE2LEE{D1,D2}Ev
// idle _ZN1m12_GLOBAL__N_11S{C1,C2}Ev _ZN2HoUt_{C1,C2,C5,D1,D2,D5}Ev _ZN2Ho{C1,C2,C5}Ev
// idle _ZNK12_GLOBAL__N_13lamMUliE_cvPFiiEEv _ZZL3locvEN1L1M{C1,C2}Ev
// idle _ZZL3locvEN1L{C1,C2,D1,D2}Ev _ZZN1mL1sEvEN1L{C1,C2,D1,D2}Ev _ZZN1mL1sEvEN1L{C1,C2}EOS0_
// idle _ZZN1mL1sEvEN1L{C1,C2}ERKS0_
// left _Z4takeIN12_GLOBAL__N_11AUt0_EEiT_
// left _Z4takeIN12_GLOBAL__N_11AUt_EEiT_
// left _ZL2ua
// left _ZL5sanon
// left _ZN12_GLOBAL__N_11AUt_1mEv
// left _ZN12_GLOBAL__N_1L2caE
// left _ZN12_GLOBAL__N_1L2stINS_1AEEEiT_
// left _ZN12_GLOBAL__N_1L2stIiEEiT_
// left _ZN12_GLOBAL__N_1L2ucE
// left _ZN12_GLOBAL__N_1L3acpE
// left _ZN12_GLOBAL__N_1L4clamE
// left _ZN12_GLOBAL__N_1L4cstrE
// left _ZN12_GLOBAL__N_1L5scstrE
// left _ZN1m12_GLOBAL__N_1L1cE
// left _ZN8._anon_51gEv
// left _ZNK12_GLOBAL__N_1L4clamMUliE_clEi
