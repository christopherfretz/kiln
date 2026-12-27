// Lambdas in the initializers of variables.
int sink(int);
template <class F> int call(F f) { return f(1); }
struct Pr { int a, b; };
inline int two = call([](int x) { return x; }) + call([](int x) { return x + 1; });
inline Pr br = {call([](int x) { return x; }), call([](int x) { return x + 1; })};
inline auto cap = [m = [](int x) { return x; }](int x) { return m(x); };
inline auto nst = [](int x) { return [](int y) { static int s = sink(1); return y + s; }(x); };
inline auto dfa = [](int x, int y = [](int) { return 1; }(1)) { return x + y; };
inline int dec = decltype([](int) { return 1; }){}(1);
inline int szo = sizeof([](int) { return 1; }) + call([](int x) { return x; });
inline const int cst = call([](int x) { return x; });
inline constexpr auto cxp = [](int x) { return x; };
inline auto gnr = [](auto x) { return x; };
inline auto tpl = []<class T>(T x) { return [](T y) { return y; }(x); };
namespace n { inline auto v = [](int x) { return x; };
    namespace { inline auto w = [](int x) { return x; }; }
inline namespace i { inline auto u = [](int x) { return x; }; } }
extern "C++" { inline auto lk = [](int x) { return x; }; }
int plainv = call([](int x) { return x; }); static int stat = call([](int x) { return x; });
auto extl = [](int x) { return x; };
thread_local int tl = call([](int x) { return x; });
inline thread_local int itl = call([](int x) { return x; });
inline int arr[] = {call([](int x) { return x; }), 2};
int nonin = call([](int x) { return x + 1; });
struct S { static int a, b; static inline int c = call([](int x) { return x; });
    struct N { static int d; }; }; int S::a = call([](int x) { return x; });
    int S::b = call([](int x) { return x; }); int S::N::d = call([](int x) { return x; });
template <class T> struct T1 { static int a; static int b;
    static inline int c = call([](T x) { return 1; });
struct N { static int d; template <class U> static int e; }; template <class U> static int f; };
template <class T> int T1<T>::a = call([](int x) { return x; }) + call([](T x) { return 1; });
template <class T> int T1<T>::b = call([](int x) { return x; });
template <class T> int T1<T>::N::d = call([](int x) { return x; });
template <class T> template <class U> int T1<T>::N::e = call([](int x) { return x; });
template <class T> template <class U> int T1<T>::f = call([](int x) { return x; });
template <class T> int vt = call([](T x) { return 1; });
template <class T> inline auto vl = [](T x) { return x; };
template <> inline int vt<char> = call([](int x) { return 1; });
int use() { cap(1); nst(1); dfa(1); cxp(1); gnr(1); tpl(1); n::v(1); n::w(1); n::u(1); lk(1);
    extl(1); call(n::v); call(cap); call(gnr); vl<int>(1);
return stat + tl + itl + T1<int>::a + T1<char>::a + T1<int>::b
    + T1<int>::c + T1<int>::N::d + T1<int>::N::e<int> + T1<int>::f<int>
    + vt<int> + vt<char> + S::a; }
