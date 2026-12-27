// The members of closure types.
int sink(int);
struct N { N(); N(const N&); N(N&&); ~N(); int v; };
template <class F> int copy(F f) { F g(f); F h(static_cast<F&&>(g)); return h(1); }
template <class F> int pointer(F f) { int (*p)(int) = f; return p(1); }
inline int in_function() {
    N n;
    auto a = [n](int x) { return x + n.v; };
    auto b = [m = N()](int x) mutable { return x + m.v; };
    auto c = [](int x) { return x; };
    auto d = [](auto x) { return x; };
    auto e = [n](auto x) { return x + n.v; };
    int (*q)(int) = c; int (*r)(int) = d; int (*s)(int) = +c;
    return copy(a) + copy(b) + q(1) + r(1) + s(1) + pointer(c) + pointer(d) + copy(e);
}
template <class T> int in_template(T t) {
    N n; auto a = [n](T x) { return (int)x + n.v; }; auto c = [](T x) { return (int)x; };
    int (*q)(T) = c; return copy(a) + q(t);
}
struct S { int m() { N n; auto a = [n](int x) { return x + n.v; };
    int (*q)(int) = [](int x) { return x; };
    return copy(a) + q(1); } };
inline auto held = [n = N()](int x) { return x + n.v; };
inline int (*plain)(int) = [](int x) { return x; };
namespace n { inline auto held = [n = N()](int x) { return x + n.v; }; }
int use() { return in_function() + in_template(1) + in_template('c')
    + S().m() + copy(held) + plain(1) + copy(n::held); }
// idle _Z4sinki _ZN1NC2EOS_ _ZN1NC2ERKS_ _ZN1N{C2,D2}Ev _ZN1S{C1,C2,C5}Ev
// idle _ZN5plainMUliE_{D1,D2,D5}Ev _ZZ11in_functionvENUlT_E_{C1,C2,C5}EOS0_
// idle _ZZ11in_functionvENUlT_E_{C1,C2,C5}ERKS0_ _ZZ11in_functionvENUlT_E_{C1,C2,C5,D1,D2,D5}Ev
// idle _ZZ11in_functionvENUliE1_{C1,C2,C5}EOS_ _ZZ11in_functionvENUliE1_{C1,C2,C5}ERKS_
// idle _ZZ11in_functionvENUliE1_{C1,C2,C5,D1,D2,D5}Ev _ZZ11in_templateIcEiT_ENUlcE0_{D1,D2,D5}Ev
// idle _ZZ11in_templateIiEiT_ENUliE0_{D1,D2,D5}Ev _ZZN1S1mEvENUliE0_{D1,D2,D5}Ev
// left _Z4copyIZ11in_functionvEUlT_E3_EiS0_
// left _Z7pointerIZ11in_functionvEUlT_E2_EiS0_
// left _ZN1n4heldMUliE_C1EOS0_
// left _ZN1n4heldMUliE_C1ERKS0_
// left _ZN1n4heldMUliE_C2EOS0_
// left _ZN1n4heldMUliE_C2ERKS0_
// left _ZN4heldMUliE_C1EOS_
// left _ZN4heldMUliE_C1ERKS_
// left _ZN4heldMUliE_C2EOS_
// left _ZN4heldMUliE_C2ERKS_
// left _ZN5plainMUliE_4_FUNEi
// left _ZZ11in_functionvENKUlT_E2_clIiEEDaS_
// left _ZZ11in_functionvENKUlT_E3_clIiEEDaS_
// left _ZZ11in_functionvENUlT_E2_4_FUNIiEEDTcldtdeLKPKS0_0EonclIS_EscOS_fp_EES_
// left _ZZ11in_functionvENUlT_E3_C1EOS0_
// left _ZZ11in_functionvENUlT_E3_C1ERKS0_
// left _ZZ11in_functionvENUlT_E3_C2EOS0_
// left _ZZ11in_functionvENUlT_E3_C2ERKS0_
// left _ZZ11in_functionvENUlT_E3_D1Ev
// left _ZZ11in_functionvENUlT_E3_D2Ev
// left _ZZ11in_functionvENUlT_E_4_FUNIiEEDTcldtdeLKPKS0_0EonclIS_EscOS_fp_EES_
// left _ZZ11in_functionvENUliE1_4_FUNEi
// left _ZZ11in_templateIcEiT_ENUlcE0_4_FUNEc
// left _ZZ11in_templateIiEiT_ENUliE0_4_FUNEi
// left _ZZN1S1mEvENUliE0_4_FUNEi
