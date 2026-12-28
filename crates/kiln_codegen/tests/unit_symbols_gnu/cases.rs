//! The programs of the forms.

use super::Form;

pub(super) const FORMS: &[Form] = &[
    Form {
        name: "constraints",
        src: r"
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
",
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
                    "_Z5applyIZ3dclvEUliE0_EiT_",
                    "_Z5applyIZ3dclvEUliE_EiT_",
                    "_Z5applyIZ3parvEUliE0_EiT_",
                    "_Z5applyIZ3parvEUliE_EiT_",
                    "_Z5applyIZ3parvEUliiE_EiT_",
                    "_Z5applyIZ4loccvEN1L1mMUliE_EEiT_",
                    "_Z5applyIZ4tretvEUliE0_EiT_",
                    "_Z5applyIZ4tretvEUliE1_EiT_",
                    "_Z5applyIZZ4loccvEN1L1gEvEUliE_EiT_",
                    "_ZN1aL2stENS_12_GLOBAL__N_11HE",
                    "_ZZ3cstvENKUlDpT_E_clIJiEEEDaS0_",
                    "_ZZ3dclvENKUliE0_clEi",
                    "_ZZ3dclvENKUliE_clEi",
                    "_ZZ3parvENKUliE0_clEi",
                    "_ZZ3parvENKUliE_clEi",
                    "_ZZ3parvENKUliiE_clEii",
                    "_ZZ4loccvEN1L1gEv",
                    "_ZZ4loccvEN1LC1Ev",
                    "_ZZ4loccvEN1LC2Ev",
                    "_ZZ4loccvENK1L1mMUliE_clEi",
                    "_ZZ4tretvENKUliE0_clEi",
                    "_ZZ4tretvENKUliE1_clEi",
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
        src: r"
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
",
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
        src: r"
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
",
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
    // The closure type in the type of `v` belongs to no initializer: the
    // variables beside it get no names, those of other scopes do.
    Form {
        name: "a closure type of no holder",
        src: r"
template <class F> int apply(F f) { return f(1); }
decltype([](int z) { return z; }) v;
inline int beside = apply([](int z) { return z; });
namespace n { inline int apart = apply([](int z) { return z; }); }
struct S { static inline auto s = [](int z) { return z; }; };
int f() { return apply([](int z) { return z; }); }
int use() { return v(1) + beside + n::apart + S::s(1); }
",
        idle: &[],
        kept: &[
            (
                &[13, 14, 16],
                &[
                    "_Z5applyIN6besideMUliE_EEiT_",
                    "_ZN1S1sE",
                    "_ZNK6besideMUliE_clEi",
                    "_ZNKUliE_clEi",
                ],
            ),
            (&[13, 14], &["_ZNK1SUliE0_clEi"]),
            (&[16], &["_ZNK1S1sMUliE_clEi"]),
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
n::In v19 = {P(1)}; auto [v20] = n::In{P(2)}; int v21 = [] { static int s = sink(1); return s + P(3); }(); int v22 = P(4), v23 = P(5) + v22;
namespace n { int w1 = P(1); static int w2 = P(2); const int w3 = P(3); inline int w4 = P(4); namespace m { int w5 = P(5); static const int w6 = P(6); } inline namespace i { int w7 = P(7); } extern int w8; auto w9 = [](In* i) { return [](In* j) { return 1; }(i); }; } int n::w8 = P(8);
namespace { int x1 = P(1); static int x2 = P(2); const int x3 = P(3); } namespace n { namespace { int x4 = P(4); } }
struct St { static int s1; static const int s2; static inline int s3 = P(3); static inline auto s4 = [](int z) { return z; }; }; int St::s1 = P(1); const int St::s2 = P(2);
template <class T> int t1 = P(1); template <class T> static int t2 = P(2); template <class T> const int t3 = P(3); template <class T> inline auto t4 = [](T* p) { return P(4) + sizeof(p); }; template <class T> int t1<T*> = P(5); template <> int t1<char> = P(6); namespace n { template <class T, class U> int t5 = pin([](T*) { return 1; }, (U*)nullptr); template <class T> static int t6 = P(7) + P(8); }
int us() { return v2 + v3 + v6 + v7 + v13 + v16(1) + v17(1) + n::w2 + n::w3 + n::w4 + n::m::w6 + n::w9(nullptr) + x1 + x2 + x3 + n::x4 + St::s3 + St::s4(1) + t1<int> + t2<int> + t3<int> + t4<int>(nullptr) + t1<int*> + t1<char> + n::t5<int, K1> + n::t6<K1> + v20; }
"#,
        idle: &[
            "_ZN1n2T1INS_2InEEC1Ei",
            "_ZN1n2T1INS_2InEEC2Ei",
            "_ZN1n2T1INS_2InEEC5Ei",
            "_ZNK2v8MUliE_clEi",
            "_ZTW2v5",
        ],
        kept: &[
            // 13 and 14 make the variable internal, without a guard.
            (&[16], &["_ZGV2t3IiE"]),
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
                    "_ZNK2StUliE0_clEi",
                    "_ZNK2StUliE1_clEi",
                    "_ZNK2Td2tdMUliE_clEi",
                    "_ZNK3AnycvT_IP2K1EEv",
                    "_ZNK3AnycvT_IPiEEv",
                    "_ZNK3AnycvT_IiEEv",
                    "_ZNK9._anon_352unMUliE_clEi",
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
                    "_Z3pinIN2StUliE0_E2K3EiT_PT0_",
                    "_Z3pinIN2StUliE2_E2K1EiT_PT0_",
                    "_Z3pinIN2StUliE3_E2K2EiT_PT0_",
                    "_ZL3v13",
                    "_ZN12_GLOBAL__N_12x1E",
                    "_ZN1n12_GLOBAL__N_12x4E",
                    "_ZNK2StUliE2_clEi",
                    "_ZNK2StUliE3_clEi",
                ],
            ),
            (
                &[16],
                &[
                    "_Z3pinIN12_GLOBAL__N_13Hid1hMUliE_E2K1EiT_PT0_",
                    "_Z3pinIN12_GLOBAL__N_1L2x1MUliE_E2K1EiT_PT0_",
                    "_Z3pinIN1n12_GLOBAL__N_1L2x4MUliE_E2K4EiT_PT0_",
                    "_Z3pinIN2St2s3MUliE_E2K3EiT_PT0_",
                    "_Z3pinIN2StUliE0_E2K1EiT_PT0_",
                    "_Z3pinIN2StUliE1_E2K2EiT_PT0_",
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
        src: r"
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
",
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
                    "_Z5applyIZNKL4svarMUliE_clEiEUliE_EiT_",
                    "_Z5applyIZZ3sibvEN1A1fE_0vEUliE_EiT_",
                    "_Z5applyIZZ3sibvEN1A1fEvEUliE_EiT_",
                    "_Z5applyIZZ3sibvEN1B1fEvEUliE_EiT_",
                    "_Z6applynIZ4inltIN12_GLOBAL__N_12AnEEiT_EUliE0_2K4EiS3_",
                    "_Z6applynIZ4inltIN12_GLOBAL__N_12AnEEiT_EUliE_2K1EiS3_",
                    "_Z6applynIZ4inltIiEiT_EUliE0_2K4EiS1_",
                    "_Z6applynIZ4inltIiEiT_EUliE_2K1EiS1_",
                    "_Z6applynIZ6order1vEUliE_2K1EiT_",
                    "_Z6applynIZ6order3vEUliE0_2K7EiT_",
                    "_Z6applynIZ6order4vEUliE0_2K7EiT_",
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
                    "_ZNKL4svarMUliE_clEi",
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
                    "_ZZ6order1vENKUliE_clEi",
                    "_ZZ6order3vENKUliE0_clEi",
                    "_ZZ6order3vENKUliE_clEi",
                    "_ZZ6order4vENKUliE0_clEi",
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
                    "_ZZNKL4svarMUliE_clEiENKUliE_clEi",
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
        idle: &["_Z2kvIiE"],
        kept: &[
            (
                &[13, 14, 16],
                &["_Z5applyIPFiiEEiT_", "_ZL2fp", "_ZN1KIiE3smtIiEEiiT_", "_ZN1n3nsvIcEE"],
            ),
            (&[16], &["_ZGV2cvIiE"]),
        ],
    },
    Form {
        name: "scoped names of specializations over packs",
        src: r"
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
",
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
        src: r"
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
",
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
        src: r"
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
",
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
        src: r"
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
",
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
    Form {
        name: "calls in a constructor",
        src: r"
namespace std { template <class T> struct rr { using type = T; }; template <class T> struct rr<T&> { using type = T; }; template <class T> using remove_cvref_t = typename rr<T>::type; template <class T, class U> struct is_same { static constexpr bool value = false; }; template <class T> struct is_same<T, T> { static constexpr bool value = true; };
template <class T> T&& declval() noexcept; template <bool B, class T = void> struct enable_if {}; template <class T> struct enable_if<true, T> { using type = T; }; template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type; template <class A, class B> struct is_convertible { static constexpr bool value = true; }; template <class T> struct is_void { static constexpr bool value = false; }; }
namespace n { template <class F> class function_ref; template <class R, class... P> class function_ref<R(P...)> { R (*cb)(long, P...) = nullptr; long c;
 template <class C> static R fn(long c, P... p) { return (*reinterpret_cast<std::remove_cvref_t<C>*>(c))(p...); }
public: template <class C> function_ref(C&& c, std::enable_if_t<!std::is_same<std::remove_cvref_t<C>, function_ref>::value>* = nullptr, std::enable_if_t<std::is_void<R>::value || std::is_convertible<decltype(std::declval<C>()(std::declval<P>()...)), R>::value>* = nullptr) : cb(fn<C>), c(0) {} R operator()(P... p) const { return cb(c, p...); } }; }
struct H {}; int use(n::function_ref<int(H*)> f) { return f(nullptr); } int use0(n::function_ref<int()> f) { return f(); } int use2(n::function_ref<int(H*, int)> f) { return f(nullptr, 1); }
static int all() { int k = 0; auto a = [&](H*) { return k; }; return use(a) + use([&](H*) { return k; }) + use0([&] { return k; }) + use2([](H*, int) { return 1; }); } int x() { return all(); }
template <class T> std::enable_if_t<std::is_same<decltype(std::declval<T>()), T>::value, int> d1(T*) { return 1; } template <class T> std::enable_if_t<std::is_convertible<decltype(std::declval<T>()), T>::value, int> d2(T*) { return 1; } template <class T> std::enable_if_t<!std::is_same<std::remove_cvref_t<T>, H>::value, int> d3(T*) { return 1; } template <class T> auto d4(T t) -> decltype(std::declval<T>()(1)) { return 1; }
int y(H* h) { return d2(h) + d3((int*)nullptr) + d4([](int) { return 1; }); }
",
        idle: &[
            "_ZNSt14is_convertibleIO1HS0_E5valueE",
            "_ZNSt14is_convertibleIiiE5valueE",
            "_ZNSt7is_sameIi1HE5valueE",
            "_ZNSt7is_voidIiE5valueE",
            "_ZSt7declvalI1HEOT_v",
            "_ZSt7declvalIP1HEOT_v",
            "_ZSt7declvalIRZL3allvEUlP1HE_EOT_v",
            "_ZSt7declvalIZ1yP1HEUliE_EOT_v",
            "_ZSt7declvalIZL3allvEUlP1HE0_EOT_v",
            "_ZSt7declvalIZL3allvEUlP1HiE_EOT_v",
            "_ZSt7declvalIZL3allvEUlvE_EOT_v",
            "_ZSt7declvalIiEOT_v",
            "_ZZ1yP1HENKUliE_clEi",
        ],
        kept: &[(
            &[13, 14, 16],
            &[
                "_Z3useN1n12function_refIFiP1HEEE",
                "_Z4use0N1n12function_refIFivEEE",
                "_Z4use2N1n12function_refIFiP1HiEEE",
                "_ZL3allv",
                "_ZNK1n12function_refIFiP1HEEclES2_",
                "_ZNK1n12function_refIFiP1HiEEclES2_i",
                "_ZNK1n12function_refIFivEEclEv",
            ],
        )],
    },
    Form {
        name: "calls of a template of a namespace",
        src: r"
namespace std { template <class T> T&& declval() noexcept; template <class A, class B> struct is_convertible { static constexpr bool value = true; }; template <bool B, class T = void> struct enable_if {}; template <class T> struct enable_if<true, T> { using type = T; }; }
struct Any { template <class T> operator T() const; };
struct H { int v; }; namespace n { struct N {}; template <class T, class U = int> T mk(); template <class T, class U> T mk2(U); template <class T> int fr(T t); namespace m { template <class T> T in(); } inline namespace il { template <class T> T ii(); } int ov(N); int ov(int); }
template <class T> T gl(); namespace al = n::m;
template <class T> auto a1(T* t) -> decltype(std::declval<T>()) { return static_cast<T&&>(*t); }
template <class T> auto a2(T* t) -> decltype(n::mk<T>()) { return *t; }
template <class T> auto a3(T* t) -> decltype(n::mk<T, H>()) { return *t; }
template <class T> auto a4(T* t) -> decltype(::n::mk<T>()) { return *t; }
template <class T> auto a5(T* t) -> decltype(n::m::in<T>()) { return *t; }
template <class T> auto a6(T* t) -> decltype(al::in<T>()) { return *t; }
template <class T> auto a7(T* t) -> decltype(n::ii<T>()) { return *t; }
template <class T> auto a8(T* t) -> decltype(gl<T>()) { return *t; }
template <class T> auto a9(T* t) -> decltype(::gl<T>()) { return *t; }
namespace n { template <class T> auto b1(T* t) -> decltype(mk<T>()) { return *t; } template <class T> auto b2(T* t) -> decltype(m::in<T>()) { return *t; } template <class T> auto b3(T* t) -> decltype(std::declval<T*>()) { return static_cast<T*&&>(t); } }
template <class T> auto c1(T* t) -> decltype(std::declval<T>()()) { return {}; }
template <class T> auto c2(T* t) -> decltype(std::declval<T>()(std::declval<H*>())) { return {}; }
template <class T, class U> auto c3(T* t, U* u) -> decltype(std::declval<T>()(std::declval<U>(), std::declval<U*>())) { return {}; }
template <class T> typename std::enable_if<std::is_convertible<decltype(std::declval<T>()), T>::value, int>::type d1(T*, T**) { return 1; }
template <class T> typename std::enable_if<std::is_convertible<decltype(std::declval<T>()(std::declval<H>())), int>::value, int>::type d2(T*, T**) { return 1; }
template <class T> typename std::enable_if<std::is_convertible<decltype(std::declval<T>()), decltype(std::declval<T>())>::value, int>::type d3(T*, T**) { return 1; }
template <class T> auto e1(T* t) -> decltype(n::fr(*t)) { return 1; } template <class T> auto e2(T* t) -> decltype(n::fr<T>(*t)) { return 1; } template <class T> auto e3(T* t) -> decltype(n::mk2<H>(*t)) { return {}; }
template <class T> auto e4(T t) -> decltype(n::ov(t)) { return 1; }
template <class R, class... P> struct F { template <class C> F(C&& c, std::enable_if<std::is_convertible<decltype(std::declval<C>()(std::declval<P>()...)), R>::value>* = nullptr) {}
 template <class C> static typename std::enable_if<std::is_convertible<decltype(std::declval<C>()()), R>::value>::type s(C* c, R*) {} };
void use(H* h) { a1(h); a2(h); a3(h); a4(h); a5(h); a6(h); a7(h); a8(h); a9(h); n::b1(h); n::b2(h); n::b3(h); auto l = [] { return 1; }; auto l1 = [](H*) { return 1; }; auto l2 = [](H, H*) { return 1; }; auto l3 = [](H) { return 1; }; auto l4 = [](H, H*, int) { return 1; }; c1(&l); c2(&l1); c3(&l2, h); d1(h, &h); d2(&l3, (decltype(&l3)*)nullptr); d3(h, &h); e1(h); e2(h); e3(h); e4(n::N()); F<int> f0(l); F<int, H*> f1(l1); F<int, H, H*> f2(l2); F<int, H, H*, int> f3(l4); F<int, H> f4(static_cast<decltype(l3)&&>(l3)); F<int>::s(&l, nullptr); }
",
        idle: &[
            "_Z2glI1HET_v",
            "_ZN1n1m2inI1HEET_v",
            "_ZN1n2frI1HEEiT_",
            "_ZN1n2il2iiI1HEET_v",
            "_ZN1n2mkI1HS1_EET_v",
            "_ZN1n2mkI1HiEET_v",
            "_ZN1n2ovENS_1NE",
            "_ZN1n2ovEi",
            "_ZN1n3mk2I1HS1_EET_T0_",
            "_ZNSt14is_convertibleIO1HS0_E5valueE",
            "_ZNSt14is_convertibleIO1HS1_E5valueE",
            "_ZNSt14is_convertibleIiiE5valueE",
            "_ZSt7declvalI1HEOT_v",
            "_ZSt7declvalIP1HEOT_v",
            "_ZSt7declvalIRZ3useP1HEUlS0_S1_E_EOT_v",
            "_ZSt7declvalIRZ3useP1HEUlS0_S1_iE_EOT_v",
            "_ZSt7declvalIRZ3useP1HEUlS1_E_EOT_v",
            "_ZSt7declvalIRZ3useP1HEUlvE_EOT_v",
            "_ZSt7declvalIZ3useP1HEUlS0_E_EOT_v",
            "_ZSt7declvalIZ3useP1HEUlS0_S1_E_EOT_v",
            "_ZSt7declvalIZ3useP1HEUlS1_E_EOT_v",
            "_ZSt7declvalIZ3useP1HEUlvE_EOT_v",
            "_ZSt7declvalIiEOT_v",
            "_ZZ3useP1HENKUlS0_E_clES0_",
            "_ZZ3useP1HENKUlS_E_clES_",
            "_ZZ3useP1HENKUlS_S0_E_clES_S0_",
            "_ZZ3useP1HENKUlS_S0_iE_clES_S0_i",
            "_ZZ3useP1HENKUlvE_clEv",
        ],
        kept: &[(
            &[13, 14, 16],
            &[
                "_Z2a8I1HEDTcl2glIT_EEEPS1_",
                "_Z2e1I1HEDTcl2frdefp_EEPT_",
                "_Z2e2I1HEDTcl2frIT_Edefp_EEPS1_",
                "_Z2e3I1HEDTcl3mk2IS0_Edefp_EEPT_",
                "_Z2e4IN1n1NEEDTcl2ovfp_EET_",
                "_ZN1n2b1I1HEEDTcl2mkIT_EEEPS2_",
            ],
        )],
    },
    Form {
        name: "values as arguments",
        src: r"
using sz = decltype(sizeof(0)); struct H { int v; }; enum E { e0, e1 }; enum class S : unsigned char { s0 = 3, s1 = 200 }; namespace n { enum class Q { a = -1, b }; }
namespace std { template <class T, T v> struct ic { static constexpr T value = v; }; template <class T> struct is_x { static constexpr bool value = true; }; template <long N, long D = 1> struct ratio {}; template <class R, class P = ratio<1>> struct dur { R r; }; template <bool B, class T = void> struct enable_if {}; template <class T> struct enable_if<true, T> { using type = T; }; }
template <class T, bool B> struct Base { T* p; template <class U> static typename std::enable_if<std::is_x<U>::value>::type cp(U* a, T* b) {} template <class U> int run(U f) { return f(1); } struct In { int q = 0; }; };
template <int I> struct NI {}; template <unsigned I> struct NU {}; template <char C> struct NC {}; template <sz N> struct NZ {}; template <E e> struct NE {}; template <S s> struct NS {}; template <n::Q q> struct NQ {}; template <long long L> struct NL {}; template <unsigned char L> struct NUC {}; template <signed char L> struct NSC {}; template <short L> struct NSH {}; template <auto A> struct NA {}; template <class T, T v> struct NT {}; template <int... I> struct NP {}; template <bool B = true, int I = 3> struct ND {}; template <const int I> struct NCI {}; template <H* p> struct NHP {}; template <__int128 I> struct N128 {}; template <wchar_t W> struct NW {}; template <decltype(nullptr) W> struct NNP {};
namespace std { template <class T, class D> typename std::enable_if<std::is_x<T>::value, T>::type dc(const D& d, T* t) { return *t; } }
H gh; template <class T> using If = typename std::enable_if<std::is_x<T>::value>::type;
template <int I, class T> If<T> f1(T*) {} template <class T, sz N> If<T> f2(T (*)[N], NZ<N>*) {} template <class T, bool B = false> If<T> f3(T*) {} template <class T, E e, S s> If<T> f4(T*) {} template <auto A, class T> If<T> f5(T*) {} template <class T, T v> If<T> f6(T*) {} template <class T, int I> If<T> f7(T*, NI<I>*) {} template <class T, int I> If<T> f8(T*, NI<I + 1>*) {} template <class T, int... I> If<T> f9(T*, NP<I...>*) {} template <class T, bool B> typename std::enable_if<B && std::is_x<T>::value>::type fa(T*) {} template <class T> typename std::enable_if<std::is_x<NI<3>>::value && std::is_x<T>::value>::type fb(T*) {} template <class T> typename std::enable_if<std::is_x<Base<T, true>>::value>::type fc(T*) {} template <class T> typename std::enable_if<std::ic<bool, true>::value && std::is_x<T>::value>::type fd(T*, std::ic<int, 7>*) {} template <class T> typename std::enable_if<std::is_x<ND<>>::value && std::is_x<T>::value, ND<>>::type fe(T*, NZ<4>*, NZ<4>*) { return {}; }
template <class T, class U> typename std::enable_if<std::ic<bool, false>::value || std::is_x<U>::value>::type ff(T*, U*) {}
template <class T> requires (sizeof(T) > 0) int k1(T*, NZ<3>*) { return 1; } template <int I> requires (I > 0) int k2(NI<I>*) { return 1; } template <sz N, class T> requires (N > 0) T* k3(T (&)[4]) { return nullptr; } template <bool B, E e> requires B int k4() { return 1; } template <auto A> requires true int k5() { return 1; } template <class T, T v> requires true int k6() { return 1; } template <int I> requires true int k7(NI<I>*, NI<-I>*) { return 1; } template <class T, long N> requires true int k8(std::ratio<N, 5>*, T*) { return 1; }
template <int I> static int t1(NI<I>*) { return I; } template <char C, S s> static int t2(NC<C>*, NS<s>*) { return 1; } template <auto A> static int t3() { return 1; } template <int I> static int tv = I; template <class T, T v> static int t4() { return 1; } struct M { template <int I> requires true int m(NI<I>*) { return I; } }; template <int I> struct MI { int a = [](NI<I>*) { return I; }(nullptr); MI() { static int s = I; s++; } };
template <class T> void ty(T*) requires true {}
int use(H* h, int* p) { Base<H, true>::cp(p, h); Base<int, false>::cp(h, p); Base<H, true> b; b.run([](int z) { return z; }); Base<H, false>::In in; std::dc(std::dur<int, std::ratio<1, 1000>>(), h); std::dc(std::dur<long>(), (std::dur<long, std::ratio<-1, 60>>*)p); std::dc(std::dur<long>(), h);
 f1<3>(h); f1<-3>(h); f2((int (*)[7])nullptr, (NZ<7>*)nullptr); f3(h); f3<H, true>(h); f4<H, e1, S::s1>(h); f5<3>(h); f5<e0>(h); f6<int, 4>(p); f7(h, (NI<5>*)nullptr); f8<H, 4>(h, nullptr); f9(h, (NP<1, 2>*)nullptr); f9(h, (NP<>*)nullptr); fa<H, true>(h); fb(h); fc(h); fd(h, nullptr); fe(h, nullptr, nullptr); ff(h, p);
 ty((NI<0>*)h); ty((NI<-2147483647 - 1>*)h); ty((NU<4000000000u>*)h); ty((NC<'a'>*)h); ty((NC<-1>*)h); ty((NZ<~0ul>*)h); ty((NE<e1>*)h); ty((NS<S::s0>*)h); ty((NS<S(200)>*)h); ty((NQ<n::Q::a>*)h); ty((NL<-5>*)h); ty((NUC<255>*)h); ty((NSC<-128>*)h); ty((NSH<-7>*)h); ty((NA<3>*)h); ty((NA<e1>*)h); ty((NT<int, 3>*)h); ty((NP<1, 2, 3>*)h); ty((NP<>*)h); ty((ND<>*)h); ty((NCI<3>*)h); ty((NHP<&gh>*)h); ty((NHP<nullptr>*)h); ty((N128<-5>*)h); ty((NW<L'x'>*)h); ty((NNP<nullptr>*)h); ty((std::ic<bool, true>*)h); ty((std::ic<sz, 9>*)h); ty((std::ic<n::Q, n::Q::b>*)h); ty((Base<Base<H, true>, false>*)h);
 int arr[4]; k1(h, nullptr); k2((NI<3>*)nullptr); k3<2>(arr); k4<true, e1>(); k5<3>(); k6<char, 'c'>(); k7((NI<2>*)nullptr, nullptr); k8((std::ratio<3, 5>*)nullptr, h);
 t1((NI<3>*)nullptr); t2<'c', S::s1>(nullptr, nullptr); t3<3>(); t4<long, 3>(); M().m((NI<3>*)nullptr); MI<4> mi; return tv<3> + mi.a + [](NI<4>*, std::ic<bool, false>*) { return 1; }(nullptr, nullptr) + in.q; }
",
        idle: &["_ZNSt4is_xI1HE5valueE", "_ZNSt4is_xIiE5valueE"],
        kept: &[
            (
                &[13, 14, 16],
                &[
                    "_Z2f1ILi3E1HENSt9enable_ifIXsrSt4is_xIT0_E5valueEvE4typeEPS3_",
                    "_Z2f1ILin3E1HENSt9enable_ifIXsrSt4is_xIT0_E5valueEvE4typeEPS3_",
                    "_Z2f2IiLm7EENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPAT0__S2_P2NZIXT0_EE",
                    "_Z2f3I1HLb0EENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS3_",
                    "_Z2f3I1HLb1EENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS3_",
                    "_Z2f4I1HL1E1EL1S200EENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS5_",
                    "_Z2f6IiLi4EENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS2_",
                    "_Z2f7I1HLi5EENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS3_P2NIIXT0_EE",
                    "_Z2f8I1HLi4EENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS3_P2NIIXplT0_Li1EEE",
                    "_Z2f9I1HJEENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS3_P2NPIJXspT0_EEE",
                    "_Z2f9I1HJLi1ELi2EEENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS3_P2NPIJXspT0_EEE",
                    "_ZN2MIILi4EEC1Ev",
                    "_ZN2MIILi4EEC2Ev",
                    "_ZN2MIILi4EEC5Ev",
                ],
            ),
            (
                &[14, 16],
                &[
                    "_Z2f5ITnDaL1E0E1HENSt9enable_ifIXsrSt4is_xIT0_E5valueEvE4typeEPS4_",
                    "_Z2f5ITnDaLi3E1HENSt9enable_ifIXsrSt4is_xIT0_E5valueEvE4typeEPS3_",
                    "_Z2k1I1HQgtstT_Li0EEiPS1_P2NZILm3EE",
                    "_Z2k2ILi3EQgtT_Li0EEiP2NIIXT_EE",
                    "_Z2k3ILm2EiQgtT_Li0EEPT0_RA4_S0_",
                    "_Z2k4ILb1EL1E1EEiv",
                    "_Z2k5ITnDaLi3EQLb1EEiv",
                    "_Z2k6IcLc99EQLb1EEiv",
                    "_Z2k7ILi2EQLb1EEiP2NIIXT_EEPS0_IXngT_EE",
                    "_Z2k8I1HLl3EQLb1EEiPSt5ratioIXT0_ELl5EEPT_",
                    "_Z2t3ITnDaLi3EEiv",
                    "_Z2t4IlLl3EEiv",
                    "_Z2tyI2NAIL1E1EEEvPT_QLb1E",
                    "_Z2tyI2NAILi3EEEvPT_QLb1E",
                    "_Z2tyI2NCILc97EEEvPT_QLb1E",
                    "_Z2tyI2NCILcn1EEEvPT_QLb1E",
                    "_Z2tyI2NDILb1ELi3EEEvPT_QLb1E",
                    "_Z2tyI2NEIL1E1EEEvPT_QLb1E",
                    "_Z2tyI2NIILi0EEEvPT_QLb1E",
                    "_Z2tyI2NIILin2147483648EEEvPT_QLb1E",
                    "_Z2tyI2NLILxn5EEEvPT_QLb1E",
                    "_Z2tyI2NPIJEEEvPT_QLb1E",
                    "_Z2tyI2NPIJLi1ELi2ELi3EEEEvPT_QLb1E",
                    "_Z2tyI2NQILN1n1QEn1EEEvPT_QLb1E",
                    "_Z2tyI2NSIL1S200EEEvPT_QLb1E",
                    "_Z2tyI2NSIL1S3EEEvPT_QLb1E",
                    "_Z2tyI2NTIiLi3EEEvPT_QLb1E",
                    "_Z2tyI2NUILj4000000000EEEvPT_QLb1E",
                    "_Z2tyI2NWILw120EEEvPT_QLb1E",
                    "_Z2tyI2NZILm18446744073709551615EEEvPT_QLb1E",
                    "_Z2tyI3NCIILi3EEEvPT_QLb1E",
                    "_Z2tyI3NHPILP1H0EEEvPT_QLb1E",
                    "_Z2tyI3NHPIXadL_Z2ghEEEEvPT_QLb1E",
                    "_Z2tyI3NNPILDnEEEvPT_QLb1E",
                    "_Z2tyI3NSCILan128EEEvPT_QLb1E",
                    "_Z2tyI3NSHILsn7EEEvPT_QLb1E",
                    "_Z2tyI3NUCILh255EEEvPT_QLb1E",
                    "_Z2tyI4BaseIS0_I1HLb1EELb0EEEvPT_QLb1E",
                    "_Z2tyI4N128ILnn5EEEvPT_QLb1E",
                    "_Z2tyISt2icIN1n1QELS2_0EEEvPT_QLb1E",
                    "_Z2tyISt2icIbLb1EEEvPT_QLb1E",
                    "_Z2tyISt2icImLm9EEEvPT_QLb1E",
                    "_ZN1M1mILi3EEEiP2NIIXT_EE",
                ],
            ),
            (
                &[13],
                &[
                    "_Z2f5IL1E0E1HENSt9enable_ifIXsrSt4is_xIT0_E5valueEvE4typeEPS4_",
                    "_Z2f5ILi3E1HENSt9enable_ifIXsrSt4is_xIT0_E5valueEvE4typeEPS3_",
                    "_Z2k3ILm2EiEPT0_RA4_S0_",
                    "_Z2k7ILi2EEiP2NIIXT_EEPS0_IXngT_EE",
                    "_Z2tyI3NHPILP1H0EEEvPT_",
                    "_Z2tyI3NHPIXadL_Z2ghEEEEvPT_",
                    "_Z2tyI3NNPILDnEEEvPT_",
                ],
            ),
        ],
    },
    Form {
        name: "function types and settled members",
        src: r"
namespace std { template <class T> T&& declval() noexcept; template <class T> struct is_x { static constexpr bool value = true; using type = T; }; template <class A, class B> struct is_y { static constexpr bool value = true; }; template <class A, class B> struct is_n { static constexpr bool value = false; }; template <class T, T v> struct ic { static constexpr T value = v; }; template <class T> struct is_void : ic<bool, false> {}; template <> struct is_void<void> : ic<bool, true> {}; template <bool B, class T = void> struct enable_if {}; template <class T> struct enable_if<true, T> { using type = T; }; template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type; template <class T> struct rr { using type = T; }; template <class T> struct rr<T&> { using type = T; }; }
namespace n { template <class T> using rr_t = typename std::rr<T>::type; struct H { int v; }; enum E { e0, e1 };
template <class F> class fr; template <class R, class... P> class fr<R(P...)> { R (*cb)(long, P...) = nullptr; long c = 0;
 template <class C> static R fn(long c, P... p) { return (*reinterpret_cast<C*>(c))(static_cast<P&&>(p)...); }
public: fr() = default; template <class C> fr(C&& c, std::enable_if_t<!std::is_n<rr_t<C>, fr>::value>* = nullptr, std::enable_if_t<std::is_void<R>::value || std::is_y<decltype(std::declval<C>()(std::declval<P>()...)), R>::value>* = nullptr) : cb(fn<rr_t<C>>), c(reinterpret_cast<long>(&c)) {} R operator()(P... p) const { return cb(c, static_cast<P&&>(p)...); } explicit operator bool() const { return cb; } }; }
using n::H; template <class T> void ty(T*) requires true {} template <class T> std::enable_if_t<std::is_x<T>::value> sr(T*) {}
int u0(n::fr<void()> f) { f(); return 0; } int u1(n::fr<int(H*)> f) { return f(nullptr); } int u2(n::fr<H(H, const H&, int)> f) { return f(H(), H(), 1).v; } int u3(n::fr<void(n::fr<void()>)> f) { f([] {}); return 1; } int u4(n::fr<bool(n::E, H&&)> f) { return f(n::e0, H()); }
int all(H* h) { int k = 1; u0([&] { k++; }); u0([&] { k--; }); u1([&](H*) { return k; }); u2([](H a, const H& b, int) { return b; }); u3([](n::fr<void()> g) { g(); }); u4([](n::E e, H&&) { return e == n::e0; }); auto l = [&](H*) { return k; }; u1(l); u1(static_cast<decltype(l)&&>(l)); const auto cl = l; u1(cl); return k; }
void tys(void* p) { ty((void (*)())p); ty((H (*)(H*, int))p); ty((void (*)(...))p); ty((void (*)(int, ...))p); ty((void (*)(H*) noexcept)p); ty((void (**)(const int, H* const))p); ty((n::fr<void()>*)p); ty((n::fr<int(H*)>*)p); ty((std::is_x<void() const>*)p); ty((std::is_x<int(H) &>*)p); ty((std::is_x<int(int[3], int())>*)p); ty((std::is_x<void (&)(H, H)>*)p); ty((std::is_x<H*(H*)>*)p); ty((std::is_y<void(H*), void (*)(H*)>*)p); ty((std::is_y<void() noexcept, void()>*)p); ty((void (*)(int (*)[3], int (&)[3]))p); ty((std::is_x<__attribute__((ms_abi)) void()>*)p); ty((std::is_x<auto(H*)->int>*)p);
 sr((void (*)())p); sr((std::is_x<int(H*)>*)p); sr((std::ic<n::E, n::e1>*)p); sr((std::is_y<H, H(H, H)>*)p); }
template <class T> std::enable_if_t<std::is_x<void(T)>::value> d1(T*) {} template <class T> std::enable_if_t<std::is_x<T(T*, T)>::value> d2(T*) {} template <class T> std::enable_if_t<std::is_x<T>::value> d3(T*, void (*)(T, T*)) {} template <class T, class... U> std::enable_if_t<std::is_x<T>::value> d4(T*, void (*)(U...)) {} template <class T> std::enable_if_t<std::is_x<int(int, H)>::value && std::is_x<T>::value> d5(T*, void (*)(H*)) {} template <class T> std::enable_if_t<std::is_x<T>::value> d6(T*, void (*)(H*) noexcept, int (*)(T*, H)) {} template <class T> std::enable_if_t<std::is_x<T (*)(const T)>::value> d7(T*) {}
template <class T> std::enable_if_t<std::is_void<H>::value || std::is_x<T>::value> i1(T*) {} template <class T> std::enable_if_t<std::is_x<std::is_x<H>::type>::value && std::is_x<T>::value> i2(T*) {} template <class T> std::enable_if_t<!std::is_void<H>::value && !std::is_void<T>::value> i3(T*, T*) {} template <class T> std::enable_if_t<std::is_x<T>::value && std::is_x<H>::value> i4(T*, std::is_x<H>*, std::is_x<T>*) {} struct K { static constexpr bool kv = true; template <class T> static std::enable_if_t<kv && std::is_x<T>::value> i5(T*) {} template <class T> static std::enable_if_t<K::kv && std::is_x<T>::value> i6(T*) {} }; constexpr bool gb = true; inline constexpr bool ib = true; template <class T> std::enable_if_t<ib && std::is_x<T>::value> i7(T*) {}
template <class T> struct Z { static constexpr bool z = true; template <class U> static std::enable_if_t<Z::z && std::is_x<U>::value> i8(U*) {} template <class U> static std::enable_if_t<Z<T>::z && std::is_x<U>::value> i9(U*, T*) {} template <class U> static std::enable_if_t<std::is_x<T>::value && std::is_y<U, T>::value> ia(U*, T*) {} template <class U> static std::enable_if_t<std::is_void<T>::value || std::is_x<U>::value, T> ib(U*, T* t) { return *t; } };
void deps(H* h) { d1(h); d2(h); d3<H>(h, nullptr); d4<H, H, int>(h, (void (*)(H, int))nullptr); d5(h, nullptr); d6<H>(h, nullptr, nullptr); d7(h); i1(h); i2(h); i3(h, h); i4<H>(h, nullptr, nullptr); K::i5(h); K::i6(h); i7(h); Z<int>::i8(h); Z<int>::i9(h, nullptr); Z<H>::ia((int*)h, h); Z<H>::ib((int*)h, h); }
",
        idle: &[
            "_ZN1K2kvE",
            "_ZN1ZIN1n1HEE1zE",
            "_ZN1ZIiE1zE",
            "_ZNSt4is_xIN1n1HEE5valueE",
            "_ZNSt4is_xIiE5valueE",
            "_ZNSt4is_yIN1n1HES1_E5valueE",
            "_ZNSt4is_yIbbE5valueE",
            "_ZNSt4is_yIiN1n1HEE5valueE",
            "_ZNSt4is_yIiiE5valueE",
            "_ZNSt4is_yIvvE5valueE",
            "_ZSt7declvalIN1n1EEEOT_v",
            "_ZSt7declvalIN1n1HEEOT_v",
            "_ZSt7declvalION1n1HEEOT_v",
            "_ZSt7declvalIPN1n1HEEOT_v",
            "_ZSt7declvalIRKN1n1HEEOT_v",
            "_ZSt7declvalIRKZ3allPN1n1HEEUlS2_E0_EOT_v",
            "_ZSt7declvalIRZ3allPN1n1HEEUlS2_E0_EOT_v",
            "_ZSt7declvalIZ2u3N1n2frIFvNS1_IFvvEEEEEEEUlvE_EOT_v",
            "_ZSt7declvalIZ3allPN1n1HEEUlNS0_1EEOS1_E_EOT_v",
            "_ZSt7declvalIZ3allPN1n1HEEUlNS0_2frIFvvEEEE_EOT_v",
            "_ZSt7declvalIZ3allPN1n1HEEUlS1_RKS1_iE_EOT_v",
            "_ZSt7declvalIZ3allPN1n1HEEUlS2_E0_EOT_v",
            "_ZSt7declvalIZ3allPN1n1HEEUlS2_E_EOT_v",
            "_ZSt7declvalIZ3allPN1n1HEEUlvE0_EOT_v",
            "_ZSt7declvalIZ3allPN1n1HEEUlvE_EOT_v",
            "_ZSt7declvalIiEOT_v",
            "ib",
        ],
        kept: &[
            (
                &[13, 14, 16],
                &[
                    "_Z2d4IN1n1HEJS1_iEENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS4_PFvDpT0_E",
                    "_Z2d6IN1n1HEENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS4_PDoFvPS1_EPFiS8_S1_E",
                    "_Z2i3IN1n1HEENSt9enable_ifIXaantL_ZNSt2icIbLb0EE5valueEEntsrSt7is_voidIT_E5valueEvE4typeEPS6_SA_",
                    "_Z2i7IN1n1HEENSt9enable_ifIXaaL_Z2ibEsrSt4is_xIT_E5valueEvE4typeEPS4_",
                    "_Z2u0N1n2frIFvvEEE",
                    "_Z2u1N1n2frIFiPNS_1HEEEE",
                    "_Z2u2N1n2frIFNS_1HES1_RKS1_iEEE",
                    "_Z2u3N1n2frIFvNS0_IFvvEEEEEE",
                    "_Z2u4N1n2frIFbNS_1EEONS_1HEEEE",
                    "_ZL2gb",
                    "_ZNK1n2frIFNS_1HES1_RKS1_iEEclES1_S3_i",
                    "_ZNK1n2frIFbNS_1EEONS_1HEEEclES1_S3_",
                    "_ZNK1n2frIFiPNS_1HEEEclES2_",
                    "_ZNK1n2frIFvNS0_IFvvEEEEEclES2_",
                    "_ZNK1n2frIFvvEEclEv",
                ],
            ),
            (
                &[14, 16],
                &[
                    "_Z2tyIDoFvPN1n1HEEEvPT_QLb1E",
                    "_Z2tyIFN1n1HEPS1_iEEvPT_QLb1E",
                    "_Z2tyIFvPA3_iRS0_EEvPT_QLb1E",
                    "_Z2tyIFvizEEvPT_QLb1E",
                    "_Z2tyIFvvEEvPT_QLb1E",
                    "_Z2tyIFvzEEvPT_QLb1E",
                    "_Z2tyIN1n2frIFiPNS0_1HEEEEEvPT_QLb1E",
                    "_Z2tyIN1n2frIFvvEEEEvPT_QLb1E",
                    "_Z2tyIPFviPN1n1HEEEvPT_QLb1E",
                    "_Z2tyISt4is_xIFPN1n1HES3_EEEvPT_QLb1E",
                    "_Z2tyISt4is_xIFiN1n1HEREEEvPT_QLb1E",
                    "_Z2tyISt4is_xIFiPN1n1HEEEEvPT_QLb1E",
                    "_Z2tyISt4is_xIFiPiPFivEEEEvPT_QLb1E",
                    "_Z2tyISt4is_xIKFvvEEEvPT_QLb1E",
                    "_Z2tyISt4is_xIRFvN1n1HES2_EEEvPT_QLb1E",
                    "_Z2tyISt4is_xIU6ms_abiFvvEEEvPT_QLb1E",
                    "_Z2tyISt4is_yIDoFvvEFvvEEEvPT_QLb1E",
                    "_Z2tyISt4is_yIFvPN1n1HEEPS4_EEvPT_QLb1E",
                ],
            ),
            (
                &[13],
                &[
                    "_Z2tyIDoFvPN1n1HEEEvPT_",
                    "_Z2tyIFvPA3_iRS0_EEvPT_",
                    "_Z2tyIFvizEEvPT_",
                    "_Z2tyIFvzEEvPT_",
                    "_Z2tyISt4is_xIFiN1n1HEREEEvPT_",
                    "_Z2tyISt4is_xIKFvvEEEvPT_",
                    "_Z2tyISt4is_xIU6ms_abiFvvEEEvPT_",
                    "_Z2tyISt4is_yIDoFvvEFvvEEEvPT_",
                ],
            ),
        ],
    },
    Form {
        name: "calls, members and values, variations",
        src: r"
namespace std { template <class T> T&& declval() noexcept; template <class T> struct is_x { static constexpr bool value = true; using type = T; }; template <class A, class B> struct is_y { static constexpr bool value = true; }; template <class T, T v> struct ic { static constexpr T value = v; }; template <bool B, class T = void> struct enable_if {}; template <class T> struct enable_if<true, T> { using type = T; }; template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type; }
struct H { int v; template <class T> T mt(); static int si; }; enum E { e0, e1 }; namespace n { struct N {}; template <class T> T a(); template <class T> T a(int); template <class T> int b(T*, int = 3); template <class T> struct X { template <class U> static U s(); static int t(); template <class U> struct I { static constexpr int k = 1; }; }; int pl(int); template <class T> T dflt(T = T()); template <int I> int v(); template <class T, int I = 4> T w(); template <class... T> int p(); }
using n::a; using namespace n; using IX = std::is_x<H>; typedef std::is_y<H, int> IY; template <class T> using EX = std::enable_if_t<std::is_x<T>::value>;
// functions looked up in classes, through using, with other arguments
struct K { template <class U> static U sf(); static int sg(int); template <class U> U mf(); template <class T> static std::enable_if_t<std::is_x<decltype(sf<T>())>::value> ka(T*) {} template <class T> static std::enable_if_t<std::is_x<decltype(K::sf<T>())>::value> kb(T*) {} template <class T> static auto kc(T* t) -> decltype(std::declval<T>(), sf<T>()) { return *t; } template <class T> static std::enable_if_t<std::is_x<T>::value && std::is_x<decltype(n::a<T>())>::value> kd(T*) {} };
template <class T> std::enable_if_t<std::is_x<decltype(K::sf<T>())>::value> l1(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(a<T>())>::value> l2(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(::a<T>())>::value> l3(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(w<T>())>::value> l4(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(n::w<T, 5>())>::value> l5(T*) {} template <class T, int I> std::enable_if_t<std::is_x<decltype(n::w<T, I>())>::value> l6(T*) {} template <int I> std::enable_if_t<std::is_x<decltype(n::v<I>())>::value> l7() {} template <class T, class... U> std::enable_if_t<std::is_x<decltype(n::p<T, U...>())>::value> l8(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(n::p<T, H*, T*>())>::value> l9(T*) {}
template <class T> std::enable_if_t<std::is_x<decltype(n::X<T>::template s<T>())>::value> m1(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(n::X<H>::s<T>())>::value> m2(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(n::X<T>::t())>::value> m3(T*) {} template <class T> std::enable_if_t<n::X<T>::template I<T>::k == 1> m4(T*) {} template <class T> std::enable_if_t<n::X<H>::I<T>::k == 1> m5(T*) {}
// calls
template <class T> std::enable_if_t<std::is_x<decltype((std::declval<T>())())>::value> c1(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(std::declval<T>()()())>::value> c2(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(n::a<T>(3))>::value> c3(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(n::b<T>(std::declval<T*>()))>::value> c4(T*) {} template <class T> std::enable_if_t<std::is_x<T>::value && std::is_x<decltype(n::a<H>())>::value> c5(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(std::declval<T&>())>::value> c6(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(std::declval<const T*>())>::value> c7(const T*, T*) {} template <class T> std::enable_if_t<std::is_x<decltype(std::declval<T>()(1, true, std::declval<H>()))>::value> c8(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(std::declval<T>()(n::pl(1)))>::value> c9(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(std::declval<T>()(n::dflt<int>()))>::value> ca(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(std::declval<T>()(n::v<3>()))>::value> cb(T*) {} template <class T> std::enable_if_t<std::is_x<decltype(std::declval<T>()(std::declval<int&>(), std::declval<int&>()))>::value> cc(T*) {} template <class T> auto cd(T* t) -> std::is_x<decltype(std::declval<T>()(std::declval<H&>()))>* { return nullptr; } template <class T> auto ce(T* t) -> std::is_y<decltype(std::declval<T>()), decltype(std::declval<H>())>* { return nullptr; } template <class T> std::enable_if_t<sizeof(std::declval<T>()) == 1> cf(T*) {} template <class T> std::enable_if_t<noexcept(std::declval<T>())> cg(T*) {}
template <class T, class U> std::enable_if_t<std::is_y<decltype(std::declval<T>()(std::declval<U>())), std::is_y<T, U>>::value, std::is_y<T, U>*> ch(T*, U*) { return nullptr; }
// settled members
template <class T> std::enable_if_t<IX::value && std::is_x<T>::value> s1(T*) {} template <class T> std::enable_if_t<IY::value && std::is_x<T>::value && IY::value> s2(T*) {} template <class T> std::enable_if_t<std::ic<int, 4>::value == 4 && std::is_x<T>::value> s3(T*) {} template <class T> std::enable_if_t<std::ic<E, e1>::value == e1 && std::is_x<T>::value> s4(T*) {} template <class T> std::enable_if_t<n::X<H>::I<H>::k == 1 && std::is_x<T>::value> s5(T*) {} template <class T, bool B = std::is_x<T>::value, bool C = IX::value> std::enable_if_t<B && C && std::is_x<T>::value> s6(T*) {}
// values
enum : int { ue = 3 }; struct O { enum In { oa, ob = -4 }; enum class Ic : long { x = 1L << 40 }; }; template <O::In I> struct OI {}; template <O::Ic I> struct OC {}; template <decltype(ue) U> struct UE {}; template <class T, int N = sizeof(T), bool = (N > 2)> struct DV { int z = 0; struct Q {}; }; template <class T, E e = e1> struct DE {}; template <int I, int J> struct PS { template <int K> struct Y { template <class T> static std::enable_if_t<std::is_x<T>::value> f(T*, PS<J, I>*, Y<I>*) {} }; }; template <int I> struct PS<I, I> { template <class T> static EX<T> f(T*) {} template <class T> static std::enable_if_t<std::is_x<T>::value> g(T*, PS*) {} };
template <class T> void ty(T*) requires true {} template <class T, int I, bool B, class... U> std::enable_if_t<std::is_x<T>::value> v1(T*, DV<T, I, B>*) {} template <class T> std::enable_if_t<std::is_x<T>::value> v2(T*, DV<T>*) {} template <class T> std::enable_if_t<std::is_x<T>::value> v3(T*, DV<T, 7>*, DV<T, 7>*) {} template <class T> std::enable_if_t<std::is_x<T>::value> v4(T*, DE<T>*, DV<H>*, DV<H>::Q*) {} template <class T, char C> std::enable_if_t<std::is_x<T>::value> v5(T*, std::ic<char, C>*, std::ic<int, C>*) {} template <class T, int I> std::enable_if_t<std::is_x<std::ic<int, I>>::value> v6(T*) {} template <class T, int I> std::enable_if_t<std::is_x<T>::value> v7(T*, std::ic<long, I>*, std::ic<bool, true>*) {} template <class T, T v, T... w> std::enable_if_t<std::is_x<T>::value> v8(T*) {}
void use(H* h, void* p, int* q) { auto f = [] { return [] { return 1; }; }; auto g = [](int, bool, H) { return 1; }; auto g1 = [](int) { return 1; }; auto g2 = [](int&, int&) { return 1; }; auto g3 = [](H&) { return 1; };
 K::ka(h); K::kb(h); K::kc(h); K::kd(h); l1(h); l2(h); l3(h); l4(h); l5(h); l6<H, 3>(h); l7<3>(); l8<H, int, H>(h); l9(h); m1(h); m2(h); m3(h); m4(h); m5(h); c1(&f); c2(&f); c3(h); c4(h); c5(h); c6(h); c7(h, h); c8(&g); c9(&g1); ca(&g1); cb(&g1); cc(&g2); cd(&g3); ce(h); cf((char*)p); ch(&g1, q); s1(h); s2(h); s3(h); s4(h); s5(h); s6(h);
 ty((OI<O::oa>*)p); ty((OI<O::ob>*)p); ty((OC<O::Ic::x>*)p); ty((UE<ue>*)p); ty((DV<H>*)p); ty((DV<char>::Q*)p); ty((DE<H>*)p); PS<1, 2>::Y<3>::f(h, nullptr, nullptr); PS<4, 4>::f(h); PS<5, 5>::g(h, nullptr); ty((std::ic<char, '\0'>*)p); ty((std::ic<char, '\377'>*)p); ty((std::ic<long, -9223372036854775807L - 1>*)p); v1<H, 4, true, int, H>(h, nullptr); v1<H, 4, true>(h, nullptr); v2<H>(h, nullptr); v3<H>(h, nullptr, nullptr); v4<H>(h, nullptr, nullptr, nullptr); v5<H, 'c'>(h, nullptr, nullptr); v6<H, 5>(h); v7<H, 5>(h, nullptr, nullptr); v8<int, 1, 2, 3>(q); v8<int, 1>(q); }
",
        idle: &[
            "_ZN1H2siE",
            "_ZN1K2sfI1HEET_v",
            "_ZN1K2sgEi",
            "_ZN1n1XI1HE1IIS1_E1kE",
            "_ZN1n1XI1HE1tEv",
            "_ZN1n1aI1HEET_i",
            "_ZN1n1aI1HEET_v",
            "_ZN1n1bI1HEEiPT_i",
            "_ZN1n2plEi",
            "_ZN1n4dfltIiEET_S1_",
            "_ZNSt4is_xI1HE5valueE",
            "_ZNSt4is_xIOPK1HE5valueE",
            "_ZNSt4is_xIR1HE5valueE",
            "_ZNSt4is_xIiE5valueE",
            "_ZNSt4is_yI1HiE5valueE",
            "_ZSt7declvalI1HEOT_v",
            "_ZSt7declvalIP1HEOT_v",
            "_ZSt7declvalIPK1HEOT_v",
            "_ZSt7declvalIR1HEOT_v",
            "_ZSt7declvalIRiEOT_v",
            "_ZSt7declvalIZ3useP1HPvPiEUlRS0_E_EOT_v",
            "_ZSt7declvalIZ3useP1HPvPiEUlRiS4_E_EOT_v",
            "_ZSt7declvalIZ3useP1HPvPiEUliE_EOT_v",
            "_ZSt7declvalIZ3useP1HPvPiEUlibS0_E_EOT_v",
            "_ZSt7declvalIZ3useP1HPvPiEUlvE_EOT_v",
            "_ZSt7declvalIcEOT_v",
            "_ZSt7declvalIiEOT_v",
            "_ZZ3useP1HPvPiENKUlRS_E_clES3_",
            "_ZZ3useP1HPvPiENKUlRiS3_E_clES3_S3_",
            "_ZZ3useP1HPvPiENKUliE_clEi",
            "_ZZ3useP1HPvPiENKUlibS_E_clEibS_",
        ],
        kept: &[
            (
                &[13, 14, 16],
                &[
                    "_Z2c9IZ3useP1HPvPiEUliE_ENSt9enable_ifIXsrSt4is_xIDTclcl7declvalIT_EEclL_ZN1n2plEiELi1EEEEE5valueEvE4typeEPS7_",
                    "_Z2caIZ3useP1HPvPiEUliE_ENSt9enable_ifIXsrSt4is_xIDTclcl7declvalIT_EEclL_ZN1n4dfltIiEES7_S7_EEEEE5valueEvE4typeEPS7_",
                    "_Z2cfIcENSt9enable_ifIXeqszcl7declvalIT_EELi1EEvE4typeEPS1_",
                    "_Z2l1I1HENSt9enable_ifIXsrSt4is_xIDTclsr1K2sfIT_EEEE5valueEvE4typeEPS4_",
                    "_Z2l2I1HENSt9enable_ifIXsrSt4is_xIDTcl1aIT_EEEE5valueEvE4typeEPS3_",
                    "_Z2l4I1HENSt9enable_ifIXsrSt4is_xIDTcl1wIT_EEEE5valueEvE4typeEPS3_",
                    "_Z2l8I1HJiS0_EENSt9enable_ifIXsrSt4is_xIDTcl1pIT_DpT0_EEEE5valueEvE4typeEPS3_",
                    "_Z2m1I1HENSt9enable_ifIXsrSt4is_xIDTclsrN1n1XIT_EE1sIS5_EEEE5valueEvE4typeEPS5_",
                    "_Z2m2I1HENSt9enable_ifIXsrSt4is_xIDTclsrN1n1XIS0_EE1sIT_EEEE5valueEvE4typeEPS6_",
                    "_Z2m5I1HENSt9enable_ifIXeqsrN1n1XIS0_E1IIT_EE1kLi1EEvE4typeEPS6_",
                    "_Z2s3I1HENSt9enable_ifIXaaeqL_ZNSt2icIiLi4EE5valueEELi4EsrSt4is_xIT_E5valueEvE4typeEPS5_",
                    "_Z2s4I1HENSt9enable_ifIXaaeqL_ZNSt2icI1ELS3_1EE5valueEELS3_1EsrSt4is_xIT_E5valueEvE4typeEPS6_",
                    "_Z2s5I1HENSt9enable_ifIXaaeqL_ZN1n1XIS0_E1IIS0_E1kEELi1EsrSt4is_xIT_E5valueEvE4typeEPS8_",
                    "_Z2v2I1HENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS3_P2DVIS3_XstS3_EXgtstS3_Li2EEE",
                    "_ZN1K2kaI1HEENSt9enable_ifIXsrSt4is_xIDTcl2sfIT_EEEE5valueEvE4typeEPS4_",
                    "_ZN1K2kbI1HEENSt9enable_ifIXsrSt4is_xIDTclsrS_2sfIT_EEEE5valueEvE4typeEPS4_",
                    "_ZN1K2kcI1HEEDTcmcl7declvalIT_EEcl2sfIS2_EEEPS2_",
                    "_ZN2PSILi4ELi4EE1fI1HEENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS5_",
                    "_ZNSt4is_xIZZ3useP1HPvPiENKUlvE_clEvEUlvE_E5valueE",
                ],
            ),
            (
                &[14, 16],
                &[
                    "_Z2tyI2DEI1HL1E1EEEvPT_QLb1E",
                    "_Z2tyI2DVI1HLi4ELb1EEEvPT_QLb1E",
                    "_Z2tyI2OCILN1O2IcE1099511627776EEEvPT_QLb1E",
                    "_Z2tyI2OIILN1O2InE0EEEvPT_QLb1E",
                    "_Z2tyI2OIILN1O2InEn4EEEvPT_QLb1E",
                    "_Z2tyIN2DVIcLi1ELb0EE1QEEvPT_QLb1E",
                    "_Z2tyISt2icIcLc0EEEvPT_QLb1E",
                    "_Z2tyISt2icIcLcn1EEEvPT_QLb1E",
                    "_Z2tyISt2icIlLln9223372036854775808EEEvPT_QLb1E",
                    "_Z2v1I1HLi4ELb1EJEENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS3_P2DVIS3_XT0_EXT1_EE",
                    "_Z2v1I1HLi4ELb1EJiS0_EENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS3_P2DVIS3_XT0_EXT1_EE",
                    "_Z2v8IiLi1EJEENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS2_",
                    "_Z2v8IiLi1EJLi2ELi3EEENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeEPS2_",
                ],
            ),
            (&[13], &["_Z2tyI2UEIL8._anon_03EEEvPT_"]),
            (&[14], &["_Z2tyI2UEIL8._anon_03EEEvPT_QLb1E"]),
            (&[16], &["_Z2tyI2UEILUei2ue3EEEvPT_QLb1E"]),
        ],
    },
    Form {
        name: "literals and allocators beside a form of g++ only",
        src: r"
namespace std { template <class T> T&& declval() noexcept; template <class T> struct is_x { static constexpr bool value = true; using type = T; }; template <class T, T v> struct ic { static constexpr T value = v; }; template <bool B, class T = void> struct enable_if {}; template <class T> struct enable_if<true, T> { using type = T; }; template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type; template <class T> struct allocator { static constexpr bool value = true; struct In { static constexpr bool value = true; }; template <class U> struct rebind { static constexpr bool value = true; }; }; template <class T> struct char_traits { static constexpr bool value = true; }; template <class C, class Tr = char_traits<C>, class A = allocator<C>> struct basic_string { static constexpr bool value = true; }; template <class C, class Tr = char_traits<C>> struct basic_ostream { static constexpr bool value = true; }; }
struct H { int v; int operator()(int); template <int I> struct X { static constexpr bool value = true; }; };
template <class T, T V> struct C { static constexpr bool value = true; struct Q {}; template <class U> struct I { static constexpr bool value = true; }; }; template <class T, T... V> struct CP { static constexpr bool value = true; }; template <class T, int N> struct N1 { static constexpr bool value = true; }; template <class T, bool B> struct B1 { static constexpr bool value = true; }; template <class T, long L> struct L1 { static constexpr bool value = true; }; template <class T, class U, U V> struct W { static constexpr bool value = true; }; template <class T> using C3 = C<T, 3>; template <class T, int N> using CN = C<T, N>; template <class T, class U, T V> struct Y { static constexpr bool value = true; };
// literals beside a form of g++ only
template <class T> static int a1(T, C<T, 3>*) { return 1; } template <class T> static int a2(T, C<T, 1 + 2>*) { return 1; } template <class T> static int a3(T, C<T, (3)>*) { return 1; } template <class T> static int a4(T, C<T, true>*) { return 1; } template <class T> static int a5(T, C3<T>*) { return 1; } template <class T> static int a6(T, CN<T, 3>*) { return 1; } template <class T> static int a7(T, typename C<T, 3>::Q*) { return 1; } template <class T> static int a8(T, N1<C<T, 3>, 4>*) { return 1; } template <class T> static int a9(T, CP<T, 3>*, CP<T>*) { return 1; }
template <class T> static int b1(T, N1<T, 3>*) { return 1; } template <class T> static int b2(T, B1<T, true>*, B1<T, 1>*) { return 1; } template <class T> static int b3(T, L1<T, 3>*) { return 1; } template <class T> static int b4(T, W<T, int, 3>*) { return 1; } template <class T> static int b5(T, C<int, 3>*) { return 1; } template <class T> static int b6(T, Y<int, T, 3>*) { return 1; } template <class T, int N> static int b7(T, C<int, N>*, N1<T, N>*) { return 1; } template <class T, T N> static int b8(T, C<T, N>*) { return 1; }
template <class T> static std::enable_if_t<C<T, 3>::value> c1(T) {} template <class T> static std::enable_if_t<N1<T, 3>::value> c2(T) {} template <class T> static std::enable_if_t<T::template X<3>::value> c3(T) {} template <class T> static std::enable_if_t<C<T, 3>::template I<T>::value> c4(T) {}
template <class T> requires (sizeof(T) > 1) int d1(T, C<T, 3>*) { return 1; } template <class T> requires (sizeof(T) > 1) int d2(T, N1<T, 3>*) { return 1; } template <class T> auto d3(T, C<int, 3>*) -> std::is_x<decltype(std::declval<C<T, 3>>())>* { return nullptr; } template <class T> auto d4(T) -> std::is_x<decltype(std::declval<N1<T, 3>>())>* { return nullptr; } template <class T> auto d5(T) -> std::is_x<decltype(std::declval<CP<T, 1, 2>>())>* { return nullptr; }
template <class T, T V> struct M { template <class U> static std::enable_if_t<std::is_x<U>::value> f(U, C<U, 3>*) {} template <class U> static std::enable_if_t<std::is_x<U>::value> g(U, N1<U, 3>*) {} template <class U> static std::enable_if_t<std::allocator<U>::value> h(U) {} }; template <class T> struct M1 { template <class U> static std::enable_if_t<std::is_x<U>::value> f(U, C<U, 3>*) {} };
// abbreviations of std beside a form of g++ only
template <class T> static std::enable_if_t<std::allocator<T>::value> e1(T) {} template <class T> static std::enable_if_t<std::allocator<T>::In::value> e2(T) {} template <class T> static std::enable_if_t<std::allocator<T>::template rebind<T>::value> e3(T) {} template <class T> static std::enable_if_t<std::basic_string<T>::value> e4(T) {} template <class T> static std::enable_if_t<std::basic_ostream<T>::value> e5(T) {} template <class T> static std::enable_if_t<std::is_x<std::allocator<T>>::value> e6(T) {} template <class T> static int e7(T, std::allocator<T>*, std::basic_string<T>*, std::char_traits<T>*) { return 1; } template <class T> requires (sizeof(T) > 1) std::enable_if_t<std::allocator<T>::value> e8(T) {} template <class T> std::enable_if_t<std::is_x<decltype(std::declval<T>())>::value && std::allocator<T>::value> e9(T) {} template <class T> static std::enable_if_t<std::is_x<T>::value && std::char_traits<T>::value> f1(T) {} template <class T> static std::enable_if_t<std::allocator<int>::value && std::is_x<T>::value> f2(T) {} template <class T> static auto f3(T, std::allocator<T>*) -> std::is_x<decltype(std::declval<std::allocator<T>>())>* { return nullptr; } template <class T> static std::enable_if_t<std::allocator<T>::value> f4(T, std::allocator<T>*) {} template <class T, class... U> static std::enable_if_t<std::allocator<T*>::value> f5(T, U...) {}
int use() { a1<int>(1, nullptr); a2<int>(1, nullptr); a3<int>(1, nullptr); a4<int>(1, nullptr); a5<int>(1, nullptr); a6<int>(1, nullptr); a7<int>(1, nullptr); a8<int>(1, nullptr); a9<int>(1, nullptr, nullptr); b1<int>(1, nullptr); b2<int>(1, nullptr, nullptr); b3<int>(1, nullptr); b4<int>(1, nullptr); b5<int>(1, nullptr); b6<int>(1, nullptr); b7<int, 3>(1, nullptr, nullptr); b8<int, 3>(1, nullptr); c1(1); c2(1); c3(H()); c4(1); d1<int>(1, nullptr); d2<int>(1, nullptr); d3<int>(1, nullptr); d4(1); d5(1); M<int, 4>::f<int>(1, nullptr); M<int, 4>::g<int>(1, nullptr); M<int, 4>::h<int>(1); M1<int>::f<int>(1, nullptr); e1(1); e2(1); e3(1); e4(1); e5(1); e6(1); e7<int>(1, nullptr, nullptr, nullptr); e8(1); e9(1); f1(1); f2(1); f3<int>(1, nullptr); f4<int>(1, nullptr); f5(1); return 1; }
",
        idle: &[
            "_ZN1HclEi",
            "_ZNSaIPiE5valueE",
            "_ZNSaIiE2In5valueE",
            "_ZNSaIiE5valueE",
            "_ZNSaIiE6rebindIiE5valueE",
            "_ZNSbIiSt11char_traitsIiESaIiEE5valueE",
            "_ZNSt11char_traitsIiE5valueE",
            "_ZNSt13basic_ostreamIiSt11char_traitsIiEE5valueE",
            "_ZNSt4is_xIOiE5valueE",
            "_ZNSt4is_xISaIiEE5valueE",
            "_ZNSt4is_xIiE5valueE",
            "_ZSt7declvalISaIiEEOT_v",
            "_ZSt7declvalIiEOT_v",
        ],
        kept: &[
            (
                &[13, 14, 16],
                &[
                    "_Z2a1IiEiT_P1CIS0_XLi3EEE",
                    "_Z2a3IiEiT_P1CIS0_XLi3EEE",
                    "_Z2a4IiEiT_P1CIS0_XLb1EEE",
                    "_Z2a5IiEiT_P1CIS0_XLi3EEE",
                    "_Z2a6IiEiT_P1CIS0_XLi3EEE",
                    "_Z2a7IiEiT_PN1CIS0_XLi3EEE1QE",
                    "_Z2a8IiEiT_P2N1I1CIS0_XLi3EEELi4EE",
                    "_Z2a9IiEiT_P2CPIS0_JXLi3EEEEPS1_IS0_JEE",
                    "_Z2c1IiENSt9enable_ifIXsr1CIT_XLi3EEE5valueEvE4typeES2_",
                    "_Z2c4IiENSt9enable_ifIXsrN1CIT_XLi3EEE1IIS2_EE5valueEvE4typeES2_",
                    "_Z2d3IiEPSt4is_xIDTcl7declvalI1CIT_XLi3EEEEEEES2_PS1_IiLi3EE",
                    "_Z2d5IiEPSt4is_xIDTcl7declvalI2CPIT_JXLi1EEXLi2EEEEEEEES2_",
                    "_Z2e1IiENSt9enable_ifIXsrSa5valueEvE4typeET_",
                    "_Z2e2IiENSt9enable_ifIXsrNSa2InE5valueEvE4typeET_",
                    "_Z2e3IiENSt9enable_ifIXsrNSa6rebindIT_EE5valueEvE4typeES2_",
                    "_Z2e9IiENSt9enable_ifIXaasrSt4is_xIDTcl7declvalIT_EEEE5valuesrSa5valueEvE4typeES2_",
                    "_Z2f4IiENSt9enable_ifIXsrSa5valueEvE4typeET_PSaIS3_E",
                    "_Z2f5IiJEENSt9enable_ifIXsrSaIPT_E5valueEvE4typeES1_DpT0_",
                    "_ZN1MIiLi4EE1fIiEENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeES4_P1CIS4_XLi3EEE",
                    "_ZN1MIiLi4EE1hIiEENSt9enable_ifIXsrSa5valueEvE4typeET_",
                    "_ZN2M1IiE1fIiEENSt9enable_ifIXsrSt4is_xIT_E5valueEvE4typeES4_P1CIS4_XLi3EEE",
                ],
            ),
            (
                &[14, 16],
                &[
                    "_Z2b8IiLi3EEiT_P1CIS0_XT0_EE",
                    "_Z2d1IiQgtstT_Li1EEiS0_P1CIS0_XLi3EEE",
                    "_Z2d2IiQgtstT_Li1EEiS0_P2N1IS0_Li3EE",
                    "_Z2e8IiQgtstT_Li1EENSt9enable_ifIXsrSa5valueEvE4typeES0_",
                ],
            ),
            (&[13], &["_Z2d1IiEiT_P1CIS0_XLi3EEE", "_Z2e8IiENSt9enable_ifIXsrSa5valueEvE4typeET_"]),
        ],
    },
    Form {
        name: "allocators over other parameters",
        src: r"
namespace std { template <class T> struct is_x { static constexpr bool value = true; using type = T; }; template <bool B, class T = void> struct enable_if {}; template <class T> struct enable_if<true, T> { using type = T; }; template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type; template <class T> struct allocator { static constexpr bool value = true; struct In { static constexpr bool value = true; }; }; template <class T> struct char_traits { static constexpr bool value = true; }; template <class C, class Tr = char_traits<C>, class A = allocator<C>> struct basic_string { static constexpr bool value = true; }; template <class T, class U = T> struct pair { static constexpr bool value = true; }; }
template <class T> struct Box { static constexpr bool value = true; };
template <class T, class U> static std::enable_if_t<std::allocator<U>::value> a1(T, U) {} template <class T, class U> static std::enable_if_t<std::allocator<T>::value && std::allocator<U>::value> a2(T, U) {} template <class T, class U, class V> static std::enable_if_t<std::basic_string<T, U, V>::value> a3(T, U, V) {} template <class T, class U, class V> static std::enable_if_t<std::basic_string<T, V, U>::value> a4(T, U, V) {} template <int N, class T> static std::enable_if_t<std::allocator<T>::value> a5(T) {} template <class T> static std::enable_if_t<Box<T>::value> a6(T) {} template <class T, class U> static std::enable_if_t<std::allocator<U>::In::value> a7(T, U) {} template <class T> static std::enable_if_t<std::allocator<const T>::value> a8(T) {} template <class T> static std::enable_if_t<std::allocator<Box<T>>::value> a9(T) {}
template <class T> static std::enable_if_t<Box<std::allocator<T>>::value> b1(T) {} template <class T> static std::enable_if_t<std::is_x<typename std::allocator<T>::In>::value> b2(T) {} template <class T> static int b3(T, typename std::allocator<T>::In*) { return 1; } template <class... T> static std::enable_if_t<std::allocator<int>::value> b4(T...) {} template <class T> static std::enable_if_t<std::basic_string<T, std::char_traits<T>, std::allocator<T>>::value> b5(T) {}
template <class T> struct M { template <class U> static std::enable_if_t<std::allocator<U>::value> f(U) {} template <class U> static std::enable_if_t<std::allocator<T>::value && Box<U>::value> g(U) {} template <class V, class U> static std::enable_if_t<std::allocator<U>::value> h(V, U) {} template <class U> struct I { template <class V> static std::enable_if_t<std::allocator<V>::value> k(V) {} }; };
namespace n { template <class T> struct allocator { static constexpr bool value = true; }; } template <class T> static std::enable_if_t<n::allocator<T>::value> c1(T) {}
int use() { c1(1); a1(1, 2L); a2(1, 2L); a3(1, 2, 3); a4(1, 2, 3); a5<3>(1); a6(1); a7(1, 2L); a8(1); a9(1); b1(1); b2(1); b3<int>(1, nullptr); b4(1); b5(1); M<int>::f(1); M<int>::g(1); M<int>::h(1, 2L); M<int>::I<int>::k(1); return 1; }
",
        idle: &[
            "_ZN1n9allocatorIiE5valueE",
            "_ZN3BoxISaIiEE5valueE",
            "_ZN3BoxIiE5valueE",
            "_ZNSaI3BoxIiEE5valueE",
            "_ZNSaIKiE5valueE",
            "_ZNSaIiE5valueE",
            "_ZNSaIlE2In5valueE",
            "_ZNSaIlE5valueE",
            "_ZNSbIiSt11char_traitsIiESaIiEE5valueE",
            "_ZNSbIiiiE5valueE",
            "_ZNSt4is_xINSaIiE2InEE5valueE",
        ],
        kept: &[(
            &[13, 14, 16],
            &[
                "_Z2a2IilENSt9enable_ifIXaasrSa5valuesrSaIT0_E5valueEvE4typeET_S1_",
                "_Z2b2IiENSt9enable_ifIXsrSt4is_xINSa2InEE5valueEvE4typeET_",
                "_Z2b3IiEiT_PNSaIS0_E2InE",
                "_Z2b4IJiEEvDpT_",
                "_ZN1MIiE1IIiE1kIiEENSt9enable_ifIXsrSaIT_E5valueEvE4typeES5_",
                "_ZN1MIiE1fIiEENSt9enable_ifIXsrSaIT_E5valueEvE4typeES3_",
            ],
        )],
    },
    Form {
        name: "lambdas with a static call operator",
        src: r"
int gv;
static int h() {
  int a = [] () static { return gv + 1; }();
  int b = [] { return gv + 2; }();
  int c = [] { return gv + 3; }();
  return a + b + c;
}
static int k() {
  int a = [] (char, int) static { return gv + 4; }(1, 2);
  int b = [] (int) { return gv + 5; }(1);
  return a + b;
}
static int m() { return [] (int) static { return gv + 6; }(1) + [] { return gv + 7; }(); }
auto v = [] { int x = [] () static { return gv + 8; }(); return x + [] { return gv + 9; }(); };
int w = [] () static { return gv + 10; }() + [] { return gv + 11; }();
struct S { int f = [] () static { return gv + 12; }() + [] { return gv + 13; }(); int g = [] { return gv + 14; }(); S() {} };
static int gen() { auto l = [] (auto x) static { return gv + x; }; return l(1) + l('c') + [] (auto x) { return gv - x; }(2); }
static int in() { return [] () static { static int n = gv; return n; }(); }
static int none() { return [] { return gv + 17; }() + [] (int) { return gv + 18; }(1) + [] { return gv + 19; }(); }
int use() { S s; return h() + k() + m() + v() + gen() + in() + none() + s.f; }
",
        idle: &[],
        kept: &[
            (&[13, 14, 16], &["_ZL1hv", "_ZL1kv", "_ZL1mv", "_ZL2inv", "_ZL3genv", "_ZL4nonev"]),
            (
                &[13, 14],
                &[
                    "_ZGVZZL2invENUlvE_clEvE1n",
                    "_ZN1S1fMUlvE_clEv",
                    "_ZN1wMUlvE_clEv",
                    "_ZNK1S1fMUlvE_clEv",
                    "_ZNK1wMUlvE_clEv",
                    "_ZZL1hvENKUlvE0_clEv",
                    "_ZZL1hvENKUlvE_clEv",
                    "_ZZL1hvENUlvE_clEv",
                    "_ZZL1kvENKUliE0_clEi",
                    "_ZZL1kvENUlciE_clEci",
                    "_ZZL1mvENKUlvE0_clEv",
                    "_ZZL1mvENUliE_clEi",
                    "_ZZL2invENUlvE_clEv",
                    "_ZZL3genvENKUlT_E_clIiEEDaS_",
                    "_ZZL3genvENUlT_E_clIcEEDaS_",
                    "_ZZL3genvENUlT_E_clIiEEDaS_",
                    "_ZZNK1vMUlvE_clEvENKUlvE_clEv",
                    "_ZZNK1vMUlvE_clEvENUlvE_clEv",
                    "_ZZZL2invENUlvE_clEvE1n",
                ],
            ),
        ],
    },
    Form {
        name: "a constrained parameter of a generic lambda",
        src: r"
int gv; template <class T> concept A = true;
static int h() { return []<A T>(T x) { return gv + x; }(1); }
int use() { return h(); }
",
        idle: &[],
        kept: &[(&[13, 14, 16], &["_ZL1hv"]), (&[14, 16], &["_ZZL1hvENKUlTk1AT_E_clIiEEDaS_"])],
    },
    Form {
        name: "a constrained friend template that a class defines",
        src: r"
template <class T> struct X {
  template <class U> friend void g(X, U) requires (sizeof(T) > 0) {}
};
void use() { X<int> x; g(x, 1); }
",
        idle: &[],
        kept: &[(&[14, 16], &["_ZN1XIiEF1gIiEEvS0_T_QgtstS2_Li0E"])],
    },
    Form {
        name: "closures whose signatures name closure types",
        src: r"
int gv;
static int h() {
  auto a = [] { return gv + 1; };
  auto b = [] { return gv + 3; };
  int r = [] (decltype(a) f) { return f(); }(a);
  r += [] (decltype(b) f) { return f(); }(b);
  return r + a() + b();
}
int use() { return h(); }
",
        idle: &[],
        kept: &[(
            &[13, 14, 16],
            &[
                "_ZL1hv",
                "_ZZL1hvENKUlZL1hvEUlvE0_E_clES_",
                "_ZZL1hvENKUlZL1hvEUlvE_E_clES_",
                "_ZZL1hvENKUlvE0_clEv",
                "_ZZL1hvENKUlvE_clEv",
            ],
        )],
    },
    Form {
        name: "a closure of an explicit specialization of a static variable template of a namespace",
        src: r"
int gv;
namespace n {
template <class T> static int v = 0;
template <> int v<int> = [] { return gv + 1; }();
}
template <class T> static int u = 0;
template <> int u<int> = [] { return gv + 2; }();
int use() { return n::v<int> + u<int>; }
",
        idle: &[],
        kept: &[(&[13, 14, 16], &["_ZN1n1vIiEE", "_ZNK1n1vIiEUlvE_clEv", "_ZNK1uIiEUlvE_clEv"])],
    },
    Form {
        name: "a closure of a variable with an abi tag",
        src: r#"
int gv;
[[gnu::abi_tag("zz")]] int z = [] { return gv + 1; }();
"#,
        idle: &[],
        kept: &[(&[13, 14, 16], &["_Z1zB2zz", "_ZNK1zB2zzMUlvE_clEv"])],
    },
    Form {
        name: "a literal of a dependent type beside a scoped name",
        src: r"
namespace std { template <bool B, class T = void> struct enable_if {}; template <class T> struct enable_if<true, T> { using type = T; }; template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type; }
template <class T, T V> struct C { static const bool value = true; };
template <class T, T... V> struct P { static const bool value = true; };
template <class T> std::enable_if_t<C<T, 3>::value> f(T) {}
template <class T> std::enable_if_t<P<T, 3, 4>::value> g(T) {}
void use() { f(1); g(1); }
",
        idle: &[],
        kept: &[(
            &[13, 14, 16],
            &[
                "_Z1fIiENSt9enable_ifIXsr1CIT_XLi3EEE5valueEvE4typeES2_",
                "_Z1gIiENSt9enable_ifIXsr1PIT_JXLi3EEXLi4EEEE5valueEvE4typeES2_",
            ],
        )],
    },
    Form {
        name: "a parameter converted to the type of another",
        src: r"
template <class T> struct Z { static const bool value = true; static const int n = 1; template <int V> struct W {}; };
template <bool B, class T = void> struct EI {}; template <class T> struct EI<true, T> { using type = T; };
template <bool B, class T = void> using EIt = typename EI<B, T>::type;
template <class T, class U, U V> struct D {};
template <class T, int V> struct I {};
template <class T, bool V> struct B {};
template <class T, bool... V> struct BP {};
template <class T, int V> using AB = B<T, V>;
template <class T, bool V> using AI = I<T, V>;
template <class T, bool V> constexpr bool bv() { return V; }
enum E { e0, e1 };
struct K { static const int c = 1; };
template <class T, int N> static int a0(T, B<T, N>*) { return 1; }
template <class T, int N> static int a1(T, D<T, bool, N>*) { return 1; }
template <class T, int N> static int a2(T, D<T, bool, (N)>*) { return 1; }
template <class T, int N> static int a3(T, AB<T, N>*) { return 1; }
template <class T, int N> static int a4(T, AI<T, N>*) { return 1; }
template <class T, int N> static int a5(T, B<T, N + 1>*) { return 1; }
template <class T, int N> static int a6(T, BP<T, N>*) { return 1; }
template <class T, E N> static int a7(T, B<T, N>*) { return 1; }
template <class T, int N> static typename EI<N, T>::type a8(T) { return 1; }
template <class T, int N> static EIt<N, T> a9(T) { return 1; }
template <class T, int N> static EIt<Z<T>::value, T> b0(T, B<T, N>*) { return 1; }
template <class T, bool N> static int b1(T, D<T, bool, N>*, B<T, N>*, D<T, int, N>*, I<T, N>*) { return 1; }
template <class T, E N> static int b2(T, I<T, N>*, D<T, E, N>*, D<T, int, N>*) { return 1; }
template <class T, unsigned char N> static int b3(T, I<T, N>*, D<T, long, N>*) { return 1; }
template <class T, int N> static int b4(T, B<T, N == 1>*, B<T, !N>*, B<T, N && N>*) { return 1; }
template <class T, int N> static int b5(T, B<T, Z<T>::n>*, B<T, bv<T, N>()>*) { return 1; }
template <class T, int N> static int b6(T, B<T, K::c>*) { return 1; }
void use() {
  a0<int, 1>(1, 0); a1<int, 1>(1, 0); a2<int, 1>(1, 0); a3<int, 1>(1, 0); a4<int, 1>(1, 0); a5<int, 0>(1, 0);
  a6<int, 1>(1, 0); a7<int, e1>(1, 0); a8<int, 1>(1); a9<int, 1>(1); b0<int, 1>(1, 0);
  b1<int, true>(1, 0, 0, 0, 0); b2<int, e1>(1, 0, 0, 0); b3<int, 1>(1, 0, 0); b4<int, 1>(1, 0, 0, 0);
  b5<int, 1>(1, 0, 0); b6<int, 1>(1, 0);
}
",
        idle: &["_ZN1ZIiE1nE", "_ZN1ZIiE5valueE", "_ZN1K1cE"],
        kept: &[
            (
                &[13, 14, 16],
                &[
                    "_Z2a0IiLi1EEiT_P1BIS0_XneT0_Li0EEE",
                    "_Z2a1IiLi1EEiT_P1DIS0_bXneT0_Li0EEE",
                    "_Z2a2IiLi1EEiT_P1DIS0_bXneT0_Li0EEE",
                    "_Z2a3IiLi1EEiT_P1BIS0_XneT0_Li0EEE",
                    "_Z2a5IiLi0EEiT_P1BIS0_XneplT0_Li1ELi0EEE",
                    "_Z2a6IiLi1EEiT_P2BPIS0_JXneT0_Li0EEEE",
                    "_Z2a7IiL1E1EEiT_P1BIS1_XneT0_Li0EEE",
                    "_Z2a8IiLi1EEN2EIIXneT0_Li0EET_E4typeES1_",
                    "_Z2a9IiLi1EEN2EIIXneT0_Li0EET_E4typeES1_",
                    "_Z2b0IiLi1EEN2EIIXsr1ZIT_E5valueES2_E4typeES2_P1BIS2_XneT0_Li0EEE",
                    "_Z2b4IiLi1EEiT_P1BIS0_XeqT0_Li1EEEPS1_IS0_XntT0_EEPS1_IS0_XaaT0_T0_EE",
                ],
            ),
            (&[13, 14], &["_Z2a4IiLi1EEiT_P1IIS0_XneT0_Li0EEE"]),
            (&[16], &["_Z2a4IiLi1EEiT_P1IIS0_XT0_EE"]),
        ],
    },
    Form {
        name: "specializations that differ in parentheses only",
        src: r"
template <class T> struct Z { static const bool value = true; static const int n = 1; template <int V> struct W {}; };
template <bool B, class T = void> struct EI {}; template <class T> struct EI<true, T> { using type = T; };
template <bool B, class T = void> using EIt = typename EI<B, T>::type;
template <class T, class U, U V> struct D {};
template <class T, int V> struct I {};
template <class T, bool V> struct B {};
template <class T, bool... V> struct BP {};
template <class T, int V> using AB = B<T, V>;
template <class T, bool V> using AI = I<T, V>;
template <class T, bool V> constexpr bool bv() { return V; }
template <class T, int N> static int p0(T, I<T, N>*, I<T, (N)>*) { return 1; }
template <class T, int N> static int p1(T, D<T, unsigned, N>*, D<T, unsigned, (N)>*) { return 1; }
template <class T, int N> static EIt<Z<T>::value, T> p2(T, I<T, N>*, const I<T, (N)>*) { return 1; }
template <class T, bool N> static EIt<N, T> p3(T, EIt<(N), T>*) { return 1; }
template <class T, bool N> static int p4(T, B<T, N && Z<T>::value>*, B<T, (N) && Z<T>::value>*) { return 1; }
template <class T, int N> static int p5(T, typename Z<T>::template W<N>*, typename Z<T>::template W<(N)>*) { return 1; }
template <class T, int N> static int q0(T, I<T, (N)>*, I<T, (N)>*) { return 1; }
template <class T, bool N> static EIt<N, T> q1(T, B<T, N>*, const B<T, N>*) { return 1; }
template <class T, bool N, bool M> static int q2(T, B<T, M>*, B<T, (N)>*, B<int, N>*) { return 1; }
void use() {
  p0<int, 1>(1, 0, 0); p1<int, 1>(1, 0, 0); p2<int, 1>(1, 0, 0); p3<int, true>(1, 0); p4<int, true>(1, 0, 0);
  p5<int, 1>(1, 0, 0); q0<int, 1>(1, 0, 0); q1<int, true>(1, 0, 0); q2<int, true, true>(1, 0, 0, 0);
}
",
        idle: &["_ZN1ZIiE1nE", "_ZN1ZIiE5valueE"],
        kept: &[(
            &[13, 14, 16],
            &[
                "_Z2p0IiLi1EEiT_P1IIS0_XT0_EES3_",
                "_Z2p1IiLi1EEiT_P1DIS0_jXT0_EES3_",
                "_Z2p2IiLi1EEN2EIIXsr1ZIT_E5valueES2_E4typeES2_P1IIS2_XT0_EEPKS7_",
                "_Z2p3IiLb1EEN2EIIXT0_ET_E4typeES1_PS3_",
                "_Z2p4IiLb1EEiT_P1BIS0_XaaT0_sr1ZIS0_E5valueEES5_",
                "_Z2p5IiLi1EEiT_PN1ZIS0_E1WIXT0_EEES5_",
            ],
        )],
    },
];
