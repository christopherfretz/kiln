// WP-5133 odr-use matrix, M02 (clean twin): [basic.def.odr]/5: a variable named by a potentially-evaluated expression, and the potential results that are not odr-uses.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m02-variables-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
struct C { int m; };
const int k1 = 1;
constexpr int k2 = 2;
constexpr C kc{3};
constexpr int ka[2] = {4, 5};
extern const int k3;
const int k3 = 3;
constexpr const int &rk = k3; // the binding uses k3; naming rk is no use of rk
int user(bool b) {
  int a = k1;
  int c = b ? k1 : k2; // both arms
  int d = kc.m;        // member access
  int e = ka[1];       // subscript
  k2;                  // discarded-value expression on a constant
  return a + c + d + e + rk;
}
