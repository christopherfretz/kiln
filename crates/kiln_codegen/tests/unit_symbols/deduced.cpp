// Deduced return types, abi tags among them.
int sink(int);
namespace n {
    struct S { int q; };
    template <class T> struct A { T v; T get() { return v; } };
    template <class T> struct lim { static int digits; };
    template <class T> int lim<T>::digits = sink(1);
}
template <class T> int t1(T) { return 1; }
template <class T> int t2(T*, n::A<T>) { return 1; }
struct __attribute__((abi_tag("t"))) T { int v; };
auto tg1(int) { return T(); }
inline auto tg2(T*) { return T(); }
template <class X> auto tg3(X) { return T(); }
struct W { auto m() { return T(); } decltype(auto) n(T& t) { return (t); } };
template <class X> struct WW { auto m(X) { return X(); } };
static auto tg4() { return T(); }
inline auto tg5() { static T s; auto l = [] { return T(); }; l(); return s; }
inline int tg6() { auto l = [] { return T(); }; return l().v; }
template <class T> auto a1(T t) { return t; }
template <class T> decltype(auto) a2(T& t) { return (t); }
template <class T> auto* a3(T* t) { return t; }
template <class T> const auto& a4(const T& t) { return t; }
template <class T> auto&& a5(T&& t) { return (T&&)t; }
template <class T> auto a6(T t, T* p) -> n::A<T> { return {}; }
template <class T, class U> decltype(auto) a7(const U& u) { return T(u); }
template <class T> auto a8(n::A<T>*, T) { return n::A<T>(); }
auto na(int) { return 1; }
decltype(auto) nb(n::S* s) { return s; }
inline auto nc() { return n::S(); }
struct M {
    auto m1(int) { return 1; }
    template <class T> auto m2(T) { return n::S(); }
    template <class T> decltype(auto) m3(T) const { return 1; }
    template <class T> static auto m4(T) { return 1; }
    template <class T> auto operator()(T) const { return 1; }
};
template <class T> struct X {
    auto g(T) { return 1; }
    decltype(auto) h() { return *this; }
    template <class U> auto k(U, T) { return U(); }
};
inline int lam() {
    auto l = [](auto x) { return x; }; auto k = [](auto... x) -> decltype(auto) { return 1; };
    auto m = [](auto* p, int) { return *p; }; auto q = []<class T>(T t) { return t; }; int i = 0;
    return l(1) + l('c') + k(1, 'c') + k() + m(&i, 1) + q(1) + t1(l);
}
int ab(auto x) { return 1; }
auto ac(auto* p, auto... r) { return 1; }
namespace { template <class T> auto an(T) { return 1; } }
int use() {
    int i = 1; M m; X<int> x; tg1(1); tg2(0); tg3(1); W().m(); T t; W().n(t); WW<int>().m(1);
    WW<T>().m(t); tg4(); tg5(); tg6(); a1(1); a1(n::S()); a2(i); a3(&i); a4(i); a5(i); a5(1);
    a6(1, &i); a7<long>(1); a8((n::A<int>*)0, 1); m.m1(1); m.m2(1); m.m3('c'); M::m4(1); m(1);
    x.g(1); x.h(); x.k('c', 1); lam(); ab(1); ac(&i, 1, 'c'); ac(&i); an(1); nc(); return 0;
}
// idle _Z4sinki _ZN1M{C1,C2,C5,D1,D2,D5}Ev _ZN1TB1t{C1,C2,C5}EOS_ _ZN1TB1t{C1,C2,C5}ERKS_
// idle _ZN1TB1t{C1,C2,C5,D1,D2,D5}Ev _ZN1W{C1,C2,C5}Ev _ZN1XIiE{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN1n1AIiE{C1,C2,C5}Ev _ZN1n1AIiE3getEv _ZN1n1S{C1,C2,C5}EOS0_ _ZN1n1S{C1,C2,C5}ERKS0_
// idle _ZN1n1S{C1,C2,C5}Ev _ZN2WWI1TB1tE{C1,C2,C5}Ev _ZN2WWIiE{C1,C2,C5}Ev
// idle _ZZ3lamvENUlDpT_E_{D1,D2,D5}Ev _ZZ3lamvENUlPT_iE_{D1,D2,D5}Ev
// idle _ZZ3lamvENUlT_E_{C1,C2,C5}EOS0_ _ZZ3lamvENUlT_E_{C1,C2,C5}ERKS0_
// idle _ZZ3lamvENUlT_E_{C1,C2,C5,D1,D2,D5}Ev _ZZ3lamvENUlTyT_E_{D1,D2,D5}Ev
// left _Z3tg3IiEDaT_
// left _ZL3tg4v
// left _ZZ3lamvENKUlDpT_E0_clIJEEEDcS0_
// left _ZZ3lamvENKUlDpT_E0_clIJicEEEDcS0_
// left _ZZ3lamvENKUlPT_iE1_clIiEEDaS0_i
// left _ZZ3lamvENKUlT_E2_clIiEEDaS_
// left _ZZ3tg5B1tvE1s
// left _ZZ3tg5B1tvENKUlvE_clEv
// left _ZZ3tg6vENKUlvE_clB1tEv
