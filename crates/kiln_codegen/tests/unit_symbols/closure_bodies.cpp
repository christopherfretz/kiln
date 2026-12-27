// Lambdas in the statements of a function.
int sink(int); void sink2(int);
template <class F> int call(F f) { return f(1); }
struct R { int b[2]; int* begin() { return b; } int* end() { return b + 2; } };
inline int stmts(int n) {
    if (auto a = [](int x) { return x; }; a(1)) sink(1);
    if (int k = call([](int x) { return x + 1; })) sink(k);
    switch (call([](int x) { return x + 2; })) { case 1: sink(call([](int x) { return x + 3; }));
        default: sink(call([](int x) { return x + 4; })); }
    for (int i = call([](int x) { return x + 5; }); i < call([](int x) { return x + 6; });
        i += call([](int x) { return x + 7; })) sink(i);
    while (int q = call([](int x) { return x + 8; })) { sink(q); break; }
    do { sink(1); } while (call([](int x) { return x + 9; }) == 99);
    for (int e : [](int) { return R{}; }(1)) sink(e);
    for (R r = R(); int e : r) sink(e + call([](int x) { return x + 10; }));
    try { sink(call([](int x) { return x + 11; })); }
    catch (int c) { sink(call([](int x) { return x + 12; })); }
    catch (...) { sink(call([](int x) { return x + 13; })); }
    [[maybe_unused]] int z = call([](int x) { return x + 14; });
    lab: sink(call([](int x) { return x + 15; }));
    static int st = call([](int x) { return x + 16; });
    int arr[2] = {call([](int x) { return x + 17; }), call([](int x) { return x + 18; })};
    auto [u, v] = arr; int* p = new int(call([](int x) { return x + 19; }));
    int* q = new int[call([](int x) { return x + 20; })];
    int se = ({ call([](int x) { return x + 21; }); }); delete p; delete[] q;
    return n ? call([](int x) { return x + 22; }) : call([](int x) { return x + 23; });
}
template <int N, class T> int disc(T t) {
    if constexpr (N == 0) { sink(call([](int x) { return x; })); }
    else { sink(call([](int x) { return x + 1; })); }
    auto g = [&](auto y) { if constexpr (N == 0) return call([](int x) { return x + 5; });
        else return call([](int x) { return x + 6; }) + call([](int x) { return x + 7; }); };
    return g(1) + call([](int x) { return x + 2; });
}
inline int caps(int n) { auto a = [m = [](int x) { return x; },
    k = call([](int x) { return x + 1; })](int x) { return m(x) + k; };
    return a(1) + call([](int x) { return x + 2; }); }
inline int nest(int n) { auto a = [=](int x) { static int s = sink(1);
    auto b = [=](int y) { static int s = sink(2);
    struct L { int m() { static int s = sink(3); return s; } }; return L().m() + s + y; };
    return b(x) + s; }; return a(1); }
constexpr int ce(int n) { auto a = [](int x) { return x; }; return a(n); }
consteval int cv(int n) { auto a = [](int x) { return x; }; return a(n); }
inline int bnd() { int a[([] { return 3; }())]; enum E { e = [](int) { return 1; }(1) };
    static_assert([](int) { return true; }(1)); auto l = [](int x) { return x; };
return l(1) + sizeof(a); }
inline int un() { using T = decltype([](int) { return 1; }); auto l = [](int x) { return x; };
    return l(1) + T{}(1); }
inline int cs(int n) { switch (n) { case [](int) { return 7; }(1): return 1; }
    auto l = [](int x) { return x; }; return l(1); }
inline int trail(int n) { auto l = [](int x) -> decltype([](int) { return 1; }(1)) { return x; };
    return l(1); }
inline int ne2() { auto l = [](int x) noexcept(noexcept([](int) { return 1; }(1))) { return x; };
    return l(1); }
inline int req() { auto l = [](auto x) requires (sizeof([](int) { return 1; }) > 0) { return 1;
    }; return l(1); }
