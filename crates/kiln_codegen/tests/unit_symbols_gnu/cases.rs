//! The programs of the forms.

use super::Form;

pub(super) const FORMS: &[Form] = &[
    Form {
        name: "constraints",
        src: r#"
namespace std { template <class T> concept integral = requires(T t) { t % t; }; template <class T, class U> concept conv = requires(T t, U u) { u = t; }; }
int sink(int);
namespace n { struct H { int v; };
template <class T> requires std::integral<T> T head(T t) { return t; }
template <class T> T trail(T t) requires std::integral<T> { return t; }
template <class T> requires (sizeof(T) > 1) T both(T t, T* p) requires (sizeof(T) < 100) { return t; }
template <std::integral T> T cparm(T t) { return t; }
template <std::conv<long> T, class U> requires std::integral<U> U cparg(const T* t, U u) { return u; }
void abbr(std::integral auto x) { sink(x); }
int abbr2(std::integral auto x, std::conv<int> auto* y, auto z) { return x; }
template <class T> int mixed(T t, std::integral auto x) { return x; }
template <class T> std::integral auto ret(T t) { return t; }
template <class T> std::integral decltype(auto) dret(T t) { return t; }
std::integral auto plain(H h) { return h.v; }
template <class T> requires requires(T t) { t.v; } int rexp(T t) { return t.v; }
template <class T> void over(T) requires (sizeof(T) == 4) { sink(1); }
inline H operator+(H a, std::integral auto b) { return a; }
template <class T> requires std::integral<T> int stat(T t) { static int x = sink(1); static H h{sink(2)}; return x + h.v; }
template <class T> struct A { T v; A() requires std::integral<T> {} A(int) {} template <std::integral U> A(U, int) {} ~A() requires (sizeof(T) > 1) {} ~A() {} 
  T m() requires std::integral<T> { return v; } T k() const requires (sizeof(T) > 2) { return v; } static int s(T t) requires std::integral<T> { static int q = sink(3); return q; }
  A& operator=(const A&) requires std::integral<T> { return *this; }
  friend int fr1(A a) requires std::integral<T> { return 1; }
  template <class U> friend int fr2(A a, U u) requires std::integral<U> { return 2; }
  template <class U> requires std::integral<T> friend int fr3(A a, U u) { return 3; }
  friend bool operator==(A a, A b) requires (sizeof(T) > 1) { return true; }
  friend int fr4(A a) requires std::integral<T> { static int z = sink(4); return z; } };
template <std::integral T> struct C { int f() { return 1; } int g(C*) requires (sizeof(T) > 1) { return 2; } static int cv; }; template <std::integral T> int C<T>::cv = sink(5);
template <class T> requires std::integral<T> int cvt = sink(6);
template <class T> int cret(C<T>* c) requires std::integral<T> { return 1; }
struct P { template <class T> requires std::integral<T> int pm(T t) { return t; } int pa(std::integral auto t) { return t; } template <class T> requires std::integral<T> P(T t) {} friend int pf(P p, std::integral auto t) { return t; } };
}
namespace { int anon(std::integral auto x) { return x; } }
static int stt(std::integral auto x) { return x; }
template <> int n::stat<short>(short) { return 7; }
template int n::stat<char>(char);
int use(n::H h) { n::A<int> a, b(1), c(2, 3); int (*p)(int) = nullptr; const int* q = nullptr; n::abbr(1); n::over(1); n::C<int> ci; a = b; n::P pp(1);
 return n::head(1) + n::trail(2L) + n::both(1, &h.v) + n::cparm('a') + n::cparg((int*)q, 1) + n::abbr2(1, &h.v, 2L) + n::mixed(h, 1) + n::ret(1) + n::dret(1) + n::plain(h) + n::rexp(h) + (h + 1).v + n::stat(1) + a.m() + a.k() + a.s(1) + fr1(a) + fr2(a, 1) + fr3(a, 1) + (a == b) + fr4(a) + ci.f() + ci.g(&ci) + n::C<int>::cv + n::cvt<int> + n::cret(&ci) + pp.pm(1) + pp.pa(1L) + pf(pp, 1) + anon(1) + stt(1); }
"#,
        idle: &["_ZN1n1AIiED1Ev", "_ZN1n1AIiED2Ev", "_ZN1n1AIiED5Ev"],
        kept: &[
            (
                &[14, 16],
                &[
                    "_Z3sttITkSt8integraliEiT_",
                    "_ZGVN1n1CIiE2cvE",
                    "_ZGVN1n3cvtIiEE",
                    "_ZGVZN1n1AIiE1sEiQ8integralIT_EE1q",
                    "_ZGVZN1n1AIiEF3fr4ES1_Q8integralIT_EE1z",
                    "_ZGVZN1n4statIcEEiT_E1h",
                    "_ZGVZN1n4statIcEEiT_E1x",
                    "_ZGVZN1n4statIiEEiT_E1h",
                    "_ZGVZN1n4statIiEEiT_E1x",
                    "_ZN1n1AIiE1mEvQ8integralIT_E",
                    "_ZN1n1AIiE1sEiQ8integralIT_E",
                    "_ZN1n1AIiEC1EvQ8integralIT_E",
                    "_ZN1n1AIiEC1IiEET_i",
                    "_ZN1n1AIiEC2EvQ8integralIT_E",
                    "_ZN1n1AIiEC2IiEET_i",
                    "_ZN1n1AIiEC5EvQ8integralIT_E",
                    "_ZN1n1AIiEC5IiEET_i",
                    "_ZN1n1AIiED1EvQgtstT_Li1E",
                    "_ZN1n1AIiED2EvQgtstT_Li1E",
                    "_ZN1n1AIiED5EvQgtstT_Li1E",
                    "_ZN1n1AIiEF3fr1ES1_Q8integralIT_E",
                    "_ZN1n1AIiEF3fr3IiEEiS1_T_",
                    "_ZN1n1AIiEF3fr4ES1_Q8integralIT_E",
                    "_ZN1n1AIiEFeqES1_S1_QgtstT_Li1E",
                    "_ZN1n1AIiEaSERKS1_Q8integralIT_E",
                    "_ZN1n1CIiE1fEv",
                    "_ZN1n1CIiE1gEPS1_QgtstT_Li1E",
                    "_ZN1n1CIiE2cvE",
                    "_ZN1n1P2paIlEEiT_",
                    "_ZN1n1P2pmIiEEiT_",
                    "_ZN1n1PC1IiEET_",
                    "_ZN1n1PC2IiEET_",
                    "_ZN1n1PC5IiEET_",
                    "_ZN1n2pfIiEEiNS_1PET_",
                    "_ZN1n3cvtIiEE",
                    "_ZN1n3fr2IiEEiNS_1AIiEET_Q8integralITL0__E",
                    "_ZN1n3retIiEEDaT_",
                    "_ZN1n4abbrIiEEvT_",
                    "_ZN1n4bothIiEET_S1_PS1_QltstS1_Li100E",
                    "_ZN1n4cretIiEEiPNS_1CIT_EEQ8integralIS2_E",
                    "_ZN1n4dretIiEEDcT_",
                    "_ZN1n4headIiEET_S1_",
                    "_ZN1n4overIiEEvT_QeqstS1_Li4E",
                    "_ZN1n4rexpINS_1HEEEiT_",
                    "_ZN1n4statIcEEiT_",
                    "_ZN1n4statIiEEiT_",
                    "_ZN1n4statIsEEiT_",
                    "_ZN1n5abbr2IiilEEiT_PT0_T1_",
                    "_ZN1n5cpargIiiEET0_PKT_S1_",
                    "_ZN1n5cparmIcEET_S1_",
                    "_ZN1n5mixedINS_1HEiEEiT_T0_",
                    "_ZN1n5trailIlEET_S1_Q8integralIS1_E",
                    "_ZN1nplIiEENS_1HES1_T_",
                    "_ZNK1n1AIiE1kEvQgtstT_Li2E",
                    "_ZZN1n1AIiE1sEiQ8integralIT_EE1q",
                    "_ZZN1n1AIiEF3fr4ES1_Q8integralIT_EE1z",
                    "_ZZN1n4statIcEEiT_E1h",
                    "_ZZN1n4statIcEEiT_E1x",
                    "_ZZN1n4statIiEEiT_E1h",
                    "_ZZN1n4statIiEEiT_E1x",
                ],
            ),
            (&[14], &["_ZN12_GLOBAL__N_14anonIiEEiT_"]),
            (&[16], &["_ZN12_GLOBAL__N_1L4anonIiEEiT_"]),
        ],
    },
    Form {
        name: "closures of functions",
        src: r#"
int sink(int);
template <class F> int apply(F f) { return f(1); }
template <class F> int apply2(int, F f) { return f(1); }
#define M(x) apply([](int z) { return z; })
struct Q { Q(int); int v; };
int cap() { return apply([x = apply([](int z){return z;})](int z) { return z + x; }) + apply([](int z){return z;}); }
int par() { return apply([](int z, int k = apply([](int z){return z;})) { return z + k; }) + apply([](int z){return z;}); }
int tret() { return apply([](int z) -> decltype([](int z){return z;}(1)) { return z; }) + apply([](int z){return z;}); }
int szo() { return sizeof([](int z){return z;}) + apply([](int z){return z;}); }
int dcl() { decltype([](int z){return z;}) q; return apply(q) + apply([](int z){return z;}); }
int noex() { return noexcept(apply([](int z){return z;})) + apply([](int z){return z;}); }
int disc() { if constexpr (false) { apply([](int z){return z;}); } return apply([](int z){return z;}); }
int tent() { Q q(apply([](int z){return z;})); Q(r)(apply([](int z){return z;})); (void)(apply([](int z){return z;})); if (Q w = apply([](int z){return z;}); w.v) return 1; for (int i = apply([](int z){return z;}); i < apply([](int z){return z;}); i += apply([](int z){return z;})) ; return q.v; }
int tmpl() { return apply<int(*)(int)>([](int z){return z;}) + (apply)([](int z){return z;}) + (1 < apply([](int z){return z;})); }
int mac() { return M(1) + M(2) + apply([](int z){return z;}); }
int braces() { int a[] = { apply([](int z){return z;}), apply([](int z){return z;}) }; Q q{apply([](int z){return z;})}; auto [u] = Q{apply([](int z){return z;})}; return a[0]; }
int locc() { struct L { int g() { return apply([](int z){return z;}); } int m = apply([](int z){return z;}); }; L l; auto f = [](int z){return z;}; return l.g() + apply(f) + apply([](int z){return z;}); }
int nest() { auto a = [](int z){ auto b = [](int z){ return z; }; return apply(b) + apply([](int z){return z;}); }; return a(1) + apply([](int z){return z;}); }
int cst() { return apply([](const int& z) mutable { return z; }) + apply([](const int z) { return z; }) + apply([](int z) noexcept { return z; }) + apply([](int z) -> int { return z; }) + apply([](long z) { return 1; }) + apply([](int z, ...) { return z; }) + apply([](auto z) { return 1; }) + apply([](auto... z) { return 1; }); }
int stat() { static int s = apply([](int z){return z;}); static auto l = [](int z){return z;}; const auto c = [](int z){return z;}; constexpr auto k = [](int z){return z;}; return s + l(1) + c(1) + k(1) + apply(l) + apply(c) + apply(k); }
int stat2() { static auto l = [](int z){ static int q = sink(1); return q; }; return l(1) + apply([](int z){static int q = sink(2); return q;}); }
int swi(int x) { switch (x) { case 1: return apply([](int z){return z;}); default: ; } while (apply([](int z){return z;})) break; do { } while (apply([](int z){return z;})); try { apply([](int z){return z;}); } catch (int) { apply([](int z){return z;}); } return x ? apply([](int z){return z;}) : apply([](int z){return z;}); }
extern "C" int cfun() { return apply([](int z){return z;}); }
int main() { return apply([](int z){return z;}); }
namespace a { namespace { struct H {}; int inn(H) { return apply([](int z){return z;}); } } static int st(H h) { return inn(h) + apply([](int z){return z;}); } }
int useA() { return a::st({}); }
"#,
        idle: &[
            "_Z5applyIZ4discvEUliE_EiT_",
            "_Z5applyIZ4noexvEUliE_EiT_",
            "_ZN1QC2Ei",
            "_ZZ3szovENKUliE_clEi",
            "_ZZ4discvENKUliE_clEi",
            "_ZZ4noexvENKUliE_clEi",
            "_ZZ4tretvENKUliE_clEi",
        ],
        kept: &[
            (
                &[13, 14, 16],
                &[
                    "_Z5applyIPFiiEEiT_",
                    "_Z5applyIZ3cstvEUlDpT_E_EiT_",
                    "_Z5applyIZ3parvEUliE0_EiT_",
                    "_Z5applyIZ3parvEUliE_EiT_",
                    "_Z5applyIZ3parvEUliiE_EiT_",
                    "_Z5applyIZ4loccvEN1L1mMUliE_EEiT_",
                    "_Z5applyIZZ4loccvEN1L1gEvEUliE_EiT_",
                    "_ZN1aL2stENS_12_GLOBAL__N_11HE",
                    "_ZZ3cstvENKUlDpT_E_clIJiEEEDaS0_",
                    "_ZZ3parvENKUliE0_clEi",
                    "_ZZ3parvENKUliE_clEi",
                    "_ZZ3parvENKUliiE_clEii",
                    "_ZZ4loccvEN1L1gEv",
                    "_ZZ4loccvEN1LC1Ev",
                    "_ZZ4loccvEN1LC2Ev",
                    "_ZZ4loccvENK1L1mMUliE_clEi",
                    "_ZZZ4loccvEN1L1gEvENKUliE_clEi",
                ],
            ),
            (&[13, 14], &["_ZN1a12_GLOBAL__N_13innENS0_1HE"]),
            (
                &[16],
                &[
                    "_Z5applyIZN1a12_GLOBAL__N_1L3innENS1_1HEEUliE_EiT_",
                    "_Z5applyIZN1aL2stENS0_12_GLOBAL__N_11HEEUliE_EiT_",
                    "_ZN1a12_GLOBAL__N_1L3innENS0_1HE",
                    "_ZZN1a12_GLOBAL__N_1L3innENS0_1HEENKUliE_clEi",
                    "_ZZN1aL2stENS_12_GLOBAL__N_11HEENKUliE_clEi",
                ],
            ),
        ],
    },
    Form {
        name: "closures of functions, variations",
        src: r#"
int sink(int);
template <class F> int apply(F f) { return f(1); }
struct Any { template <class T> operator T() const; };
template <class F, class N> int pin(F f, N*) { return f(Any()); }
struct K1 { int v[1]; }; struct K2 { int v[2]; }; struct K3 { int v[3]; }; struct K4 { int v[4]; }; struct K5 { int v[5]; }; struct K6 { int v[6]; }; struct K7 { int v[7]; }; struct K8 { int v[8]; }; struct K9 { int v[9]; };
#define P(N) pin([](int z) { return z; }, (K##N*)nullptr)
struct Base { int b; Base(int x) : b(x) {} };
// a lambda-expression in a pack expansion makes several closure types
template <class... T> int packs(T... t) { return (P(1) + ... + pin([](T* z) { return 1; }, &t)) + P(2); }
template <class... T> int packi(T... t) { int a[] = { pin([t](int z) { return z; }, &t)... }; return a[0] + P(3); }
int up() { K4 a; K5 b; return packs(a, b) + packi(a, b); }
// nested generic lambdas
int gen() { auto g = [](auto x) { auto h = [](int z) { return z; }; auto k = [](decltype(x) z) { return 1; }; return pin(h, &x) + pin(k, &x) + P(1); }; K3 c; K4 d; return g(c) + g(d) + P(2); }
// branches
template <class T> int cexp(T t) { int r = 0; if constexpr (sizeof(T) == 4) { r += P(1); } else { r += P(2); } if constexpr (sizeof(T) != 4) r += P(3); r += P(4); return r + (sizeof(P(5)) > 1 ? P(6) : P(7)); }
int uc() { K1 a; K2 b; return cexp(a) + cexp(b); }
// operators, conversions, static members, friends
struct Op { int operator()(int z) { return P(1) + P(2); } operator int() { return P(3); } static int st() { return P(4); } int c() const { return P(5); } int v() volatile { return P(6); } int r() && { return P(7); } friend int fr(Op) { return P(8); } int operator[](int) { return P(9); } };
int uo() { Op o; const Op co{}; volatile Op vo; return o(1) + int(o) + Op::st() + co.c() + vo.v() + Op().r() + fr(o) + o[1]; }
// constructors: bases, members, delegation, try blocks, default member initializers used in several
struct Ct : Base { int m = P(1); int n; Ct() : Base(P(2)), n(P(3)) { P(4); } Ct(int) : Ct() { P(5); } Ct(long) try : Base(P(6)), n(P(7)) { P(8); } catch (...) { P(9); } template <class T> Ct(T, T) : Base(P(1)), n(P(2)) { P(3); } Ct(const Ct&) = default; ~Ct() noexcept(false) { P(5); struct L { int f() { return P(6); } }; static int s = P(7); } };
int uct() { Ct a, b(1), c(1L), d(K1{}.v, K1{}.v), e(a); return a.m; }
struct Vb : virtual Base { Vb() : Base(P(1)) { P(2); static K3 k; static int g = sink(2); [] { static int inner = sink(1); return inner; }(); } virtual ~Vb() { P(3); } }; int uvb() { Vb v; return v.b; }
template <class T> struct Tc : Base { Tc() : Base(P(1)) { P(2); if constexpr (sizeof(T) == 4) P(3); P(4); static int s = sink(1); } ~Tc() { P(5); } template <class U> void m(U* u) { pin([](U* z) { return 1; }, u); } }; int utc() { Tc<K1> a; Tc<K2> b; return a.b; }
// loops, captures, statement expressions, new, throw
int misc(int n) { int* p = new int[P(1)]; auto t = [n, p, q = P(2)](int z) mutable { return z + n + *p + q; }; int s = ({ P(3); }); int a[2] = { P(4), P(5) }; for (int x : a) s += P(6); if (n) throw P(7); return s + pin(t, (K8*)nullptr) + pin([&](int z) { return pin([&](int y) { return y + n; }, (K9*)nullptr); }, (K1*)nullptr); }
// signatures that differ in what does not count
struct S { int v; }; enum E { e }; enum class Ec { a };
template <class F, class N> int hold(F f, N*) { return sizeof(f); }
int sigs() { S s{1}; return hold([](S) { return 1; }, &s) + hold([](S&) { return 1; }, &s) + hold([](const S&) { return 1; }, &s) + hold([](S*) { return 1; }, &s) + hold([](const S) { return 2; }, &s) + hold([](S&&) { return 3; }, &s) + hold([]() { return 3; }, &s) + hold([](S, S) { return 3; }, &s) + hold([](E) { return 3; }, &s) + hold([](Ec, unsigned) { return 3; }, &s) + hold([](void*) noexcept { return 3; }, &s) + hold([]{ return 4; }, &s); }
"#,
        idle: &[
            "_ZN2CtC1ERKS_",
            "_ZN2CtC2ERKS_",
            "_ZN2CtC5ERKS_",
            "_ZN2VbC2Ev",
            "_ZN2VbD2Ev",
            "_ZZ4sigsvENKUl1EE_clES_",
            "_ZZ4sigsvENKUl1SE0_clES_",
            "_ZZ4sigsvENKUl1SE_clES_",
            "_ZZ4sigsvENKUl1SS_E_clES_S_",
            "_ZZ4sigsvENKUl2EcjE_clES_j",
            "_ZZ4sigsvENKUlO1SE_clES0_",
            "_ZZ4sigsvENKUlP1SE_clES0_",
            "_ZZ4sigsvENKUlPvE_clES_",
            "_ZZ4sigsvENKUlR1SE_clES0_",
            "_ZZ4sigsvENKUlRK1SE_clES1_",
            "_ZZ4sigsvENKUlvE0_clEv",
            "_ZZ4sigsvENKUlvE_clEv",
            "_ZZN2VbC4EvE1k",
        ],
        kept: &[(
            &[13, 14, 16],
            &[
                "_Z3pinIZ2fr2OpEUliE_2K8EiT_PT0_",
                "_Z3pinIZ4cexpI2K1EiT_EUliE0_2K4EiS2_PT0_",
                "_Z3pinIZ4cexpI2K1EiT_EUliE2_2K6EiS2_PT0_",
                "_Z3pinIZ4cexpI2K1EiT_EUliE_S1_EiS2_PT0_",
                "_Z3pinIZ4cexpI2K2EiT_EUliE0_2K3EiS2_PT0_",
                "_Z3pinIZ4cexpI2K2EiT_EUliE1_2K4EiS2_PT0_",
                "_Z3pinIZ4cexpI2K2EiT_EUliE3_2K6EiS2_PT0_",
                "_Z3pinIZ4cexpI2K2EiT_EUliE_S1_EiS2_PT0_",
                "_Z3pinIZ5packiIJ2K42K5EEiDpT_EUliE0_S2_EiT_PT0_",
                "_Z3pinIZ5packiIJ2K42K5EEiDpT_EUliE1_2K3EiT_PT0_",
                "_Z3pinIZ5packiIJ2K42K5EEiDpT_EUliE_S1_EiT_PT0_",
                "_Z3pinIZ5packsIJ2K42K5EEiDpT_EUlPS1_E_S1_EiT_PT0_",
                "_Z3pinIZ5packsIJ2K42K5EEiDpT_EUlPS2_E_S2_EiT_PT0_",
                "_Z3pinIZ5packsIJ2K42K5EEiDpT_EUliE0_2K2EiT_PT0_",
                "_Z3pinIZ5packsIJ2K42K5EEiDpT_EUliE_2K1EiT_PT0_",
                "_Z3pinIZN2Op2stEvEUliE_2K4EiT_PT0_",
                "_Z3pinIZN2OpclEiEUliE0_2K2EiT_PT0_",
                "_Z3pinIZN2OpclEiEUliE_2K1EiT_PT0_",
                "_Z3pinIZN2OpcviEvEUliE_2K3EiT_PT0_",
                "_Z3pinIZN2OpixEiEUliE_2K9EiT_PT0_",
                "_Z3pinIZNK2Op1cEvEUliE_2K5EiT_PT0_",
                "_Z3pinIZNO2Op1rEvEUliE_2K7EiT_PT0_",
                "_Z3pinIZNV2Op1vEvEUliE_2K6EiT_PT0_",
                "_Z5packiIJ2K42K5EEiDpT_",
                "_Z5packsIJ2K42K5EEiDpT_",
                "_ZN2OpcviEv",
                "_ZNK3AnycvT_I2K3EEv",
                "_ZNK3AnycvT_I2K4EEv",
                "_ZNK3AnycvT_IP2K4EEv",
                "_ZNK3AnycvT_IP2K5EEv",
                "_ZNK3AnycvT_IiEEv",
                "_ZZ2fr2OpENKUliE_clEi",
                "_ZZ4cexpI2K1EiT_ENKUliE0_clEi",
                "_ZZ4cexpI2K1EiT_ENKUliE2_clEi",
                "_ZZ4cexpI2K1EiT_ENKUliE_clEi",
                "_ZZ4cexpI2K2EiT_ENKUliE0_clEi",
                "_ZZ4cexpI2K2EiT_ENKUliE1_clEi",
                "_ZZ4cexpI2K2EiT_ENKUliE3_clEi",
                "_ZZ4cexpI2K2EiT_ENKUliE_clEi",
                "_ZZ5packiIJ2K42K5EEiDpT_ENKUliE0_clEi",
                "_ZZ5packiIJ2K42K5EEiDpT_ENKUliE1_clEi",
                "_ZZ5packiIJ2K42K5EEiDpT_ENKUliE_clEi",
                "_ZZ5packsIJ2K42K5EEiDpT_ENKUlPS0_E_clES4_",
                "_ZZ5packsIJ2K42K5EEiDpT_ENKUlPS1_E_clES4_",
                "_ZZ5packsIJ2K42K5EEiDpT_ENKUliE0_clEi",
                "_ZZ5packsIJ2K42K5EEiDpT_ENKUliE_clEi",
                "_ZZN2Op2stEvENKUliE_clEi",
                "_ZZN2OpclEiENKUliE0_clEi",
                "_ZZN2OpclEiENKUliE_clEi",
                "_ZZN2OpcviEvENKUliE_clEi",
                "_ZZN2OpixEiENKUliE_clEi",
                "_ZZNK2Op1cEvENKUliE_clEi",
                "_ZZNO2Op1rEvENKUliE_clEi",
                "_ZZNV2Op1vEvENKUliE_clEi",
            ],
        )],
    },
    Form {
        name: "closures of initializers",
        src: r#"
int sink(int);
struct Any { template<class T> operator T() const; };
template <class F> int apply(F f) { return f(1); }
template <class F> int applz(F f, F* g) { return f(nullptr); }
template <class F, class T> int both(F f, T t) { return sizeof(f) + sizeof(t); }
template <class F> int apply2(F f) { return f(nullptr); }
struct Tag { int v; };
template <class T> struct Fn { template <class F> Fn(F f) : v(f(T{})) {} int v; T* t = nullptr; };
namespace nn { struct In { int k; };
// default member initializers
struct Plain { int a = apply([](int z) { return z; }); int b = apply([](int z) { return z; }) + apply([](int z) { return z + 1; }); int c = both([](In i) { return 1; }, In{}); In d = {apply2([](In* z) { return z ? 1 : 0; })}; };
template <class T> struct Tm { int a = apply([](int z) { return z; }); int b = apply([](int z) { return z; }) + apply([](int z) { return z + 1; }); int c = both([](T* i) { return 1; }, (T*)nullptr);
  Fn<T> f = [](T t) { return sizeof(t); }; Fn<In> g = [](In t) { return sizeof(t); }; Tm* self = nullptr; int h = both([](Tm*, T) { return 1; }, (Tm*)nullptr);
  struct Nest { int q = apply([](int z) { return z; }); int r = both([](Nest*) { return 1; }, (Nest*)nullptr); };
  template <class U> struct NT { int q = both([](U*, T*) { return 1; }, (U*)nullptr); }; };
}

int use1() { nn::Plain p; nn::Tm<char> t; nn::Tm<nn::In> u; nn::Tm<char>::Nest n; nn::Tm<char>::NT<nn::In> k; return p.a + t.a + u.a + n.q + k.q; }
// variables
int g1 = apply([](int z) { return z; });
int g2 = apply([](int z) { return z; }) + apply([](int z) { return z + 1; });
static int s1 = apply([](int z) { return z; }); int us1() { return s1; }
const int c1 = apply([](int z) { return z; }); int uc1() { return c1; }
auto gl = [](int z) { return z; }; static auto sl = [](int z) { return z; }; const auto cl = [](int z) { return z; }; constexpr auto kl = [](int z) { return z; }; inline auto il = [](int z) { return z; };
int uses() { return apply(gl) + apply(sl) + apply(cl) + apply(kl) + apply(il) + gl(1) + sl(1) + cl(1); }
nn::In gi = { both([](nn::In*) { return 1; }, (nn::In*)nullptr) };
namespace nn { int g3 = both([](In*) { return 1; }, (In*)nullptr); static int g4 = both([](In*) { return 1; }, (In*)nullptr); int ug4() { return g4; } }
namespace { int g5 = apply([](int z) { return z; }); } int ug5() { return g5; }
struct St { static int m; static int n; static inline int o = apply([](int z) { return z; }); }; int St::m = apply([](int z) { return z; }); int St::n = both([](St*) { return 1; }, (St*)nullptr) + apply([](int z) { return z; });
template <class T> struct Sm { static int m; static inline int o = apply([](int z) { return z; }); }; template <class T> int Sm<T>::m = both([](T*) { return 1; }, (Sm*)nullptr);
template <class T> int vt = both([](T*) { return 1; }, (T*)nullptr); template <class T> static int svt = both([](T*) { return 1; }, (T*)nullptr); template <class T> inline auto ivt = [](T*) { return 1; };
int useb() { return Sm<nn::In>::m + Sm<nn::In>::o + vt<nn::In> + svt<nn::In> + apply2(ivt<nn::In>); }
"#,
        idle: &[
            "_Z3ivtIN2nn2InEE",
            "_Z4sinki",
            "_ZNK2giMUlPN2nn2InEE_clES2_",
            "_ZNK2nn2TmINS_2InEE1cMUlPS1_E_clES4_",
            "_ZNK2nn2TmINS_2InEE1hMUlPS2_S1_E_clES4_S1_",
            "_ZNK2nn2TmIcE1cMUlPcE_clES3_",
            "_ZNK2nn2TmIcE1hMUlPS1_cE_clES3_c",
            "_ZNK2nn2TmIcE2NTINS_2InEE1qMUlPS3_PcE_clES6_S7_",
            "_ZNK2nn2TmIcE4Nest1rMUlPS2_E_clES4_",
            "_ZNK2nn2g3MUlPNS_2InEE_clES2_",
            "_ZNK2nn5Plain1cMUlNS_2InEE_clES2_",
            "_ZNK2nnL2g4MUlPNS_2InEE_clES2_",
            "_ZNK2vtIN2nn2InEEUlPS1_E_clES3_",
            "_ZNKL3svtIN2nn2InEEUlPS1_E_clES3_",
            "il",
        ],
        kept: &[
            (
                &[13, 14, 16],
                &[
                    "_Z4bothIN2SmIN2nn2InEE1mMUlPS2_E_EPS3_EiT_T0_",
                    "_Z4bothIN2StUlPS0_E_ES1_EiT_T0_",
                    "_Z5applyIN2StUliE0_EEiT_",
                    "_Z5applyIN2StUliE_EEiT_",
                    "_ZL2c1",
                    "_ZL2cl",
                    "_ZL2kl",
                    "_ZL2s1",
                    "_ZL2sl",
                    "_ZN2nnL2g4E",
                    "_ZNK2StUliE0_clEi",
                    "_ZNK2StUliE_clEi",
                ],
            ),
            (
                &[13, 14],
                &[
                    "_Z5applyIN2SmIN2nn2InEEUliE3_EEiT_",
                    "_Z5applyIN2StUliE1_EEiT_",
                    "_ZN12_GLOBAL__N_12g5E",
                    "_ZNK2SmIN2nn2InEEUliE3_clEi",
                    "_ZNK2StUliE1_clEi",
                ],
            ),
            (
                &[16],
                &[
                    "_Z5applyIN12_GLOBAL__N_1L2g5MUliE_EEiT_",
                    "_Z5applyIN2SmIN2nn2InEE1oMUliE_EEiT_",
                    "_Z5applyIN2St1oMUliE_EEiT_",
                    "_ZN12_GLOBAL__N_1L2g5E",
                    "_ZNK12_GLOBAL__N_1L2g5MUliE_clEi",
                    "_ZNK2SmIN2nn2InEE1oMUliE_clEi",
                    "_ZNK2St1oMUliE_clEi",
                ],
            ),
        ],
    },
    Form {
        name: "closures of initializers, variations",
        src: r#"
int sink(int);
struct Any { template <class T> operator T() const; };
template <class F, class N> int pin(F f, N*) { return f(Any()); }
struct K1 { int v[1]; }; struct K2 { int v[2]; }; struct K3 { int v[3]; }; struct K4 { int v[4]; }; struct K5 { int v[5]; }; struct K6 { int v[6]; }; struct K7 { int v[7]; }; struct K8 { int v[8]; }; struct K9 { int v[9]; };
#define P(N) pin([](int z) { return z; }, (K##N*)nullptr)
template <class R, class A> struct Fn { template <class F> Fn(F f) : v(sizeof(f)) { call = +[](A a) { return F(*(F*)nullptr)(a); }; } int v; R (*call)(A); };
// default member initializers
namespace n { struct In { int k; };
struct A { int a = P(1); In b{P(2)}; int c[2] = {P(3), P(4)}; Fn<int, In*> f = [](In* i) { return i->k; }; int d = pin([](int z) { return P(5) + P(6); }, (K7*)nullptr); int bf : 4 = P(8); const int k = P(9); In* np = new In{P(1)}; A() {} A(int) {} };
union U { int a = P(1); long b; U() {} }; struct An { union { int x = P(2); long y; }; struct { int z = P(3); }; An() {} };
template <class T> struct T1 { int a = P(1) + P(2); Fn<T, T*> f = [](T* t) { return *t; }; Fn<T, int> g = [this](int) { return T(); }; T1* s = nullptr; struct N { int q = P(3); struct M { int r = P(4); }; }; template <class V> struct W { int w = P(5) + pin([](V*) { return 1; }, (T*)nullptr); W() {} }; T1() {} T1(int); };
template <class T> T1<T>::T1(int) {}
template <class T> struct T1<T*> { int a = P(6); }; template <> struct T1<char> { int a = P(7); };
}
struct Outer { struct In { int b = P(1); int c = P(2); }; In i; int o = P(3); static int make() { struct Lc { int l = P(4); }; return Lc().l; } };
struct Deriv : n::A { int dd = P(1); using A::A; }; struct Agg { int x = P(2); int y = P(3); }; class Priv { int p = P(4); public: int g() { return p; } };
static struct { int un = P(5); } unn; typedef struct { int td = P(6); } Td;
namespace { struct Hid { int h = P(1); }; } struct Fin final { int h = P(2); };
int use() { n::A a, a2(1); n::U u; n::An an; n::T1<int> t, t2(1); n::T1<int>::N tn; n::T1<int>::N::M tm; n::T1<int>::W<K1> w; n::T1<n::In> ti; n::T1<int*> tp; n::T1<char> tc; Outer o; Deriv d(1); Agg g{.y = 1}, g2{}; Priv p; Td td; Hid h; Fin f; return Outer::make() + p.g() + unn.un + td.td + h.h + f.h; }
// variables
int v1 = P(1) + P(2); static int v2 = P(1); const int v3 = P(2); extern const int v4 = P(3); thread_local int v5 = P(4); static thread_local int v6 = P(5); inline int v7 = P(6); constinit int v8 = sizeof([](int z) { return z; }); int v9[2] = {P(7), P(8)}; int& v10 = *new int(P(9)); volatile int v11 = P(1);
extern "C" { int v12 = P(2); static int v13 = P(3); } int v14(P(4)), v15{P(5)}; auto v16 = [a = P(6)](int z) { return a; }; auto v17 = [](int z) { return P(7) + P(8); }; extern int v18; int v18 = P(9);
n::In v19 = {P(1)}; auto [v20] = n::In{P(2)}; int v21 = [] { static int s = sink(1); return s + P(3); }(); int v22 = P(4), v23 = P(5) + v22; decltype([](int z) { return z; }) v24;
namespace n { int w1 = P(1); static int w2 = P(2); const int w3 = P(3); inline int w4 = P(4); namespace m { int w5 = P(5); static const int w6 = P(6); } inline namespace i { int w7 = P(7); } extern int w8; auto w9 = [](In* i) { return [](In* j) { return 1; }(i); }; } int n::w8 = P(8);
namespace { int x1 = P(1); static int x2 = P(2); const int x3 = P(3); } namespace n { namespace { int x4 = P(4); } }
struct St { static int s1; static const int s2; static inline int s3 = P(3); static inline auto s4 = [](int z) { return z; }; }; int St::s1 = P(1); const int St::s2 = P(2);
template <class T> int t1 = P(1); template <class T> static int t2 = P(2); template <class T> const int t3 = P(3); template <class T> inline auto t4 = [](T* p) { return P(4) + sizeof(p); }; template <class T> int t1<T*> = P(5); template <> int t1<char> = P(6); namespace n { template <class T, class U> int t5 = pin([](T*) { return 1; }, (U*)nullptr); template <class T> static int t6 = P(7) + P(8); }
int us() { return v2 + v3 + v6 + v7 + v13 + v16(1) + v17(1) + v24(1) + n::w2 + n::w3 + n::w4 + n::m::w6 + n::w9(nullptr) + x1 + x2 + x3 + n::x4 + St::s3 + St::s4(1) + t1<int> + t2<int> + t3<int> + t4<int>(nullptr) + t1<int*> + t1<char> + n::t5<int, K1> + n::t6<K1> + v20; }
"#,
        idle: &[
            "_ZGV2t3IiE",
            "_ZN1n2T1INS_2InEEC1Ei",
            "_ZN1n2T1INS_2InEEC2Ei",
            "_ZN1n2T1INS_2InEEC5Ei",
            "_ZNK2v8MUliE_clEi",
            "_ZTW2v5",
        ],
        kept: &[
            (
                &[13, 14, 16],
                &[
                    "_Z3pinIN12_GLOBAL__N_1L2x2MUliE_E2K2EiT_PT0_",
                    "_Z3pinIN12_GLOBAL__N_1L2x3MUliE_E2K3EiT_PT0_",
                    "_Z3pinIN1n2AnUt0_1zMUliE_E2K3EiT_PT0_",
                    "_Z3pinIN1n2AnUt_1xMUliE_E2K2EiT_PT0_",
                    "_Z3pinIN2Td2tdMUliE_E2K6EiT_PT0_",
                    "_Z3pinIN9._anon_352unMUliE_E2K5EiT_PT0_",
                    "_Z3pinIUliE_2K2EiT_PT0_",
                    "_Z3pinIZN5Outer4makeEvEN2Lc1lMUliE_E2K4EiT_PT0_",
                    "_ZDC3v20E",
                    "_ZL2v2",
                    "_ZL2v3",
                    "_ZL2v6",
                    "_ZL3unn",
                    "_ZN12_GLOBAL__N_13HidC1Ev",
                    "_ZN12_GLOBAL__N_13HidC2Ev",
                    "_ZN12_GLOBAL__N_1L2x2E",
                    "_ZN12_GLOBAL__N_1L2x3E",
                    "_ZN1n1mL2w6E",
                    "_ZN1n2w9E",
                    "_ZN1nL2w2E",
                    "_ZN1nL2w3E",
                    "_ZN2St2s4E",
                    "_ZN2TdC1Ev",
                    "_ZN2TdC2Ev",
                    "_ZN2TdC5Ev",
                    "_ZN5DerivCI1N1n1AEEi",
                    "_ZN5DerivCI2N1n1AEEi",
                    "_ZN5DerivCI5N1n1AEEi",
                    "_ZN9._anon_35C1Ev",
                    "_ZN9._anon_35C2Ev",
                    "_ZNK12_GLOBAL__N_1L2x2MUliE_clEi",
                    "_ZNK12_GLOBAL__N_1L2x3MUliE_clEi",
                    "_ZNK1n2AnUt0_1zMUliE_clEi",
                    "_ZNK1n2AnUt_1xMUliE_clEi",
                    "_ZNK2StUliE1_clEi",
                    "_ZNK2StUliE2_clEi",
                    "_ZNK2Td2tdMUliE_clEi",
                    "_ZNK3AnycvT_IP2K1EEv",
                    "_ZNK3AnycvT_IPiEEv",
                    "_ZNK3AnycvT_IiEEv",
                    "_ZNK9._anon_352unMUliE_clEi",
                    "_ZNKUliE0_clEi",
                    "_ZNKUliE_clEi",
                    "_ZTWL2v6",
                    "_ZZN5Outer4makeEvEN2LcC1Ev",
                    "_ZZN5Outer4makeEvEN2LcC2Ev",
                    "_ZZN5Outer4makeEvEN2LcC5Ev",
                    "_ZZN5Outer4makeEvENK2Lc1lMUliE_clEi",
                ],
            ),
            (
                &[13, 14],
                &[
                    "_Z3pinIN2StUliE1_E2K3EiT_PT0_",
                    "_Z3pinIN2StUliE3_E2K1EiT_PT0_",
                    "_Z3pinIN2StUliE4_E2K2EiT_PT0_",
                    "_ZL3v13",
                    "_ZN12_GLOBAL__N_12x1E",
                    "_ZN1n12_GLOBAL__N_12x4E",
                    "_ZNK2StUliE3_clEi",
                    "_ZNK2StUliE4_clEi",
                ],
            ),
            (
                &[16],
                &[
                    "_Z3pinIN12_GLOBAL__N_13Hid1hMUliE_E2K1EiT_PT0_",
                    "_Z3pinIN12_GLOBAL__N_1L2x1MUliE_E2K1EiT_PT0_",
                    "_Z3pinIN1n12_GLOBAL__N_1L2x4MUliE_E2K4EiT_PT0_",
                    "_Z3pinIN2St2s3MUliE_E2K3EiT_PT0_",
                    "_Z3pinIN2StUliE1_E2K1EiT_PT0_",
                    "_Z3pinIN2StUliE2_E2K2EiT_PT0_",
                    "_ZN12_GLOBAL__N_1L2x1E",
                    "_ZN1n12_GLOBAL__N_1L2x4E",
                    "_ZNK12_GLOBAL__N_13Hid1hMUliE_clEi",
                    "_ZNK12_GLOBAL__N_1L2x1MUliE_clEi",
                    "_ZNK1n12_GLOBAL__N_1L2x4MUliE_clEi",
                    "_ZNK2St2s3MUliE_clEi",
                    "_ZNK2St2s4MUliE_clEi",
                ],
            ),
        ],
    },
    Form {
        name: "closures of templates and structors",
        src: r#"
int sink(int);
template <class F> int apply(F f) { return f(1); }
template <class F, class N> int applyn(F f) { return f(sizeof(N)); }
struct K1 { int v[1]; }; struct K2 { int v[2]; }; struct K3 { int v[3]; }; struct K4 { int v[4]; }; struct K5 { int v[5]; }; struct K6 { int v[6]; }; struct K7 { int v[7]; }; struct K8 { int v[8]; }; struct K9 { int v[9]; };
#define L apply([](int z) { return z; })
// order probes: applyn<_, K> pins which closure
int order1() { return applyn<decltype([](int z) { return z; }), K1>({}) ; }
int order2() { auto a = [x = apply([](int z) { return z + 100; })](int z) { return z + x; }; return applyn<decltype(a), K7>(a); }
int order3() { auto a = [](int z = apply([](int z) { return z + 100; })) { return z; }; return applyn<decltype(a), K7>(a) + a(); }
int order4() { auto a = [](int z) -> decltype(apply([](int z) { return z + 100; })) { return z; }; return applyn<decltype(a), K7>(a); }
int order5() { auto a = [](int z) { return apply([](int z) { return z; }); }; auto b = [](int z) { return z; }; return applyn<decltype(a), K7>(a) + applyn<decltype(b), K8>(b); }
int order6() { auto a = [](auto z) { return z; }; auto b = [](int z) { return z; }; auto c = []<class T>(T z) { return z; }; auto d = [](auto z) { return z; }; auto e = []<class T>(T z) { return z; }; return applyn<decltype(a), K1>(a) + applyn<decltype(b), K2>(b) + applyn<decltype(c), K3>(c) + applyn<decltype(d), K4>(d) + applyn<decltype(e), K5>(e); }
int order7() { auto a = [](auto z) requires (sizeof(z) > 1) { return z; }; auto b = [](auto z) { return z; }; auto c = []<class T>(T z) requires (sizeof(T) > 1) { return z; }; auto d = []<class T> requires (sizeof(T) > 1) (T z) { return z; }; auto e = []<class T>(T z) { return z; }; return applyn<decltype(a), K1>(a) + applyn<decltype(b), K2>(b) + applyn<decltype(c), K3>(c) + applyn<decltype(d), K4>(d) + applyn<decltype(e), K5>(e); }
// templates
template <class T> static int stt(T t) { auto a = [](int z) { return z; }; auto b = [](T z) { return 1; }; if constexpr (sizeof(T) > 4) { auto c = [](int z) { return z; }; sink(applyn<decltype(c), K3>(c)); } auto d = [](int z) { return z; }; return applyn<decltype(a), K1>(a) + applyn<decltype(d), K4>(d) + applyn<decltype(b), K2>(b); }
struct Loc { int v; Loc(int = 0) {} };
namespace { struct An { int v; }; template <class T> int ant(T t) { auto a = [](int z) { return z; }; auto b = [](T) { return 1; }; return applyn<decltype(a), K1>(a) + b(t); } struct Am { int m() { return L + L; } template <class T> int mt(T t) { return L + L; } Am() { L; L; } int f = L; }; }
int usestt() { An a; Am m; return stt(1) + stt(2L) + stt('a') + ant(a) + ant(1) + m.m() + m.mt(1); }
template <class T> int inlt(T t) { auto a = [](int z) { return z; }; auto d = [](int z) { return z; }; return applyn<decltype(a), K1>(a) + applyn<decltype(d), K4>(d); }
int useinlt() { An a; return inlt(a) + inlt(1); }
// default arguments
int dflt(int a = L, int b = L) { return a + b + L; }
static int sdflt(int a = L, int b = L) { return a + b + L; }
struct DM { int m(int a = L, int b = L) { return a + L; } int q(int a = L); static int s(int a = L) { return a + L; } }; int DM::q(int a) { return a + L; }
int usedf() { DM d; return dflt() + sdflt() + d.m() + d.q() + DM::s(); }
// ctor
struct CT { int a; int b = L; CT(); CT(int) : a(L), b(L + L) { L; static int s = L; auto q = [](int z) { static int w = sink(z); return w + L; }; applyn<decltype(q), K9>(q); } ~CT(); CT(const CT&) : a(L) { try { L; } catch (...) { L; } } }; CT::CT() : a(L) { L; } CT::~CT() { L; }
template <class T> struct CTT { int a; int b = L; CTT() : a(L) { L; auto t = [](T) { return 1; }; t(T()); } CTT(int); ~CTT() { L; } template <class U> CTT(U, T) { L; } }; template <class T> CTT<T>::CTT(int) : a(L) { L; static int s = sink(1); static int r = L; }
int usect() { CT c(1), c2(c); CTT<int> t, u(1), v('a', 2); CTT<An>* p = nullptr; return c.a + t.a; }
// invokers, conversions, captures
int inv() { int k = 3; int (*f)(int) = [](int z) { return z; }; int (*g)(int) = +[](int z) { return z; }; auto h = [&, k](int z) mutable { return z + k; }; auto i = [=](Loc* z) noexcept { return k; }; return f(1) + g(1) + h(1) + i(nullptr); }
static auto svar = [](int z) { return apply([](int y) { return y; }) + z; }; int usv() { return svar(1); }
auto fdeduced() { return [](int z) { return z; }; } int ufd() { return apply(fdeduced()); }
int sib() { struct A { int f() { return L; } }; struct B { int f() { return L; } }; { struct A { int f() { return L; } }; A().f(); } return A().f() + B().f(); }
"#,
        idle: &[
            "_Z5applyIZ6order4vEUliE_EiT_",
            "_Z5applyIZN2CTC4ERKS0_EUliE1_EiT_",
            "_ZN3LocC1Ei",
            "_ZN3LocC2Ei",
            "_ZN3LocC5Ei",
            "_ZZ6order4vENKUliE_clEi",
            "_ZZN2CTC4ERKS_ENKUliE1_clEi",
        ],
        kept: &[
            (
                &[13, 14, 16],
                &[
                    "_Z4inltIN12_GLOBAL__N_12AnEEiT_",
                    "_Z5applyIUliE0_EiT_",
                    "_Z5applyIUliE1_EiT_",
                    "_Z5applyIUliE2_EiT_",
                    "_Z5applyIUliE_EiT_",
                    "_Z5applyIZ4dfltiiEUliE_EiT_",
                    "_Z5applyIZ6order3vEUliE_EiT_",
                    "_Z5applyIZ8fdeducedvEUliE_EiT_",
                    "_Z5applyIZL5sdfltiiEUliE_EiT_",
                    "_Z5applyIZN12_GLOBAL__N_12Am1mEvEUliE0_EiT_",
                    "_Z5applyIZN12_GLOBAL__N_12Am1mEvEUliE_EiT_",
                    "_Z5applyIZN12_GLOBAL__N_12Am2mtIiEEiT_EUliE0_EiS3_",
                    "_Z5applyIZN12_GLOBAL__N_12Am2mtIiEEiT_EUliE_EiS3_",
                    "_Z5applyIZN2DM1mEiiEUliE_EiT_",
                    "_Z5applyIZN2DM1mEiiEd0_UliE_EiT_",
                    "_Z5applyIZN2DM1mEiiEd_UliE_EiT_",
                    "_Z5applyIZN2DM1qEiEUliE_EiT_",
                    "_Z5applyIZN2DM1qEiEd_UliE_EiT_",
                    "_Z5applyIZN2DM1sEiEUliE_EiT_",
                    "_Z5applyIZN2DM1sEiEd_UliE_EiT_",
                    "_Z5applyIZZ3sibvEN1A1fE_0vEUliE_EiT_",
                    "_Z5applyIZZ3sibvEN1A1fEvEUliE_EiT_",
                    "_Z5applyIZZ3sibvEN1B1fEvEUliE_EiT_",
                    "_Z6applynIZ4inltIN12_GLOBAL__N_12AnEEiT_EUliE0_2K4EiS3_",
                    "_Z6applynIZ4inltIN12_GLOBAL__N_12AnEEiT_EUliE_2K1EiS3_",
                    "_Z6applynIZ4inltIiEiT_EUliE0_2K4EiS1_",
                    "_Z6applynIZ4inltIiEiT_EUliE_2K1EiS1_",
                    "_Z6applynIZ6order3vEUliE0_2K7EiT_",
                    "_Z8fdeducedv",
                    "_ZL4svar",
                    "_ZL5sdfltii",
                    "_ZN12_GLOBAL__N_12Am1mEv",
                    "_ZN12_GLOBAL__N_12Am2mtIiEEiT_",
                    "_ZN12_GLOBAL__N_12AmC1Ev",
                    "_ZN12_GLOBAL__N_12AmC2Ev",
                    "_ZN3CTTIiEC1IcEET_i",
                    "_ZN3CTTIiEC2IcEET_i",
                    "_ZN3CTTIiEC5IcEET_i",
                    "_ZNKUliE0_clEi",
                    "_ZNKUliE1_clEi",
                    "_ZNKUliE2_clEi",
                    "_ZNKUliE_clEi",
                    "_ZZ3sibvEN1A1fE_0v",
                    "_ZZ3sibvEN1A1fEv",
                    "_ZZ3sibvEN1B1fEv",
                    "_ZZ4dfltiiENKUliE_clEi",
                    "_ZZ4inltIN12_GLOBAL__N_12AnEEiT_ENKUliE0_clEi",
                    "_ZZ4inltIN12_GLOBAL__N_12AnEEiT_ENKUliE_clEi",
                    "_ZZ4inltIiEiT_ENKUliE0_clEi",
                    "_ZZ4inltIiEiT_ENKUliE_clEi",
                    "_ZZ6order3vENKUliE0_clEi",
                    "_ZZ6order3vENKUliE_clEi",
                    "_ZZ8fdeducedvENKUliE_clEi",
                    "_ZZL5sdfltiiENKUliE_clEi",
                    "_ZZN12_GLOBAL__N_12Am1mEvENKUliE0_clEi",
                    "_ZZN12_GLOBAL__N_12Am1mEvENKUliE_clEi",
                    "_ZZN12_GLOBAL__N_12Am2mtIiEEiT_ENKUliE0_clEi",
                    "_ZZN12_GLOBAL__N_12Am2mtIiEEiT_ENKUliE_clEi",
                    "_ZZN2DM1mEiiENKUliE_clEi",
                    "_ZZN2DM1mEiiEd0_NKUliE_clEi",
                    "_ZZN2DM1mEiiEd_NKUliE_clEi",
                    "_ZZN2DM1qEiENKUliE_clEi",
                    "_ZZN2DM1qEiEd_NKUliE_clEi",
                    "_ZZN2DM1sEiENKUliE_clEi",
                    "_ZZN2DM1sEiEd_NKUliE_clEi",
                    "_ZZZ3sibvEN1A1fE_0vENKUliE_clEi",
                    "_ZZZ3sibvEN1A1fEvENKUliE_clEi",
                    "_ZZZ3sibvEN1B1fEvENKUliE_clEi",
                ],
            ),
            (
                &[13, 14],
                &[
                    "_Z6applynIZN12_GLOBAL__N_13antINS0_2AnEEEiT_EUliE_2K1EiS3_",
                    "_Z6applynIZN12_GLOBAL__N_13antIiEEiT_EUliE_2K1EiS2_",
                    "_ZN12_GLOBAL__N_13antINS_2AnEEEiT_",
                    "_ZN12_GLOBAL__N_13antIiEEiT_",
                    "_ZZN12_GLOBAL__N_13antINS_2AnEEEiT_ENKUlS1_E_clES1_",
                    "_ZZN12_GLOBAL__N_13antINS_2AnEEEiT_ENKUliE_clEi",
                    "_ZZN12_GLOBAL__N_13antIiEEiT_ENKUliE0_clEi",
                    "_ZZN12_GLOBAL__N_13antIiEEiT_ENKUliE_clEi",
                ],
            ),
            (
                &[14, 16],
                &[
                    "_Z6applynIZ6order7vEUlT_E_2K1EiS0_",
                    "_Z6applynIZ6order7vEUlTyQgtstT_Li1ES0_E0_2K4EiS0_",
                    "_Z6applynIZ6order7vEUlTyT_E_2K3EiS0_",
                    "_ZZ6order7vENKUlT_E_clImEEDaS_QgtszfL0p_Li1E",
                    "_ZZ6order7vENKUlTyQgtstT_Li1ES_E0_clImEEDaS_",
                    "_ZZ6order7vENKUlTyT_E_clImEEDaS_QgtstS_Li1E",
                ],
            ),
            (
                &[16],
                &[
                    "_Z5applyIN12_GLOBAL__N_12Am1fMUliE_EEiT_",
                    "_Z5applyIZN12_GLOBAL__N_12AmC4EvEUliE0_EiT_",
                    "_Z5applyIZN12_GLOBAL__N_12AmC4EvEUliE_EiT_",
                    "_Z6applynIZN12_GLOBAL__N_1L3antINS0_2AnEEEiT_EUliE_2K1EiS3_",
                    "_Z6applynIZN12_GLOBAL__N_1L3antIiEEiT_EUliE_2K1EiS2_",
                    "_ZN12_GLOBAL__N_1L3antINS_2AnEEEiT_",
                    "_ZN12_GLOBAL__N_1L3antIiEEiT_",
                    "_ZNK12_GLOBAL__N_12Am1fMUliE_clEi",
                    "_ZZN12_GLOBAL__N_12AmC4EvENKUliE0_clEi",
                    "_ZZN12_GLOBAL__N_12AmC4EvENKUliE_clEi",
                    "_ZZN12_GLOBAL__N_1L3antINS_2AnEEEiT_ENKUlS1_E_clES1_",
                    "_ZZN12_GLOBAL__N_1L3antINS_2AnEEEiT_ENKUliE_clEi",
                    "_ZZN12_GLOBAL__N_1L3antIiEEiT_ENKUliE0_clEi",
                    "_ZZN12_GLOBAL__N_1L3antIiEEiT_ENKUliE_clEi",
                ],
            ),
        ],
    },
    Form {
        name: "internal templates",
        src: r#"
int sink(int);
template <class F> int apply(F f) { return f(1); }
struct H { int v; };
template <class T> static int tf(T t) { static int q = sink(1); static H h{sink(2)}; return q + h.v; }
template <> int tf<char>(char) { return 3; }
template <class T> static int sv = sink(3); template <> int sv<char> = sink(4); template <class T> static T* sp = nullptr; template <class T> int sv<T*> = sink(5);
template <class T> static H shv{sink(6)};
template <class T> const int cv = sink(7);
template <class T> constexpr int kv = 8;
namespace n { template <class T> static int ntf(T t) { static int q = sink(1); return q + apply([](int z) { return z; }); } template <class T> static int nsv = sink(9); template <> int nsv<char> = sink(4); template <class T> static int nl = apply([](int z) { return z; }) + apply([](int z) { return z + 1; }); template <class T> static inline int si(T) { return 1; }
template <class T> [[gnu::noinline]] static H rh(T*, H) { return {}; } template <class T, class U> static void two(T, U*) {} 
template <class T> int xl = apply([](int z) { return z; }) + apply([](int z) { return z + 1; }); template <> int xl<char> = apply([](int z) { return z; }); template <class T> int xl<T*> = apply([](int z) { return z; }); }
struct S { template <class T> static int smt(T t) { return 1; } template <class T> static int sms; }; template <class T> int S::sms = sink(1);
template <class T> struct K { template <class U> static int smt(T t, U) { return 1; } };
extern "C++" { template <class T> static int cpp(T) { return 1; } }
static int (*fp)(long) = &tf<long>;
int use() { return tf(1) + tf(H{}.v) + sv<int> + *sp<int> + sv<int*> + sv<char> + shv<int>.v + cv<int> + kv<int> + n::ntf(1) + n::nsv<int> + n::nsv<char> + n::nl<int> + n::si(1) + n::rh((H*)0, H{}).v + (n::two(1, "a"), 1) + S::smt(1) + S::sms<int> + K<int>::smt(1, 2) + cpp(1) + fp(1) + n::xl<int> + n::xl<char> + n::xl<int*> + apply(tf<int>) + (&kv<int> != nullptr) ; }
"#,
        idle: &["_Z2kvIiE", "_ZGV2cvIiE"],
        kept: &[(
            &[13, 14, 16],
            &["_Z5applyIPFiiEEiT_", "_ZL2fp", "_ZN1KIiE3smtIiEEiiT_", "_ZN1n3nsvIcEE"],
        )],
    },
    Form {
        name: "scoped names of specializations over packs",
        src: r#"
namespace std { template <bool B, class T = void> struct enable_if {}; template <class T> struct enable_if<true, T> { using type = T; };
template <class T> struct is_x { static constexpr bool value = true; using type = T; }; template <class T, class U> struct is_y { static constexpr bool value = true; }; template <class T> struct not_ { static constexpr bool value = true; };
template <class... T> struct and_ { static constexpr bool value = true; }; template <class T, class... U> struct first_ { static constexpr bool value = true; }; }
struct H { int v; };
template <class... T> struct G { static constexpr bool value = true; };
template <class T> typename std::enable_if<std::and_<std::not_<std::is_x<T>>, std::is_x<T>>::value>::type swp(T& a, T& b) {}
template <class T> typename std::enable_if<std::and_<>::value, T>::type none(T* a, T* b) { return *a; }
template <class T> typename std::enable_if<std::and_<T>::value, T>::type one(T* a, T* b) { return *a; }
template <class T> typename std::enable_if<std::and_<T, T*, H>::value, T>::type rep(T* a, T* b) { return *a; }
template <class T, class U> typename std::enable_if<std::first_<T, U, T>::value, T>::type fst(T* a, U* b) { return *a; }
template <class T> typename std::enable_if<std::first_<T>::value, T>::type fst0(T* a, T* b) { return *a; }
template <class T> typename std::enable_if<G<T, std::is_y<T, H>>::value, H>::type glob(T* a, T* b) { return {}; }
template <class T> typename std::enable_if<std::and_<std::and_<T, T>, std::and_<T, T>>::value, H>::type nest(T* a, std::and_<T, T>* b) { return {}; }
template <class T> typename std::enable_if<std::and_<T>::value && G<T, T>::value, H>::type two(T* a, G<T, T>* b) { return {}; }
template <class T> typename std::enable_if<std::and_<typename std::is_x<T>::type, T>::value, H>::type mem(T* a, T* b) { return {}; }
template <class T> void par(T* a, typename std::enable_if<std::and_<T, T>::value>::type* = nullptr) {}
template <class T> std::and_<T, T>* plain(T*, typename std::enable_if<std::and_<T, T>::value>::type* = nullptr) { return nullptr; }
template <class... T> typename std::enable_if<std::and_<T...>::value, H>::type exp(T*... a) { return {}; }
template <class... T> typename std::enable_if<std::and_<std::is_x<T>...>::value, H>::type expx(T*... a) { return {}; }
template <class T, class... U> typename std::enable_if<std::and_<T, U...>::value, H>::type mix(T*, U*... a) { return {}; }
void use(H* h) { swp(*h, *h); none(h, h); one(h, h); rep(h, h); fst(h, (int*)nullptr); fst0(h, h); glob(h, h); nest(h, (std::and_<H, H>*)nullptr); two(h, (G<H, H>*)nullptr); mem(h, h); par(h); plain(h); exp(h, h); expx(h, h); mix(h, h); }
"#,
        idle: &["_ZNSt4is_xI1HE5valueE"],
        kept: &[(
            &[13, 14, 16],
            &[
                "_Z3expIJ1HS0_EENSt9enable_ifIXsrSt4and_IJDpT_EE5valueES0_E4typeEDpPS3_",
                "_Z3mixI1HJS0_EENSt9enable_ifIXsrSt4and_IJT_DpT0_EE5valueES0_E4typeEPS3_DpPS4_",
                "_Z4expxIJ1HS0_EENSt9enable_ifIXsrSt4and_IJDpSt4is_xIT_EEE5valueES0_E4typeEDpPS4_",
                "_Z4noneI1HENSt9enable_ifILb1ET_E4typeEPS2_S5_",
            ],
        )],
    },
    Form {
        name: "scoped names of member templates",
        src: r#"
namespace std { template <bool B, class T = void> struct enable_if {}; template <class T> struct enable_if<true, T> { using type = T; }; template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;
template <class T, class U = T> struct is_x { static constexpr bool value = true; using type = T; }; template <class... T> struct and_ { static constexpr bool value = true; }; template <class T> struct not_ { static constexpr bool value = true; };
template <class T> struct del { del() {} template <class U, class = enable_if_t<is_x<U*, T*>::value>> del(const del<U>&) {} template <class U> typename enable_if<is_x<U, T>::value>::type operator()(U*) const {} void run(T*) {} }; }
struct H { int v; }; struct D : H {};
namespace n { template <class T> struct R { T* p; R() {} 
 template <class U> R(const R<U>& o, std::enable_if_t<std::is_x<U* const*, T* const*>::value>* = nullptr) {}
 template <class U> typename std::enable_if<std::is_x<U, T>::value, R&>::type operator=(R<U>&&) { return *this; }
 template <class U> static std::enable_if_t<std::and_<std::is_x<U, T>, std::not_<U>>::value> st(U*, T*) {}
 template <class U> std::enable_if_t<std::is_x<T, U>::value, T> cv(U*) const { return *p; }
 template <class U> std::enable_if_t<std::is_x<T>::value && std::is_x<U>::value, R<U>> two(U*, R*) { return {}; }
 template <class U> U* plain(U* u, T* t) { return u; } template <class U> T* ret(U u) { return p; } template <class U> R<U>* rr(R<U>* u, R<T>* t) { return u; }
 template <class U> auto tr(U* u) -> decltype(std::is_x<U, T>::value) { return true; }
 struct In { template <class U> std::enable_if_t<std::is_x<U, T>::value> im(U*, In*) {} };
 template <class U, class V> std::enable_if_t<std::is_x<U, V>::value, T*> uv(U*, V*, T*) { return p; }
};
template <class T> struct Q : R<T> { template <class U> std::enable_if_t<std::is_x<U, T>::value> q(U*, typename R<T>::In*) {} }; }
void use(H* h, D* d) { std::del<H> a; std::del<D> b(a); b(h); a(h); n::R<H> r; n::R<D> s(r); s = n::R<H>(); r.st(d, h); r.cv(h); r.cv(d); r.two(d, &r); r.plain(h, h); r.plain(d, h); r.ret(1); r.rr(&s, &r); r.tr(d); n::R<H>::In i; i.im(d, &i); r.uv(d, d, h); n::Q<D> q; q.q(h, nullptr); }
"#,
        idle: &[
            "_ZNSt3delI1DE3runEPS0_",
            "_ZNSt3delI1DEC1Ev",
            "_ZNSt3delI1DEC2Ev",
            "_ZNSt3delI1DEC5Ev",
            "_ZNSt3delI1HE3runEPS0_",
            "_ZNSt4is_xI1D1HE5valueE",
            "_ZNSt4is_xI1DS0_E5valueE",
            "_ZNSt4is_xI1H1DE5valueE",
            "_ZNSt4is_xI1HS0_E5valueE",
            "_ZNSt4is_xIP1HP1DE5valueE",
            "_ZNSt4is_xIPKP1HPKP1DE5valueE",
        ],
        kept: &[(
            &[13, 14, 16],
            &[
                "_ZN1n1RI1HE2rrI1DEEPNS0_IT_EES7_PS2_",
                "_ZN1n1RI1HE3retIiEEPS1_T_",
                "_ZN1n1RI1HE3twoI1DEENSt9enable_ifIXaaL_ZNSt4is_xIS1_S1_E5valueEEsrS6_IT_S8_E5valueENS0_IS8_EEE4typeEPS8_PS2_",
                "_ZN1n1RI1HE5plainI1DEEPT_S6_PS1_",
                "_ZN1n1RI1HE5plainIS1_EEPT_S5_PS1_",
                "_ZNSt3delI1DEC1I1HvEERKS_IT_E",
                "_ZNSt3delI1DEC2I1HvEERKS_IT_E",
                "_ZNSt3delI1DEC5I1HvEERKS_IT_E",
            ],
        )],
    },
    Form {
        name: "own forms beside dependent types",
        src: r#"
namespace std { template <class T> concept integral = requires(T t) { t % t; }; template <class T> struct is_x { using type = T; static constexpr bool value = true; }; template <bool B, class T = void> struct enable_if {}; template <class T> struct enable_if<true, T> { using type = T; }; template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type; template <class T> using ident = typename is_x<T>::type; }
struct Any { template <class T> operator T() const; };
struct H { int v; };
template <class R, class A> struct Fn; template <class R, class A> struct Fn<R(A), A> { };
template <class T, class U = T> struct V { T* p; V() {} V(const V&) {} using it = T*; struct N { T* q; }; N n;
  template <class F> V(F f, int) { f(Any()); } template <class F> int each(F f) const { return f(Any()); } template <class F, class W> static W* st(F f, W* w, T*) { return w; } template <class F> V& operator+=(F f) { return *this; } template <class F> V<F>* re(F f, V*, V<T, F>*) { return nullptr; } template <class F> struct M { F* f; template <class G> int g(G g, F*, T*) { return sizeof(g); } }; };
// constrained, beside dependent specializations and in member templates of specializations
namespace n { template <class T> struct A { T* t; A() {}
 template <std::integral U> A(U, int) {} template <class U> requires std::integral<U> U hd(U u, T*) { return u; } template <class U> U tr(U u, A*) const requires std::integral<U> { return u; } int ab(std::integral auto u, A<T>& a) { return u; } template <std::integral U> static A<U>* st(U*, T**) { return nullptr; } template <class U> requires true operator U*() const { return nullptr; } template <std::integral U> A& operator=(U) { return *this; } template <std::integral U> struct In { template <class W> requires true W* w(W* w, U*) { return w; } int k() { return 1; } }; };
template <std::integral T> void spec(V<T>* v, V<T, H>& w, const V<V<T>>* x) {} template <std::integral T> typename V<T>::it mt(typename V<T>::N* n, T* t) { return t; } template <std::integral T> std::enable_if_t<true, T> al(T t, std::ident<T>* p) { return t; }
template <class T> requires std::integral<T> V<T>* rs(T, V<T>*, V<T>*) { return nullptr; } template <class T> std::enable_if_t<std::is_x<T>::value, V<T>*> sr(T, V<T>*) requires std::integral<T> { return nullptr; } template <std::integral T> auto dt(V<T>* v) -> decltype(std::is_x<T>::value) { return true; } template <class T, class U> requires (sizeof(T) > 1) V<T, U>* two(V<U, T>*, V<T, U>*) { return nullptr; } }
void uc(int* p, H* h) { using namespace n; A<H> a, b(1, 2); a.hd(1, h); a.tr(1, &b); a.ab(1, b); A<H>::st(p, &h); (void)a.operator int*(); a = 3; A<H>::In<int> i; i.w(h, p); i.k(); V<int> v; V<int, H> w; spec<int>(&v, w, nullptr); mt<int>(&v.n, p); al(1, p); rs(1, &v, &v); sr(1, &v); dt(&v); two<H, int>(nullptr, nullptr); }
// closures beside the same
template <class F> int run(V<F>* v, F f) { return f(Any()); } template <class F> int run2(const V<F, V<F>>& v, typename V<F>::it) { return 1; } template <class F> V<F>* mk(F f) { return new V<F>(); } template <class T, class F> int each(V<T>& v, F f) { return v.each(f); }
struct Dm { V<H> v{[](int z) { return z; }, 1}; int a = V<H>().each([](H* h) { return 1; }); int b = run((V<int>*)nullptr, 0) ; Dm() : c(v.each([](H*) { return 2; })) { v += [](H) { return 1; }; } int c; static int run(V<int>*, int) { return 1; } };
template <class T> struct Dt { V<T> v{[](T* z) { return 1; }, 1}; int a = V<T>().each([](Dt*) { return 1; }); };
static V<H> sv{[](H* z) { return 1; }, 2}; int gv = sv.each([](H* z) { return 1; }) + each(sv, [](H*) { return 1; });
void ul(H* h) { auto a = [](H*) { return 1; }; auto b = [h](int z) { return z; }; V<decltype(b)> vb; V<decltype(a)> va; run(&va, a); run2(V<decltype(a), V<decltype(a)>>(), nullptr); auto* m = mk(a); V<H> v(a, 1); v.each(b); each(v, a); V<H>::st(a, h, h); v += b; v.re(a, &v, (V<H, decltype(a)>*)nullptr); m->each(b); V<H>::M<decltype(a)> x; x.g(b, &a, h); V<decltype(a)>::N nn; mk(&nn); Dm d; Dt<H> e; Dt<int> f; }
"#,
        idle: &[
            "_ZN1VI1HS0_EC1ERKS1_",
            "_ZN1VI1HS0_EC2ERKS1_",
            "_ZN1VI1HS0_EC5ERKS1_",
            "_ZN1VIPNS_IZ2ulP1HEUlS1_E_S2_E1NES5_EC1ERKS6_",
            "_ZN1VIPNS_IZ2ulP1HEUlS1_E_S2_E1NES5_EC2ERKS6_",
            "_ZN1VIZ2ulP1HEUlS1_E_S2_EC1ERKS3_",
            "_ZN1VIZ2ulP1HEUlS1_E_S2_EC2ERKS3_",
            "_ZN1VIZ2ulP1HEUlS1_E_S_IS2_S2_EEC1ERKS4_",
            "_ZN1VIZ2ulP1HEUlS1_E_S_IS2_S2_EEC2ERKS4_",
            "_ZN1VIZ2ulP1HEUliE_S2_EC1ERKS3_",
            "_ZN1VIZ2ulP1HEUliE_S2_EC2ERKS3_",
            "_ZN1VIi1HEC1ERKS1_",
            "_ZN1VIi1HEC2ERKS1_",
            "_ZN1VIi1HEC5ERKS1_",
            "_ZN1VIiiEC1ERKS0_",
            "_ZN1VIiiEC2ERKS0_",
            "_ZN1VIiiEC5ERKS0_",
            "_ZNSt4is_xIiE5valueE",
            "_ZZN2DmC4EvENKUl1HE_clES0_",
        ],
        kept: &[
            (
                &[13, 14, 16],
                &[
                    "_ZL2sv",
                    "_ZNK1n1AI1HEcvPT_IiEEv",
                    "_ZNK3AnycvT_IP1HEEv",
                    "_ZNK3AnycvT_IP2DtI1HEEEv",
                    "_ZNK3AnycvT_IP2DtIiEEEv",
                    "_ZNK3AnycvT_IPiEEv",
                    "_ZNK3AnycvT_IiEEv",
                ],
            ),
            (
                &[14, 16],
                &[
                    "_ZN1n1AI1HE2InIiE1kEv",
                    "_ZN1n1AI1HE2InIiE1wIS1_EEPT_S7_Pi",
                    "_ZN1n1AI1HE2abIiEEiT_RS2_",
                    "_ZN1n1AI1HE2hdIiEET_S4_PS1_",
                    "_ZN1n1AI1HE2stIiEEPNS0_IT_EEPS4_PPS1_",
                    "_ZN1n1AI1HEC1IiEET_i",
                    "_ZN1n1AI1HEC2IiEET_i",
                    "_ZN1n1AI1HEC5IiEET_i",
                    "_ZN1n1AI1HEaSIiEERS2_T_",
                    "_ZN1n2alIiEENSt9enable_ifILb1ET_E4typeES2_PNSt4is_xIS2_E4typeE",
                    "_ZN1n2dtIiEEDtsrSt4is_xIT_E5valueEP1VIS2_S2_E",
                    "_ZN1n2mtIiEEN1VIT_S2_E2itEPNS3_1NEPS2_",
                    "_ZN1n2rsIiEEP1VIT_S2_ES2_S4_S4_",
                    "_ZN1n2srIiEENSt9enable_ifIXsrSt4is_xIT_E5valueEP1VIS3_S3_EE4typeES3_S7_Q8integralIS3_E",
                    "_ZN1n3twoI1HiEEP1VIT_T0_EPS2_IS4_S3_ES6_",
                    "_ZN1n4specIiEEvP1VIT_S2_ERS1_IS2_1HEPKS1_IS3_S3_E",
                    "_ZNK1n1AI1HE2trIiEET_S4_PS2_Q8integralITL0__E",
                ],
            ),
        ],
    },
    Form {
        name: "closure numbers, more places",
        src: r#"
struct Any { template <class T> operator T() const; };
template <class F> int run(F f) { return f(Any()); } struct H {};
// lambdas in lambdas, one signature, in nested blocks, loops, conditions, generic bodies
int a(H* h) { int r = 0; for (int i = 0; i < run([](int z) { return z; }); i++) { if (auto l = [](int z) { return z; }; l(1)) r += l(1); else r += run([](int z) { return run([](int y) { return y; }) + run([](int y) { return y; }); }); } switch (run([](H*) { return 1; })) { case 1: r += run([](H*) { return 1; }); } while (run([](int) { return 0; })) {} return r; }
static int s1() { struct L { int m() { return run([](int z) { return z; }) + run([](int z) { return z; }); } }; return L().m() + run([](int z) { return z; }); }
static int s2(int n) { auto g = [n, m = run([](int q) { return q; })](int z) mutable { n++; return n + m + z; }; auto k = [&]() -> int { return g(1); }; return k() + run([k](int) { return k(); }); }
template <class T> static int s3(T t) { auto x = [](T a) { return 1; }; auto y = [](int a) { return 2; }; auto z = [](auto a) { return 3; }; return run(x) + run(y) + z(t) ; }
static int s4() { static int q = run([](int z) { return z; }); static auto l = [](int z) { return z; }; return q + l(1) + [](int z, int w) { return z; }(1, 2); }
static int s5(H* h) try { return run([](H* p) { return 1; }); } catch (int) { return run([](H* p) { return 2; }); }
static int s6(int x) { if constexpr (sizeof(int) == 8) { return run([](int z) { return z; }); } else { return run([](int z) { return z; }); } }
static int s7(H* const p, const int c) { auto a = [](H* const p, const int c) { return 1; }; auto b = [](H* p, int c) { return 2; }; auto d = [](H& r, H&& s) noexcept { return 3; }; H h; return a(p, c) + b(p, c) + d(h, H()) + [](int (*f)(int), int v[3]) { return 4; }(nullptr, nullptr) + [](int (*f)(int), int* v) { return 5; }(nullptr, nullptr); }
static int s8() { return []() { return []() { return []() { return 1; }(); }() + []() { return 2; }(); }() + []() { return 3; }(); }
namespace { int s9() { return run([](int z) { return z; }); } struct P { int m = run([](int z) { return z; }); int f() { return run([](H*) { return m_; }) + run([](H*) { return 2; }); } static constexpr int m_ = 3; P() {} ~P() { run([](int) { return 1; }); } }; }
inline int i1() { return run([](int z) { return z; }) + run([](int z) { return z; }) + []() { return 1; }(); }
struct W { static int st() { return run([](int z) { return z; }); } friend int fr(W*) { return run([](int z) { return z; }); } int operator()(int) const { return run([](H*) { return 1; }); } W() : v(run([](int) { return 1; })) { run([](int) { return 2; }); } W(int) : W() { run([](int) { return 3; }); } ~W() { static int q = run([](int) { return 4; }); static int q2 = 0; q2 += q; } int v; int u = run([](int) { return 5; }) + run([](int) { return 6; }); };
int top = run([](int) { return 1; }) + run([](int) { return 2; }); static int stop_ = run([](int) { return 1; }); int arr[2] = {run([](int) { return 1; }), run([](int) { return 2; })}; namespace n { int in = run([](int) { return 1; }); static const int cn = run([](int) { return 1; }); inline int il = run([](int) { return 1; }); }
int all(H* h) { W w(1); n::cn; stop_++; return s1() + s2(1) + s3(1) + s3(h) + s4() + s5(h) + s6(1) + s7(h, 1) + s8() + s9() + P().f() + i1() + W::st() + fr(&w) + w(1); }
"#,
        idle: &["_Z3runIZL2s6iEUliE_EiT_", "_ZZL2s6iENKUliE_clEi"],
        kept: &[
            (
                &[13, 14, 16],
                &[
                    "_Z3runIZ2frP1WEUliE_EiT_",
                    "_Z3runIZ2i1vEUliE0_EiT_",
                    "_Z3runIZ2i1vEUliE_EiT_",
                    "_Z3runIZN12_GLOBAL__N_11P1fEvEUlP1HE0_EiT_",
                    "_Z3runIZN12_GLOBAL__N_11P1fEvEUlP1HE_EiT_",
                    "_Z3runIZN1W2stEvEUliE_EiT_",
                    "_Z3runIZNK1WclEiEUlP1HE_EiT_",
                    "_Z3runIZZL2s1vEN1L1mEvEUliE0_EiT_",
                    "_Z3runIZZL2s1vEN1L1mEvEUliE_EiT_",
                    "_ZGVZL2s4vE1q",
                    "_ZL2s1v",
                    "_ZL2s2i",
                    "_ZL2s4v",
                    "_ZL2s5P1H",
                    "_ZL2s6i",
                    "_ZL2s7P1Hi",
                    "_ZL2s8v",
                    "_ZL5stop_",
                    "_ZN12_GLOBAL__N_11P1fEv",
                    "_ZN12_GLOBAL__N_11P2m_E",
                    "_ZN12_GLOBAL__N_11PC1Ev",
                    "_ZN12_GLOBAL__N_11PC2Ev",
                    "_ZN12_GLOBAL__N_11PD1Ev",
                    "_ZN12_GLOBAL__N_11PD2Ev",
                    "_ZN1nL2cnE",
                    "_ZNK3AnycvT_IP1HEEv",
                    "_ZNK3AnycvT_IiEEv",
                    "_ZZ2frP1WENKUliE_clEi",
                    "_ZZ2i1vENKUliE0_clEi",
                    "_ZZ2i1vENKUliE_clEi",
                    "_ZZ2i1vENKUlvE_clEv",
                    "_ZZL2s1vEN1L1mEv",
                    "_ZZL2s4vE1l",
                    "_ZZL2s4vE1q",
                    "_ZZL2s7P1HiENKUlPFiiEPiE0_clES2_S3_",
                    "_ZZL2s7P1HiENKUlPFiiEPiE_clES2_S3_",
                    "_ZZN12_GLOBAL__N_11P1fEvENKUlP1HE0_clES2_",
                    "_ZZN12_GLOBAL__N_11P1fEvENKUlP1HE_clES2_",
                    "_ZZN1W2stEvENKUliE_clEi",
                    "_ZZNK1WclEiENKUlP1HE_clES1_",
                    "_ZZZL2s1vEN1L1mEvENKUliE0_clEi",
                    "_ZZZL2s1vEN1L1mEvENKUliE_clEi",
                ],
            ),
            (&[13, 14], &["_ZN12_GLOBAL__N_12s9Ev"]),
            (
                &[16],
                &[
                    "_Z3runIN12_GLOBAL__N_11P1mMUliE_EEiT_",
                    "_Z3runIZN12_GLOBAL__N_11PD4EvEUliE_EiT_",
                    "_Z3runIZN12_GLOBAL__N_1L2s9EvEUliE_EiT_",
                    "_ZN12_GLOBAL__N_1L2s9Ev",
                    "_ZNK12_GLOBAL__N_11P1mMUliE_clEi",
                    "_ZZN12_GLOBAL__N_11PD4EvENKUliE_clEi",
                    "_ZZN12_GLOBAL__N_1L2s9EvENKUliE_clEi",
                ],
            ),
        ],
    },
];
