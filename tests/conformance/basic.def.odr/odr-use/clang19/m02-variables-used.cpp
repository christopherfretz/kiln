// WP-5133 odr-use matrix, M02 (used twin): [basic.def.odr]/5: a variable named by a potentially-evaluated expression, and the potential results that are not odr-uses.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m02-variables-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
struct C { int m; mutable int mu; };
int g1 = 1;
int g2 = 2;
int g3 = 3;
const C cc{1, 2};
const C cm{1, 2};
const volatile int vci = 4;
int user() {
  int *p = &g1;
  int &r = g2;
  int x = g3;
  C c2 = cc;
  int y = cm.mu; // a mutable subobject
  int z = vci;   // volatile
  int loc = 6;
  auto l = [loc] { return loc; }; // by-copy capture
  return *p + r + x + c2.m + y + z + l();
}
