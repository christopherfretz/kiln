// WP-4981: a failed alias key substituted for a function template's default
// template argument is placed at the enclosing deduction key
// (`place=subst:deduce:...`), the deduction key keeping its written place.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-place-failed-alias-default.refs

template <class C> using iter_of = typename C::iterator;
namespace lib {
struct V {};
template <class C, class = iter_of<C>> int f(C &&) { return 1; }
int f(const V &) { return 2; }
} // namespace lib
namespace legacy {
int use() {
  lib::V v;
  return lib::f(v);
}
} // namespace legacy
