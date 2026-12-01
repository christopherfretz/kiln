//@ expect: ast
//@ ast-filter: pat
//@ std: c++20
//@ skip(clang): the clang-ast normalizer does not map ParenListExpr; clang 19 and 22 also dump `a` as 'auto *' and `b` as 'auto'
// [temp.dep.expr]/3 (WP-3880): in the pattern, `auto *a = new H2(t)` and
// `auto b = new H2{t}` keep the undeduced `auto *` / `auto` (the
// new-expression is type-dependent, its allocated type the dependent
// placeholder) for the instantiation to deduce. Found by a
// tooling client.
template <class T> struct H2 {
  H2(T) {}
};
template <class T> void pat(T t) {
  auto *a = new H2(t);
  auto b = new H2{t};
}
