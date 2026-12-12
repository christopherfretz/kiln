// spec/ast.md §18.14.12 "Places of the other key kinds" (WP-4981, "head or
// refuse"): a key of another kind than an attempt whose declared
// performer's row is not at the performer's head is refused with the
// performer's unswept reason in every mode, never linked to that row. Here
// the Satisfaction key of `inner`'s requires-clause is checked for the call
// `inner(t)` in the explicit instantiation; the performer's row is not at its
// head, so the key is `unswept:hook`.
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
