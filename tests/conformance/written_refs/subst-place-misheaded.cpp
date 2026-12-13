// spec/ast.md §18.14.12 (WP-4981, WP-5123): originally pinned WP-4981's
// "head or refuse" fallback when the Satisfaction key of `inner`'s
// requires-clause was checked at the still-dependent rebuilt call `inner(t)`
// inside `outer` (whose AST location was `begin_loc(inner)` instead of `(`).
// Since WP-5123 carries `PatternNode::Oper`'s written `(` head across
// still-dependent rebuilds, the Satisfaction key now places cleanly at
// `spec:operator@20:17` inside `outer::operator()<A>`.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-place-misheaded.refs

template <class T> concept C = sizeof(T) >= 1;
struct A { int m() { return 1; } };

template <class T> void nested(T t) {
  auto outer = [&](auto x) {
    auto inner = [&](auto y) requires (C<T> && requires { y.m(); }) {
      return y.m();
    };
    return inner(t);
  };
  outer(t);
}
template void nested<A>(A);
