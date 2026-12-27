// Deduced return types of members and closures.
struct __attribute__((abi_tag("t"))) T { int v; };
template <class X> struct A { X x; };
struct M {
    template <class X> auto m(X) { return T(); }
    template <class X> static decltype(auto) s(X) { return A<T>(); }
    template <class X> auto w(X x) { return x; }
    auto operator()(int) { return T(); }
    template <class X> auto operator+(X) { return T(); }
};
template <class X> struct N {
    template <class Y> auto m(Y) { return T(); }
    template <class Y> auto k(Y) { return X(); }
    auto z(int) { return A<X>(); }
};
inline int f() {
    auto g = [](auto x) { return T(); }; auto h = [](auto x) { return x; };
    auto i = [](auto x) -> decltype(auto) { return T(); }; T t;
    return g(1).v + h(1) + h(t).v + i(1).v;
}
template <class X> auto id(X x) { return x; }
template <class X> auto pt(X* x) { return A<X*>(); }
template <class X> auto* pq(X* x) { return new T; }
template <class X> auto v = [](auto x) { return x; };
template <class X> auto q(X) { return [](auto) { return X(); }; }
template <class X> auto self(X x) { struct L { X x; }; return L{x}; }
template <class X> auto lt(X x) {
    struct L { X g() { return X(); } auto h() { return X(); } }; return L().h();
}
int use() {
    M m; m.m(1); M::s(1); T t; m.w(t); m(1); m + 1; N<int> n; n.m(1); n.k(1); n.z(1); N<T> o;
    o.m(1); o.k(1); o.z(1); id(t); id(1); pt(&t); pt("c"); pq(&t); int i = 0; pq(&i); v<int>(1);
    v<int>(t); q(1)(1); q(t)(1); self(1); self(t); lt(1); lt(t); return f();
}
// idle _ZN1AI1TB1tE{C1,C2,C5}Ev _ZN1AIP1TB1tE{C1,C2,C5}Ev _ZN1AIPKcE{C1,C2,C5}Ev
// idle _ZN1AIiE{C1,C2,C5}Ev _ZN1M{C1,C2,C5,D1,D2,D5}Ev _ZN1NI1TB1tE{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN1NIiE{C1,C2,C5,D1,D2,D5}Ev _ZN1TB1t{C1,C2,C5}EOS_ _ZN1TB1t{C1,C2,C5}ERKS_
// idle _ZN1TB1t{C1,C2,C5,D1,D2,D5}Ev _ZZ1fvENUlT_E0_{D1,D2,D5}Ev _ZZ1fvENUlT_E1_{D1,D2,D5}Ev
// idle _ZZ1fvENUlT_E_{D1,D2,D5}Ev _ZZ2ltIiEDaT_EN1L{C1,C2,C5}Ev _ZZ2ltIiEDaT_EN1L1gEv _ZdaPv
// idle _ZdaPvSt11align_val_t _ZdaPvm _ZdaPvmSt11align_val_t _ZdlPv _ZdlPvSt11align_val_t _ZdlPvm
// idle _ZdlPvmSt11align_val_t _Znam _ZnamSt11align_val_t _ZnwmSt11align_val_t
// left _Z1qI1TB1tEDaT_
// left _Z1qIiEDaT_
// left _Z1vIiE
// left _Z2idI1TB1tEDaT_
// left _Z2ltI1TB1tEDaT_
// left _Z2pqI1TB1tEPDaPT_
// left _Z2pqIiEPDaPT_
// left _Z2ptI1TB1tEDaPT_
// left _Z4selfI1TB1tEDaT_
// left _Z4selfIiEDaT_
// left _ZN1M1mIiEEDaT_
// left _ZN1M1sIiEEDcT_
// left _ZN1M1wI1TB1tEEDaT_
// left _ZN1MplIiEEDaT_
// left _ZN1NI1TB1tE1kIiEEDaT_
// left _ZN1NI1TB1tE1mIiEEDaT_
// left _ZN1NIiE1mIiEEDaT_
// left _ZNK1vIiEUlT_E_clI1TB1tEEDaS1_
// left _ZNK1vIiEUlT_E_clIiEEDaS1_
// left _ZZ1fvENKUlT_E0_clI1TB1tEEDaS_
// left _ZZ1fvENKUlT_E1_clIiEEDcS_
// left _ZZ1fvENKUlT_E_clIiEEDaS_
// left _ZZ1qI1TB1tEDaT_ENKUlS1_E_clIiEEDaS1_
// left _ZZ1qIiEDaT_ENKUlS0_E_clIiEEDaS0_
// left _ZZ2ltI1TB1tEDaT_EN1L1hEv