struct C { int a; C() : a(call([](int x) { return x; })) {
    sink(call([](int x) { return x + 1; })); } ~C() { sink(call([](int x) { return x + 2; })); }
    int m() const { return call([this](int x) { return x + a; }); }
operator int() { return call([](int x) { return x; }); } };
template <class T> struct TC { T m() { auto l = [](T x) { return x; }; return l(1); }
    template <class U> U n(U u) { return [](T x, U y) { return y; }(1, u); }
static int s() { return [](auto... x) { return sizeof...(x); }(1, T()); } };
inline int gen() { auto l = []<class T>(T x, int) { return x; };
    auto m = [](auto x, auto... y) { return x; }; auto k = []<int N>(int (&)[N]) { return N; };
int a[3]; return l(1, 1) + m(1, 2, 'c') + k(a); }
inline auto ret() { return [](int x) { return x; }; }
inline auto ret2() { struct Q { int g() { return [](int x) { return x; }(1); } }; return Q(); }
extern "C" { inline int cc() { auto l = [](int x) { return x; }; return l(1); } }
static int si() { return call([](int x) { return x; }); }
namespace { int ai() { return call([](int x) { return x; }); } }
int plain() { return call([](int x) { return x; }) + call([](long x) { return 1;
    }) + call([](int x) { return x + 1; }); }
int dflt(int x = 1) { extern int block(int); return x; }
inline int outer_with_default(int x = call([](int x) { return x; })) {
    return call([](int y) { return y; }) + x; }
