// Deduced return types with abi tags, by scope.
struct __attribute__((abi_tag("t"))) T { int v; };
namespace n {
    template <class X> auto m(X) { return T(); }
    inline namespace i { template <class X> auto k(X) { return T(); } }
}
namespace std {
    template <class X> auto m(X) { return T(); }
    inline namespace __x { template <class X> auto k(X) { return T(); } }
}
namespace { template <class X> auto q(X) { return T(); } }
extern "C++" { template <class X> auto r(X) { return T(); } }
template <class X> static auto s(X) { return T(); }
struct F { template <class X> friend auto fr(X, F) { return T(); } };
template <class X> auto u(X, T*) { return T(); }
template <class X, class Y> auto w(X) { return Y(); }
template <class X> decltype(auto) dc(X) { static T t; return (t); }
template <class X> [[gnu::abi_tag("t")]] auto ta(X) { return T(); }
template <class X> [[gnu::abi_tag("q")]] auto tb(X) { return T(); }
template <class X> auto ea(X) { return T(); }
template auto ea<long>(long);
template <> auto ea<char>(char) { return T(); }
int use() {
    n::m(1); n::k(1); std::m(1); std::k(1); q(1); r(1); s(1); fr(1, F()); u(1, 0); w<int, T>(1);
    dc(1); ta(1); tb(1); ea(1); ea('c'); return 0;
}
// idle _ZN1F{C1,C2,C5}Ev _ZN1TB1t{C1,C2,C5,D1,D2,D5}Ev
// left _Z1rIiEDaT_
// left _Z1sIiEDaT_
// left _Z1uIiEDaT_P1TB1t
// left _Z1wIi1TB1tEDaT_
// left _Z2dcIiEDcT_
// left _Z2eaIcEDaT_
// left _Z2eaIiEDaT_
// left _Z2eaIlEDaT_
// left _Z2frIiEDaT_1F
// left _Z2taIiEDaT_
// left _Z2tbIiEDaT_
// left _ZN12_GLOBAL__N_11qIiEEDaT_
// left _ZN1n1i1kIiEEDaT_
// left _ZN1n1mIiEEDaT_
// left _ZNSt3__x1kIiEEDaT_
// left _ZSt1mIiEDaT_
// left _ZZ2dcIiEDcT_E1tB1t
