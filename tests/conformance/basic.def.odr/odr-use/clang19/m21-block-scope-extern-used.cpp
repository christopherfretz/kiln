// WP-5133 odr-use matrix, M21 (used twin): [basic.def.odr]/5, [temp.inst]: a block-scope `extern` in a template names the namespace-scope variable, declared before or after the template.
// Spec: spec/ast.md §29.6.5 (D3, declared-from edges); each namespace-scope variable an instantiation uses is used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m21-block-scope-extern-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
template <int *> struct X {};
template <const int &> struct XR {};
// Declared at namespace scope before the template: the block-scope
// declaration names the namespace-scope variable itself.
int ge;
int gc;
int gd;
template <class T> int f1() { extern int ge; X<&ge> x; (void)x; return 0; }
int u1 = f1<int>();
template <class T> int f3() { extern int gc; int a[&gc != nullptr ? 2 : 1]; return (int)sizeof a; }
int u3 = f3<int>();
template <class T> int f4() { extern int gd; return [](auto) { X<&gd> x; (void)x; return 0; }(1); }
int u4 = f4<int>();
// First declared in the template: the template's declaration is an entity
// of its own, and the instantiation's declaration declares the
// namespace-scope variable (a declared-from edge).
template <class T> int p1() { extern int ha; X<&ha> x; (void)x; return 0; }
int v1 = p1<int>();
int ha;
template <class T> int p3() { extern int hc; return hc; }
int v3 = p3<int>();
int hc;
template <class T> int p6() { extern int hf; int a[&hf != nullptr ? 2 : 1]; return (int)sizeof a; }
int hf;
int v6 = p6<int>();
template <class T> int p7() { extern int hg; return [](auto) { X<&hg> x; (void)x; return 0; }(1); }
int v7 = p7<int>();
int hg;
namespace N {
template <class T> int p9() { extern int hi; X<&hi> x; (void)x; return 0; }
int hi;
} // namespace N
int v9 = N::p9<int>();
template <class T> struct C { int m() { extern int hj; X<&hj> x; (void)x; return 0; } };
int hj;
int v10 = C<int>().m();
template <class T> int two() { extern int hk; X<&hk> x; (void)x; return 0; }
int w1 = two<int>() + two<long>();
int hk;
template <class T> int two_a() { extern int hm; X<&hm> x; (void)x; return 0; }
template <class T> int two_b() { extern int hm; return 0; }
int w2 = two_b<int>() + two_a<int>();
int hm;
template <class T> int ex1() { extern int hn; return [] { X<&hn> x; (void)x; return 0; }(); }
int w3 = ex1<int>();
int hn;
template <class T> int ex2() {
  struct L { int m() { extern int ho; X<&ho> x; (void)x; return 0; } };
  return L().m();
}
int w4 = ex2<int>();
int ho;
template <class T> int ex3() { extern int hp[2]; X<&hp[1]> x; X<hp> y; (void)x; (void)y; return 0; }
int w5 = ex3<int>();
int hp[2];
template <class T> int ex4() { extern const int hq; XR<hq> x; (void)x; return 0; }
int w6 = ex4<int>();
extern const int hq = 3;
namespace M {
template <class T> int ex5() { extern int hr; X<&hr> x; (void)x; return 0; }
} // namespace M
int w7 = M::ex5<int>();
namespace M { int hr; }
