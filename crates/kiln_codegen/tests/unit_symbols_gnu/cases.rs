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
            (&[13, 14, 16], &["_ZN1n1AIiEC1IiEET_i", "_ZN1n1AIiEC2IiEET_i", "_ZN1n1AIiEC5IiEET_i"]),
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
                    "_ZN1n1AIiEC2EvQ8integralIT_E",
                    "_ZN1n1AIiEC5EvQ8integralIT_E",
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
            (&[13], &["_ZN1n4cretIiEEiPNS_1CIT_EE"]),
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
                    "_ZN2FnIN2nn2InEEC1INS0_2TmIS1_E1fMUlS1_E_EEET_",
                    "_ZN2FnIN2nn2InEEC1INS0_2TmIS1_E1gMUlS1_E_EEET_",
                    "_ZN2FnIN2nn2InEEC1INS0_2TmIcE1gMUlS1_E_EEET_",
                    "_ZN2FnIN2nn2InEEC2INS0_2TmIS1_E1fMUlS1_E_EEET_",
                    "_ZN2FnIN2nn2InEEC2INS0_2TmIS1_E1gMUlS1_E_EEET_",
                    "_ZN2FnIN2nn2InEEC2INS0_2TmIcE1gMUlS1_E_EEET_",
                    "_ZN2FnIN2nn2InEEC5INS0_2TmIS1_E1fMUlS1_E_EEET_",
                    "_ZN2FnIN2nn2InEEC5INS0_2TmIS1_E1gMUlS1_E_EEET_",
                    "_ZN2FnIN2nn2InEEC5INS0_2TmIcE1gMUlS1_E_EEET_",
                    "_ZN2FnIcEC1IN2nn2TmIcE1fMUlcE_EEET_",
                    "_ZN2FnIcEC2IN2nn2TmIcE1fMUlcE_EEET_",
                    "_ZN2FnIcEC5IN2nn2TmIcE1fMUlcE_EEET_",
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
                    "_ZN2FnIN1n2InEPS1_EC1INS0_2T1IS1_E1fMUlS2_E_EEET_",
                    "_ZN2FnIN1n2InEPS1_EC2INS0_2T1IS1_E1fMUlS2_E_EEET_",
                    "_ZN2FnIN1n2InEPS1_EC5INS0_2T1IS1_E1fMUlS2_E_EEET_",
                    "_ZN2FnIN1n2InEiEC1INS0_2T1IS1_E1gMUliE_EEET_",
                    "_ZN2FnIN1n2InEiEC2INS0_2T1IS1_E1gMUliE_EEET_",
                    "_ZN2FnIN1n2InEiEC5INS0_2T1IS1_E1gMUliE_EEET_",
                    "_ZN2FnIiPN1n2InEEC1INS0_1A1fMUlS2_E_EEET_",
                    "_ZN2FnIiPN1n2InEEC2INS0_1A1fMUlS2_E_EEET_",
                    "_ZN2FnIiPN1n2InEEC5INS0_1A1fMUlS2_E_EEET_",
                    "_ZN2FnIiPiEC1IN1n2T1IiE1fMUlS0_E_EEET_",
                    "_ZN2FnIiPiEC2IN1n2T1IiE1fMUlS0_E_EEET_",
                    "_ZN2FnIiPiEC5IN1n2T1IiE1fMUlS0_E_EEET_",
                    "_ZN2FnIiiEC1IN1n2T1IiE1gMUliE_EEET_",
                    "_ZN2FnIiiEC2IN1n2T1IiE1gMUliE_EEET_",
                    "_ZN2FnIiiEC5IN1n2T1IiE1gMUliE_EEET_",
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
                    "_ZZN2FnIN1n2InEPS1_EC4INS0_2T1IS1_E1fMUlS2_E_EEET_ENKUlS2_E_clES2_",
                    "_ZZN2FnIN1n2InEPS1_EC4INS0_2T1IS1_E1fMUlS2_E_EEET_ENKUlS2_E_cvPFS1_S2_EEv",
                    "_ZZN2FnIN1n2InEPS1_EC4INS0_2T1IS1_E1fMUlS2_E_EEET_ENUlS2_E_4_FUNES2_",
                    "_ZZN2FnIN1n2InEiEC4INS0_2T1IS1_E1gMUliE_EEET_ENKUliE_clEi",
                    "_ZZN2FnIN1n2InEiEC4INS0_2T1IS1_E1gMUliE_EEET_ENKUliE_cvPFS1_iEEv",
                    "_ZZN2FnIN1n2InEiEC4INS0_2T1IS1_E1gMUliE_EEET_ENUliE_4_FUNEi",
                    "_ZZN2FnIiPN1n2InEEC4INS0_1A1fMUlS2_E_EEET_ENKUlS2_E_clES2_",
                    "_ZZN2FnIiPN1n2InEEC4INS0_1A1fMUlS2_E_EEET_ENKUlS2_E_cvPFiS2_EEv",
                    "_ZZN2FnIiPN1n2InEEC4INS0_1A1fMUlS2_E_EEET_ENUlS2_E_4_FUNES2_",
                    "_ZZN2FnIiPiEC4IN1n2T1IiE1fMUlS0_E_EEET_ENKUlS0_E_clES0_",
                    "_ZZN2FnIiPiEC4IN1n2T1IiE1fMUlS0_E_EEET_ENKUlS0_E_cvPFiS0_EEv",
                    "_ZZN2FnIiPiEC4IN1n2T1IiE1fMUlS0_E_EEET_ENUlS0_E_4_FUNES0_",
                    "_ZZN2FnIiiEC4IN1n2T1IiE1gMUliE_EEET_ENKUliE_clEi",
                    "_ZZN2FnIiiEC4IN1n2T1IiE1gMUliE_EEET_ENKUliE_cvPFiiEEv",
                    "_ZZN2FnIiiEC4IN1n2T1IiE1gMUliE_EEET_ENUliE_4_FUNEi",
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
                    "_Z5applyIZN3CTTIiEC4IcEET_iEUliE_EiS3_",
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
                    "_ZZN3CTTIiEC4IcEET_iENKUliE_clEi",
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
];
