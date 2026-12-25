// As token-less-cmp-template.cpp for a comparison of a class template
// defaulted outside its class: its lookups are made at that `= default`,
// and its rows carry their routes, complete (spec/ast.md §18.16.4,
// WP-5557).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ skip(clang): clang does only argument-dependent lookup for this form and rejects it (docs/status/deviations.md)
//@ written-refs: token-less-cmp-template-out-of-line.refs
struct E { int v; };
namespace n {
bool operator==(const E &, const E &);
template <class T> struct Later {
  T m;
  bool operator==(const Later &) const;
};
template <class T> bool Later<T>::operator==(const Later &) const = default;
} // namespace n
bool use(n::Later<E> a) { return a == a; }