// idle _ZN1n12_GLOBAL__N_11wMUliE_4_FUNEi _ZN1n12_GLOBAL__N_11wMUliE_{D1,D2}Ev
// idle _ZN1n1i1uMUliE_4_FUNEi _ZN1n1i1uMUliE_{D1,D2,D5}Ev _ZN1n1vMUliE_4_FUNEi
// idle _ZN1n1vMUliE_{C1,C2,C5,D1,D2,D5}Ev _ZN1n1vMUliE_{C1,C2,C5}EOS1_
// idle _ZN1n1vMUliE_{C1,C2,C5}ERKS1_ _ZN2Pr{D1,D2,D5}Ev _ZN2T1IcE1aMUlcE_{D1,D2,D5}Ev
// idle _ZN2T1IcE1aMUliE_{D1,D2,D5}Ev _ZN2T1IcE1bE _ZN2T1IcE1cE _ZN2T1IiE1N1dMUliE_{D1,D2,D5}Ev
// idle _ZN2T1IiE1aMUliE0_{D1,D2,D5}Ev _ZN2T1IiE1aMUliE_{D1,D2,D5}Ev _ZN2T1IiE1bMUliE_{D1,D2,D5}Ev
// idle _ZN2brMUliE0_4_FUNEi _ZN2brMUliE0_{D1,D2,D5}Ev _ZN2brMUliE_4_FUNEi
// idle _ZN2brMUliE_{D1,D2,D5}Ev _ZN2lkMUliE_4_FUNEi _ZN2lkMUliE_{D1,D2,D5}Ev _ZN2tlMUliE_4_FUNEi
// idle _ZN2tlMUliE_{D1,D2}Ev _ZN2vlIiEUliE_4_FUNEi _ZN2vlIiEUliE_{D1,D2,D5}Ev
// idle _ZN2vtIcEUliE_4_FUNEi _ZN2vtIcEUliE_{D1,D2,D5}Ev _ZN2vtIiEUliE_4_FUNEi
// idle _ZN2vtIiEUliE_{D1,D2,D5}Ev _ZN3arrMUliE_4_FUNEi _ZN3arrMUliE_{D1,D2,D5}Ev
// idle _ZN3capMUliE0_{C1,C2,C5}EOS0_ _ZN3capMUliE0_{C1,C2,C5}ERKS0_ _ZN3capMUliE0_{D1,D2,D5}Ev
// idle _ZN3capMUliE_4_FUNEi _ZN3capMUliE_{C1,C2,C5}EOS0_ _ZN3capMUliE_{C1,C2,C5}ERKS0_
// idle _ZN3capMUliE_{D1,D2,D5}Ev _ZN3cstMUliE_4_FUNEi _ZN3cstMUliE_{D1,D2,D5}Ev
// idle _ZN3cxpMUliE_4_FUNEi _ZN3cxpMUliE_{D1,D2,D5}Ev _ZN3decMUliE_4_FUNEi
// idle _ZN3decMUliE_{C1,C2}EOS0_ _ZN3decMUliE_{C1,C2}ERKS0_ _ZN3decMUliE_{C1,C2}Ev
// idle _ZN3gnrMUlT_E_{C1,C2,C5,D1,D2,D5}Ev _ZN3gnrMUlT_E_{C1,C2,C5}EOS1_
// idle _ZN3gnrMUlT_E_{C1,C2,C5}ERKS1_ _ZN3itlMUliE_4_FUNEi _ZN3itlMUliE_{D1,D2,D5}Ev
// idle _ZN3nstMUliE_4_FUNEi _ZN3nstMUliE_{D1,D2,D5}Ev _ZN3szoMUliE0_4_FUNEi
// idle _ZN3szoMUliE0_{D1,D2,D5}Ev _ZN3szoMUliE_4_FUNEi _ZN3szoMUliE_{D1,D2,D5}Ev
// idle _ZN3tplMUlTyT_E_{D1,D2,D5}Ev _ZN3twoMUliE0_4_FUNEi _ZN3twoMUliE0_{D1,D2,D5}Ev
// idle _ZN3twoMUliE_4_FUNEi _ZN3twoMUliE_{D1,D2,D5}Ev _ZN4extlMUliE_4_FUNEi
// idle _ZN4extlMUliE_{D1,D2}Ev _ZN5noninMUliE_4_FUNEi _ZN5noninMUliE_{D1,D2}Ev
// idle _ZN6plainvMUliE_4_FUNEi _ZN6plainvMUliE_{D1,D2}Ev _ZNK1n12_GLOBAL__N_11wMUliE_cvPFiiEEv
// idle _ZNK1n1i1uMUliE_cvPFiiEEv _ZNK1n1vMUliE_cvPFiiEEv _ZNK2brMUliE0_cvPFiiEEv
// idle _ZNK2brMUliE_cvPFiiEEv _ZNK2lkMUliE_cvPFiiEEv _ZNK2tlMUliE_cvPFiiEEv
// idle _ZNK2vlIiEUliE_cvPFiiEEv _ZNK2vtIcEUliE_cvPFiiEEv _ZNK2vtIiEUliE_cvPFiiEEv
// idle _ZNK3arrMUliE_cvPFiiEEv _ZNK3capMUliE_cvPFiiEEv _ZNK3cstMUliE_cvPFiiEEv
// idle _ZNK3cxpMUliE_cvPFiiEEv _ZNK3decMUliE_clEi _ZNK3decMUliE_cvPFiiEEv _ZNK3itlMUliE_cvPFiiEEv
// idle _ZNK3nstMUliE_cvPFiiEEv _ZNK3szoMUliE0_cvPFiiEEv _ZNK3szoMUliE_clEi
// idle _ZNK3szoMUliE_cvPFiiEEv _ZNK3twoMUliE0_cvPFiiEEv _ZNK3twoMUliE_cvPFiiEEv
// idle _ZNK4extlMUliE_cvPFiiEEv _ZNK5noninMUliE_cvPFiiEEv _ZNK6plainvMUliE_cvPFiiEEv
// idle _ZNKL4statMUliE_cvPFiiEEv _ZNL4statMUliE_4_FUNEi _ZNL4statMUliE_{D1,D2}Ev
// idle _ZZNK3nstMUliE_clEiENKUliE_cvPFiiEEv _ZZNK3nstMUliE_clEiENUliE_4_FUNEi
// idle _ZZNK3nstMUliE_clEiENUliE_{D1,D2,D5}Ev _ZZNK3tplMUlTyT_E_clIiEEDaS0_ENKUliE_cvPFiiEEv
// idle _ZZNK3tplMUlTyT_E_clIiEEDaS0_ENUliE_4_FUNEi
// idle _ZZNK3tplMUlTyT_E_clIiEEDaS0_ENUliE_{D1,D2,D5}Ev dec
// left _Z4callIN1S1NUliE2_EEiT_
// left _Z4callIN1SUliE0_EEiT_
// left _Z4callIN1SUliE1_EEiT_
// left _Z4callIN1SUliE_EEiT_
// left _Z4callIN2T1IiE1N1eIiEUliE_EEiT_
// left _Z4callIN2T1IiE1fIiEUliE_EEiT_
// left _Z4callIN2T1IiEUliE3_EEiT_
// left _ZNK1S1NUliE2_clEi
// left _ZNK1SUliE0_clEi
// left _ZNK1SUliE1_clEi
// left _ZNK1SUliE_clEi
// left _ZNK2T1IiE1N1eIiEUliE_clEi
// left _ZNK2T1IiE1fIiEUliE_clEi
// left _ZNK2T1IiEUliE3_clEi
// left _ZNK3dfaMUliE_clEi
// left _ZNK3dfaMUliiE_clEii
