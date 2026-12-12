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
// A name in the body of a lambda that is not generic, written outside a function body of a template (or in a
// local class in one), has no instantiation unit: used, pattern-unheld.
template <int *> struct TP {};
constexpr int ob1() { return 1; }
constexpr int ot1() { return 1; }
int ogv1;
void oc1(int *);
constexpr int ob2() { return 1; }
constexpr int ot2() { return 1; }
int ogv2;
void oc2(int *);
constexpr int ob3() { return 1; }
constexpr int ot3() { return 1; }
int ogv3;
void oc3(int *);
constexpr int ob4() { return 1; }
constexpr int ot4() { return 1; }
int ogv4;
void oc4(int *);
constexpr int ob5() { return 1; }
constexpr int ot5() { return 1; }
int ogv5;
void oc5(int *);
constexpr int ob6() { return 1; }
constexpr int ot6() { return 1; }
int ogv6;
void oc6(int *);
constexpr int ob7() { return 1; }
constexpr int ot7() { return 1; }
int ogv7;
void oc7(int *);
// 1: variable template initializer
template <class T> auto ov1 = [] {
  int a[ob1()]; TA<ot1()> x; TP<&ogv1> y; int c __attribute__((cleanup(oc1))) = 0;
  (void)a; (void)x; (void)y; (void)c; return 0; };
int ou1() { return ov1<int>(); }
// 2: static inline member of a class template
template <class T> struct OS2 { static inline auto l = [] {
  int a[ob2()]; TA<ot2()> x; TP<&ogv2> y; int c __attribute__((cleanup(oc2))) = 0;
  (void)a; (void)x; (void)y; (void)c; return 0; }; };
int ou2() { return OS2<int>::l(); }
// 3: default argument of a function template
template <class T> int of3(int (*p)() = [] {
  int a[ob3()]; TA<ot3()> x; TP<&ogv3> y; int c __attribute__((cleanup(oc3))) = 0;
  (void)a; (void)x; (void)y; (void)c; return 0; }) { return p(); }
int ou3() { return of3<int>(); }
// 4: DMI of a class template
template <class T> struct OS4 { int (*p)() = [] {
  int a[ob4()]; TA<ot4()> x; TP<&ogv4> y; int c __attribute__((cleanup(oc4))) = 0;
  (void)a; (void)x; (void)y; (void)c; return 0; }; };
int ou4() { return OS4<int>{}.p(); }
// 5: default template argument
template <class T, auto F = [] {
  int a[ob5()]; TA<ot5()> x; TP<&ogv5> y; int c __attribute__((cleanup(oc5))) = 0;
  (void)a; (void)x; (void)y; (void)c; return 0; }> int of5() { return F(); }
int ou5() { return of5<int>(); }
// 6: a lambda nested in such a lambda
template <class T> auto ov6 = [] { return [] {
  int a[ob6()]; TA<ot6()> x; TP<&ogv6> y; int c __attribute__((cleanup(oc6))) = 0;
  (void)a; (void)x; (void)y; (void)c; return 0; }(); };
int ou6() { return ov6<int>(); }
// 7: a local class inside one
template <class T> auto ov7 = [] { struct L { static int g() {
  int a[ob7()]; TA<ot7()> x; TP<&ogv7> y; int c __attribute__((cleanup(oc7))) = 0;
  (void)a; (void)x; (void)y; (void)c; return 0; } }; return L::g(); };
int ou7() { return ov7<int>(); }
// Controls, used with an instantiated unit: generic lambdas in the same places, a lambda in a function body, a
// member template, an out-of-line member, an explicit instantiation, a virtual member.
constexpr int kb1() { return 1; }
constexpr int kt1() { return 1; }
int kgv1;
void kc1(int *);
constexpr int kb2() { return 1; }
constexpr int kt2() { return 1; }
int kgv2;
void kc2(int *);
constexpr int kb3() { return 1; }
constexpr int kt3() { return 1; }
int kgv3;
void kc3(int *);
constexpr int kb4() { return 1; }
constexpr int kt4() { return 1; }
int kgv4;
void kc4(int *);
constexpr int kb5() { return 1; }
constexpr int kt5() { return 1; }
int kgv5;
void kc5(int *);
constexpr int kb6() { return 1; }
constexpr int kt6() { return 1; }
int kgv6;
void kc6(int *);
constexpr int kb7() { return 1; }
constexpr int kt7() { return 1; }
int kgv7;
void kc7(int *);
constexpr int kb8() { return 1; }
constexpr int kt8() { return 1; }
int kgv8;
void kc8(int *);
#define KBODY(n) int a[kb##n()]; TA<kt##n()> x; TP<&kgv##n> y; int c __attribute__((cleanup(kc##n))) = 0; \
  (void)a; (void)x; (void)y; (void)c;
// 1: generic lambda in a variable template initializer
template <class T> auto kg1 = [](auto) { KBODY(1) return 0; };
int ku1() { return kg1<int>(0); }
// 2: generic lambda in a static inline member
template <class T> struct KS2 { static inline auto l = [](auto) { KBODY(2) return 0; }; };
int ku2() { return KS2<int>::l(0); }
// 3: a lambda in a function body
template <class T> int kf3() { return [] { KBODY(3) return 0; }(); }
int ku3() { return kf3<int>(); }
// 4: a member template
struct KS4 { template <class T> int m() { KBODY(4) return 0; } };
int ku4() { return KS4{}.m<int>(); }
// 5: an out-of-line member of a class template
template <class T> struct KS5 { int m(); };
template <class T> int KS5<T>::m() { KBODY(5) return 0; }
int ku5() { return KS5<int>{}.m(); }
// 6: explicit instantiation
template <class T> int kf6() { KBODY(6) return 0; }
template int kf6<int>();
// 7: a virtual member of a class template
template <class T> struct KS7 { virtual int m() { KBODY(7) return 0; } };
KS7<int> ks7;
// 8: generic lambda in a default argument
template <class T> int kf8(int (*p)(int) = [](auto) { KBODY(8) return 0; }) { return p(0); }
int ku8() { return kf8<int>(); }