int use() { stmts(1); disc<0>(1); disc<1>(1); disc<1>('c'); caps(1); nest(1); ce(sink(1));
    constexpr int z = cv(1); bnd(); un(); cs(1); trail(1); ne2(); req(); C c; c.m(); (int)c;
TC<int>().m(); TC<char>().n(1L); TC<int>::s(); gen(); ret()(1); ret2().g(); cc(); si(); ai();
outer_with_default(); return z; }
// idle _Z5blocki _Z5sink2i _ZN1R{C1,C2,C5,D1,D2,D5}Ev _ZN2TCIcE{C1,C2,C5}Ev _ZN2TCIcE1mEv
// idle _ZN2TCIcE1sEv _ZN2TCIiE{C1,C2,C5}Ev _ZZ2ccENUliE_{D1,D2,D5}Ev _ZZ2ceiENUliE_{D1,D2,D5}Ev
// idle _ZZ2cviENKUliE_clEi _ZZ2cviENUliE_{D1,D2,D5}Ev _ZZ3genvENUlT_DpT0_E_{D1,D2,D5}Ev
// idle _ZZ3genvENUlTniRAT__iE_{D1,D2,D5}Ev _ZZ3genvENUlTyT_iE_{D1,D2,D5}Ev
// idle _ZZ4capsiENUliE0_{D1,D2,D5}Ev _ZZ4capsiENUliE1_{D1,D2,D5}Ev _ZZ4capsiENUliE2_{D1,D2,D5}Ev
// idle _ZZ4capsiENUliE_{D1,D2,D5}Ev _ZZ4discILi0EiEiT0_ENUlT_E_{D1,D2,D5}Ev
// idle _ZZ4discILi0EiEiT0_ENUliE0_{D1,D2,D5}Ev _ZZ4discILi0EiEiT0_ENUliE_{D1,D2,D5}Ev
// idle _ZZ4discILi1EcEiT0_ENUlT_E_{D1,D2,D5}Ev _ZZ4discILi1EcEiT0_ENUliE0_{D1,D2,D5}Ev
// idle _ZZ4discILi1EcEiT0_ENUliE_{D1,D2,D5}Ev _ZZ4discILi1EiEiT0_ENUlT_E_{D1,D2,D5}Ev
// idle _ZZ4discILi1EiEiT0_ENUliE0_{D1,D2,D5}Ev _ZZ4discILi1EiEiT0_ENUliE_{D1,D2,D5}Ev
// idle _ZZ4nestiENUliE_{D1,D2,D5}Ev _ZZ5stmtsiENKUliE9_clEi _ZZ5stmtsiENUliE0_{D1,D2,D5}Ev
// idle _ZZ5stmtsiENUliE10_{D1,D2,D5}Ev _ZZ5stmtsiENUliE11_{D1,D2,D5}Ev
// idle _ZZ5stmtsiENUliE12_{D1,D2,D5}Ev _ZZ5stmtsiENUliE13_{D1,D2,D5}Ev
// idle _ZZ5stmtsiENUliE14_{D1,D2,D5}Ev _ZZ5stmtsiENUliE15_{D1,D2,D5}Ev
// idle _ZZ5stmtsiENUliE16_{D1,D2,D5}Ev _ZZ5stmtsiENUliE17_{D1,D2,D5}Ev
// idle _ZZ5stmtsiENUliE18_{D1,D2,D5}Ev _ZZ5stmtsiENUliE19_{D1,D2,D5}Ev
// idle _ZZ5stmtsiENUliE1_{D1,D2,D5}Ev _ZZ5stmtsiENUliE20_{D1,D2,D5}Ev
// idle _ZZ5stmtsiENUliE21_{D1,D2,D5}Ev _ZZ5stmtsiENUliE22_{D1,D2,D5}Ev
// idle _ZZ5stmtsiENUliE23_{D1,D2,D5}Ev _ZZ5stmtsiENUliE2_{D1,D2,D5}Ev
// idle _ZZ5stmtsiENUliE3_{D1,D2,D5}Ev _ZZ5stmtsiENUliE4_{D1,D2,D5}Ev
// idle _ZZ5stmtsiENUliE5_{D1,D2,D5}Ev _ZZ5stmtsiENUliE6_{D1,D2,D5}Ev
// idle _ZZ5stmtsiENUliE7_{D1,D2,D5}Ev _ZZ5stmtsiENUliE8_{D1,D2,D5}Ev
// idle _ZZ5stmtsiENUliE9_{D1,D2,D5}Ev _ZZ5stmtsiENUliE_{D1,D2,D5}Ev
// idle _ZZN1CcviEvENUliE_{D1,D2,D5}Ev _ZZN2TCIcE1nIlEET_S2_ENUlclE_{D1,D2,D5}Ev
// idle _ZZN2TCIiE1mEvENUliE_{D1,D2,D5}Ev _ZZN2TCIiE1sEvENUlDpT_E_{D1,D2,D5}Ev
// idle _ZZNK1C1mEvENUliE_{D1,D2,D5}Ev _ZZZ4discILi0EiEiT0_ENKUlT_E_clIiEEDaS1_ENUliE_{D1,D2,D5}Ev
// idle _ZZZ4discILi1EcEiT0_ENKUlT_E_clIiEEDaS1_ENUliE0_{D1,D2,D5}Ev
// idle _ZZZ4discILi1EcEiT0_ENKUlT_E_clIiEEDaS1_ENUliE_{D1,D2,D5}Ev
// idle _ZZZ4discILi1EiEiT0_ENKUlT_E_clIiEEDaS1_ENUliE0_{D1,D2,D5}Ev
// idle _ZZZ4discILi1EiEiT0_ENKUlT_E_clIiEEDaS1_ENUliE_{D1,D2,D5}Ev
// idle _ZZZ4nestiENKUliE_clEiENUliE_{D1,D2,D5}Ev
// idle _ZZZZ4nestiENKUliE_clEiENKUliE_clEiEN1L{C1,C2,C5}Ev _ZdaPvSt11align_val_t _ZdaPvm
// idle _ZdaPvmSt11align_val_t _ZdlPv _ZdlPvSt11align_val_t _ZdlPvmSt11align_val_t
// idle _ZnamSt11align_val_t _ZnwmSt11align_val_t
// left _Z3retv
// left _Z4callIUliE_EiT_
// left _Z4callIZ18outer_with_defaultiEUliE_EiT_
// left _Z4callIZ4discILi0EiEiT0_EUliE1_EiT_
// left _Z4callIZ4discILi1EcEiT0_EUliE1_EiT_
// left _Z4callIZ4discILi1EiEiT0_EUliE1_EiT_
// left _Z4callIZ5plainvEUliE0_EiT_
// left _Z4callIZ5plainvEUliE_EiT_
// left _Z4callIZ5plainvEUllE_EiT_
// left _Z4callIZL2sivEUliE_EiT_
// left _Z4callIZN12_GLOBAL__N_12aiEvEUliE_EiT_
// left _Z4callIZN1CC4EvEUliE0_EiT_
// left _Z4callIZN1CC4EvEUliE_EiT_
// left _Z4callIZN1CD4EvEUliE_EiT_
// left _Z4callIZZ4discILi0EiEiT0_ENKUlT_E0_clIiEEDaS2_EUliE_EiS2_
// left _Z4callIZZ4discILi1EcEiT0_ENKUlT_E0_clIiEEDaS2_EUliE0_EiS2_
// left _Z4callIZZ4discILi1EcEiT0_ENKUlT_E0_clIiEEDaS2_EUliE_EiS2_
// left _Z4callIZZ4discILi1EiEiT0_ENKUlT_E0_clIiEEDaS2_EUliE0_EiS2_
// left _Z4callIZZ4discILi1EiEiT0_ENKUlT_E0_clIiEEDaS2_EUliE_EiS2_
// left _Z4ret2v
// left _ZNKUliE_clEi
// left _ZZ18outer_with_defaultiENKUliE_clEi
// left _ZZ2csiENKUliE0_clEi
// left _ZZ2unvENKUliE0_clEi
// left _ZZ2unvENKUliE_clEi
// left _ZZ3bndvENKUliE1_clEi
// left _ZZ3bndvENKUliE2_clEi
// left _ZZ3genvENKUlRAT__iE1_clILi3EEEDaS0_
// left _ZZ3genvENKUlT_DpT0_E0_clIiJicEEEDaS_S1_
// left _ZZ3genvENKUlT_iE_clIiEEDaS_i
// left _ZZ3ne2vENKUliE0_clEi
// left _ZZ3reqvENKUlT_E_clIiEEDaS_
// left _ZZ3retvENKUliE_clEi
// left _ZZ4discILi0EiEiT0_ENKUlT_E0_clIiEEDaS1_
// left _ZZ4discILi0EiEiT0_ENKUliE1_clEi
// left _ZZ4discILi1EcEiT0_ENKUlT_E0_clIiEEDaS1_
// left _ZZ4discILi1EcEiT0_ENKUliE1_clEi
// left _ZZ4discILi1EiEiT0_ENKUlT_E0_clIiEEDaS1_
// left _ZZ4discILi1EiEiT0_ENKUliE1_clEi
// left _ZZ4ret2vEN1Q1gEv
// left _ZZ5plainvENKUliE0_clEi
// left _ZZ5plainvENKUliE_clEi
// left _ZZ5plainvENKUllE_clEl
// left _ZZ5trailiENKUliE0_clEi
// left _ZZL2sivENKUliE_clEi
// left _ZZN12_GLOBAL__N_12aiEvENKUliE_clEi
// left _ZZN1CC4EvENKUliE0_clEi
// left _ZZN1CC4EvENKUliE_clEi
// left _ZZN1CD4EvENKUliE_clEi
// left _ZZZ4discILi0EiEiT0_ENKUlT_E0_clIiEEDaS1_ENKUliE_clEi
// left _ZZZ4discILi1EcEiT0_ENKUlT_E0_clIiEEDaS1_ENKUliE0_clEi
// left _ZZZ4discILi1EcEiT0_ENKUlT_E0_clIiEEDaS1_ENKUliE_clEi
// left _ZZZ4discILi1EiEiT0_ENKUlT_E0_clIiEEDaS1_ENKUliE0_clEi
// left _ZZZ4discILi1EiEiT0_ENKUlT_E0_clIiEEDaS1_ENKUliE_clEi
// left _ZZZ4ret2vEN1Q1gEvENKUliE_clEi
