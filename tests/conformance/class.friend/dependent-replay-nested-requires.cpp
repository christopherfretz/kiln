// [expr.prim.req], [temp.constr.atomic]: the answer of a requires-expression of
// another template does not depend on where it is asked first, here while a
// constraint is parsed or checked.
//@ expect: compile-ok
//@ std: c++20

template <class T, int N> concept Big = N > 0;
template <class Z> struct Q;
class D {
  constexpr D(int) {}
  friend struct Q<int>;
  friend struct Q<int *>;
};
template <class Z> struct Q {
  static constexpr int v = requires { D(1); } ? 4 : 0;
  static constexpr bool fn() { return requires { D(1); }; }
};
template <Big<1 + Q<long>::v> T> struct A {};
template <class T> requires (Q<T>::v > 0) int g(T);
template <class T> char g(...);
template <class T> requires (Q<T>::fn()) int h(T);
template <class T> char h(...);
template <class T> struct P { char c; };
template <class T> requires (Q<T *>::v > 0) struct P<T *> { int i; };
static_assert(sizeof(g<char>(1)) == sizeof(char) && sizeof(g<int>(1)) == sizeof(int));
static_assert(sizeof(h<char>(1)) == sizeof(char) && sizeof(h<int>(1)) == sizeof(int));
static_assert(sizeof(P<char *>) == sizeof(char) && sizeof(P<int *>) == sizeof(int));
static_assert(Q<long>::v == 0 && Q<char>::v == 0 && !Q<char>::fn() && Q<char *>::v == 0);
static_assert(Q<int>::v == 4 && Q<int>::fn() && Q<int *>::v == 4);
