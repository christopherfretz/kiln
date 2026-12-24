// A partial specialization chosen at a qualifier component written with
// `template` has its place at the component's name, not at the keyword
// (WP-5067, spec/ast.md §18.14.12). The written-refs runner checks every link
// against its head.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-qualifier-template-keyword.refs

// Template keyword, member class template.
namespace n1 {
template <class A> struct O2 {
  template <class U, bool B = sizeof(A) == 1> struct W { typedef long type; };
  template <class U> struct W<U, true> { typedef char type; };
};
template <class T> struct By { typedef typename O2<T>::template W<int>::type type; };
By<char> b1;
} // namespace n1

// Template keyword, variable template.
namespace n2 {
template <class...> using void_t = void;
template <class T> struct C {
  template <class U, class = void> struct X { static constexpr int v = 0; };
  template <class U> struct X<U, void_t<typename U::t>> { static constexpr int v = 1; };
};
template <class T, class U> constexpr int all = C<T>::template X<U>::v;
inline int x = all<int, int>;
} // namespace n2

// Template keyword, constraint satisfied.
namespace n3 {
struct K { static constexpr bool k = true; };
template <class O> struct M {
  template <class T> struct c3 { static constexpr int n = 0; };
  template <class T> requires (T::k) struct c3<T *> { static constexpr int n = 1; };
};
template <class M> constexpr int use() { return M::template c3<K *>::n; }
static_assert(use<M<int>>() == 1);
} // namespace n3

// Template keyword, constraint not satisfied.
namespace n4 {
struct K { static constexpr bool k = false; };
template <class O> struct M {
  template <class T> struct c3 { static constexpr int n = 0; };
  template <class T> requires (T::k) struct c3<T *> { static constexpr int n = 1; };
};
template <class M> constexpr int use() { return M::template c3<K *>::n; }
static_assert(use<M<int>>() == 0);
} // namespace n4
