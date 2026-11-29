//@ expect: ast
//@ std: c++26
//@ requires: clang>=22
// [expr.prim.pack.index]/1, spec/ast-dump.md (WP-3767): printing a name whose
// signature has a pack-indexing expression (`ts...[0]`, `ts...[I]`, `Ts...[0]`)
// must not panic and must spell it as written, matching clang 22 (clang 19
// prints raw pointer addresses for `PackIndexingExpr` in `decltype(...)`).
template <class... Ts> auto g(Ts... ts) -> decltype(ts...[0]);
template <class... Ts> auto h(Ts... ts) -> Ts...[0];
template <int I, class... Ts> auto k(Ts... ts) -> decltype(ts...[I]);
template <class... Ts>
requires(sizeof(Ts...[0]) > 0)
auto r(Ts... ts) -> decltype(ts...[0]);
template <class... Ts> struct S {
  auto m(Ts... ts) -> decltype(ts...[0]);
};
