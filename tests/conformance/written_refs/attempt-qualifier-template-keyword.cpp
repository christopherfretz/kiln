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

// Value flip of the first program, explicit arguments and a type default.
namespace n5 {
template <class A> struct O2 {
  template <class U, bool B = sizeof(A) == 1> struct W { typedef long type; };
  template <class U> struct W<U, true> { typedef char type; };
};
template <class T> struct By { typedef typename O2<T>::template W<int>::type type; };
By<long> b1;
template <class T> struct Ex { typedef typename O2<T>::template W<int, true>::type type; };
Ex<char> b2;
Ex<long> b3;
template <class A> struct O3 {
  template <class U, class B = A> struct W { typedef long type; };
  template <class U> struct W<U, char> { typedef char type; };
};
template <class T> struct Ty { typedef typename O3<T>::template W<int>::type type; };
Ty<char> b4;
Ty<long> b5;
} // namespace n5

// The prefix is a template parameter, the argument a function type of it.
namespace n6 {
struct F {
  template <class S> struct R;
  template <class A> struct R<F(A)> { typedef int type; };
};
template <class G> struct Q { typedef typename G::template R<G(int)>::type type; };
Q<F>::type v;
} // namespace n6

// Alias, fixed class and variable template over a fixed class: no keyword.
namespace n7 {
template <class...> using void_t = void;
template <class T> struct C {
  template <class U, class = void> struct X { static constexpr int v = 0; };
  template <class U> struct X<U, void_t<typename U::t>> { static constexpr int v = 1; };
};
template <class T, class U> using A = typename C<T>::template X<U>;
constexpr int a = A<int, int>::v;
constexpr int b = C<int>::X<int>::v;
template <class U> constexpr int c = C<int>::X<U>::v;
inline int x = c<int>;
} // namespace n7

// A partial specialization rejected on a name (WP-6148).
namespace n8 {
template <class A> struct O {
  template <class U, class = void> struct in { static constexpr int v = 0; };
  template <class U> struct in<U, decltype((void)U::na)> { static constexpr int v = 1; };
};
template <class T> constexpr int f() { return O<T>::template in<T>::v; }
constexpr int x = f<int>();
struct S { static constexpr int na = 0; };
constexpr int y = f<S>();
} // namespace n8

// Formed again from the object's own `N` while the arguments are still
// dependent (a generic lambda): the component stays at its name.
namespace n9 {
struct N {
  template <class U, bool B = true> struct X { int f(); };
};
struct Base {
  struct N {
    template <class U, bool B = true> struct X;
    template <class U> struct X<U, true> { int f(); };
  };
};
struct Obj : Base, Base::N::X<int> {};
template <class T> int g(T t) {
  auto l = [&](auto u) { return t.N::template X<decltype(u)>::f(); };
  return l(1);
}
int v = g(Obj{});
} // namespace n9
