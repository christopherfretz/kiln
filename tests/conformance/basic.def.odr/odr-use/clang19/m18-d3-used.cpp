// WP-5133 odr-use matrix, M18 (used twin): D3: a non-dependent name kept by an instantiated template is used, also where the instantiation does not mark it again.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m18-d3-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
constexpr int b1() { return 2; }
constexpr int t1() { return 1; }
void c1(int *);
constexpr int dt1() { return 3; }
constexpr bool nx1() { return true; }
constexpr bool cn1() { return true; }
void body1();
void lt1();
void lm1();
void gl1();
void mt1();
void fr1();
template <int> struct TA {};
template <class T> void arr() { int a[b1()]; (void)a; }            // array bound
template <class T> void targ() { TA<t1()> x; (void)x; }            // template argument of a local's type
template <class T> void cln() { int c __attribute__((cleanup(c1))) = 0; }
template <class T, int N = dt1()> int dta() { return N; }          // default template argument
template <class T> void nxs() noexcept(nx1()) {}                   // noexcept-specifier
template <class T> requires (cn1()) void cons() {}                 // constraint
template <class T> void bod() { body1(); }                         // a name in the body
template <class T> void loc() { struct L { void m() { lt1(); } }; L().m(); } // local class
template <class T> void lam() { [] { lm1(); }(); }                 // lambda
template <class T> void glam() { [](auto) { gl1(); }(0); }         // generic lambda
template <class T> struct MC {
  template <class U> void g() { mt1(); }                          // member template
  friend void fr(MC) { fr1(); }                                    // friend defined in the class
};
void user() {
  arr<int>();
  targ<int>();
  cln<int>();
  dta<int>();
  nxs<int>();
  cons<int>();
  bod<int>();
  loc<int>();
  lam<int>();
  glam<int>();
  MC<int>().g<long>();
  fr(MC<int>());
}
