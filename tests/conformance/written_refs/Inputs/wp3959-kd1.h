// An unqualified call in an instantiated body whose winner is a constexpr
// function template: building the winner's reference instantiates its
// definition, whose own overloaded member call c.begin() resolves before
// the outer call's row is described (spec/ast.md §18.9.4, §18.16).
namespace ext {
template <class T> struct A {
  T a[2];
  constexpr T *begin() { return a; }
  constexpr const T *begin() const { return a; }
};
// The one-overload control: c.begin() has one candidate.
template <class T> struct B {
  T a[2];
  constexpr T *begin() { return a; }
};
template <class C> constexpr auto begin(C &c) -> decltype(c.begin()) { return c.begin(); }
template <class C> constexpr auto begin(const C &c) -> decltype(c.begin()) { return c.begin(); }
// Three overloads of the callee.
template <class C> constexpr auto end(C &c) -> decltype(c.begin()) { return c.begin() + 2; }
template <class C> constexpr auto end(const C &c) -> decltype(c.begin()) { return c.begin() + 2; }
template <class T, int N> constexpr T *end(T (&a)[N]) { return a + N; }
} // namespace ext
namespace legacy {
namespace adl_detail {
using ext::begin;
using ext::end;
// The trailing return type and the body name the same call.
template <class R>
constexpr auto begin_impl(R &&r) -> decltype(begin(static_cast<R &&>(r))) {
  return begin(static_cast<R &&>(r));
}
// A class template's member body.
template <class R> struct Holder {
  static constexpr int first(R &r) { return *begin(r); }
};
// A generic lambda's body.
constexpr int via_lambda(ext::A<int> &v) {
  auto l = [](auto &r) { return *begin(r); };
  return l(v);
}
// A callee with three overloads.
template <class R> constexpr int last(R &r) { return *(end(r) - 1); }
} // namespace adl_detail
} // namespace legacy
// Found only by argument-dependent lookup (no using-declaration).
namespace plain {
template <class R> constexpr int adl_only(R &r) { return *begin(r); }
} // namespace plain
// Instantiated in the header itself (carried by a precompiled prefix).
inline int in_prefix() {
  ext::A<long> v{{2, 3}};
  return int(*legacy::adl_detail::begin_impl(v));
}
