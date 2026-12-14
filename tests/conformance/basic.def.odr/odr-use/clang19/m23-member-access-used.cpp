// WP-5133 odr-use matrix, M23 (used twin): [basic.def.odr]/5: a static data member named by a class member access, in and outside a template definition.
// Spec: spec/ast.md §29.6.5 (D3), spec/sema.md §5.2 (mark sites); each static data member is used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m23-member-access-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
template <int *> struct X {};
template <int (*)()> struct Y {};
struct S {
  static int sa, sb, sc, sd, se, sg, sh;
  static int fa();
  static int fb();
  static int fc();
  template <class U> static int svt;
};
template <class U> int S::svt = 0;
template <class U> int vt = 0;
S gs;
// Outside a template: the address is taken where it is written.
int n1(S s) { X<&s.sa> x; (void)x; return 0; }
int n2() { X<&gs.sb> x; (void)x; return 0; }
int n3(S s) { Y<&s.fa> y; Y<s.fb> z; (void)y; (void)z; return 0; }
int n5() { int a[&gs.sg != nullptr ? 2 : 1]; return (int)sizeof a; }
// In a template definition: the pattern witness of a static data member
// named by a class member access.
template <class T> int t1(S s) { X<&s.sc> x; (void)x; return 0; }
int u1 = t1<int>(S());
template <class T> int t2() { X<&gs.sd> x; (void)x; return 0; }
int u2 = t2<int>();
template <class T> int t3() { X<&gs.se> x; (void)x; return 0; }
template <class T> int t4() { Y<&gs.fc> y; (void)y; return 0; }
int u4 = t4<int>();
template <class T> int t6() { int a[&gs.sh != nullptr ? 2 : 1]; return (int)sizeof a; }
int u6 = t6<int>();
template <class T> int t7() { X<&vt<int>> x; X<&S::svt<int>> y; X<&gs.svt<long>> z; (void)x; (void)y; (void)z; return 0; }
int u7 = t7<int>();
int u3 = t3<int>(); // an instantiated unit holds the witness
