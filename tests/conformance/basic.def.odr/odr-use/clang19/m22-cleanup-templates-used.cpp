// WP-5133 odr-use matrix, M22 (used twin): the `cleanup` attribute copied to an instantiated variable calls the function the instantiation declared from the one it names.
// Spec: spec/ast.md §29.6.5 (D3); each such function is recorded `implicit`. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m22-cleanup-templates-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
// The function the instantiation declared from the one the copied
// attribute names: a block-scope function declaration, a member of the
// current instantiation, a member of a local class.
void cl(int *);
template <class T> int f7() {
  void cl2(int *);
  int v __attribute__((cleanup(cl2))) = 0;
  int w __attribute__((cleanup(cl))) = 0;
  return v + w;
}
int u7 = f7<int>();
void cl2(int *) {}
template <class T> struct C {
  static void sf(int *) {}
  int g() { int v __attribute__((cleanup(sf))) = 0; return v; }
};
int u8 = C<int>().g();
template <class T> int f9() {
  struct L {
    static void lf(int *) {}
    int m() { int v __attribute__((cleanup(lf))) = 0; return v; }
  };
  return L().m();
}
int u9 = f9<int>();
