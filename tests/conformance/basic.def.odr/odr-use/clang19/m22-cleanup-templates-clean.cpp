// WP-5133 odr-use matrix, M22 (clean twin): a `cleanup` function of a member no instantiation defines.
// Spec: spec/ast.md §29.6.5 (D3); the instantiation's member template is not used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m22-cleanup-templates-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
// A member template of the current instantiation named by the function of a `cleanup` attribute in a
// member that no instantiation defines: the instantiation's member template answers not-used.
template <class T> struct Q {
  template <class U> static void a(int *) {}
  template <class U> static void b(int *) {}
  int m() {
    int v1 __attribute__((cleanup(a<int>))) = 0;
    int v2 __attribute__((cleanup(Q::b<int>))) = 0;
    return v1 + v2;
  }
};
Q<int> q;
// The same in a member template, a nested class and a lambda no instantiation defines, and the other
// kept positions (an array bound, a template argument) in a member no instantiation defines.
template <void (*)(int *)> struct TF {};
template <class T> struct Q2 {
  template <class U> static void a(int *) {}
  template <class U> static void b(int *) {}
  template <class U> static void c(int *) {}
  template <class U> static void d(int *) {}
  template <class U> static void e(int *) {}
  template <class V> int m() { int v __attribute__((cleanup(Q2<T>::template a<int>))) = 0; return v; }
  struct N { int m() { int v __attribute__((cleanup(b<int>))) = 0; return v; } };
  int l() { return [] { int v __attribute__((cleanup(c<int>))) = 0; return v; }(); }
  int k() { int x[&d<int> != nullptr ? 2 : 1]; TF<&Q2::e<int>> y; (void)y; return (int)sizeof x; }
};
Q2<int> q2;
Q2<int>::N n2;
