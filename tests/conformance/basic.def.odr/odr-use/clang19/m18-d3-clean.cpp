// WP-5133 odr-use matrix, M18 (clean twin): D3: a non-dependent name kept by an instantiated template is used, also where the instantiation does not mark it again.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m18-d3-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
constexpr int b1() { return 2; }
constexpr int t1() { return 1; }
void c1(int *);
void body1();
void lt1();
void lm1();
void gl1();
void mt1();
void fr1();
template <int> struct TA {};
template <class T> void arr() { int a[b1()]; (void)a; }
template <class T> void targ() { TA<t1()> x; (void)x; }
template <class T> void cln() { int c __attribute__((cleanup(c1))) = 0; }
template <class T> void bod() { body1(); }
template <class T> void loc() { struct L { void m() { lt1(); } }; L().m(); }
template <class T> void lam() { [] { lm1(); }(); }
template <class T> void glam() { [](auto) { gl1(); }(0); }
template <class T> struct MC {
  template <class U> void g() { mt1(); }
  friend void fr(MC) { fr1(); }
};
MC<int> mc; // the class is instantiated, its member template and friend are not
