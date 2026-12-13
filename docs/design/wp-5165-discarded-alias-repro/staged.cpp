// Staged contexts: the head or the alias context is fixed by an outer
// substitution while the name inside still depends on an inner parameter.
template<class A, class B> using First = A;
template<class...> struct Box {};
template<class> constexpr bool T1 = false;
template<bool> struct Sel {};
struct X { using a = int; };
struct W {};
template<class T> using A3 = First<int, typename T::a>;       // alias type-id
template<class U> void s1(U) noexcept(T1<A3<U>>) {}
template<template<class...> class TT> struct Z {
  void m(auto x) noexcept(T1<TT<int, typename decltype(x)::a>>) {}             // abbreviated member template
  template<class T, Sel<T1<TT<int, typename T::a>>>* = nullptr> void n(T) {}   // non-type parameter type
};
template<template<class...> class TT> void lam() {
  auto l = [](auto x, Sel<T1<TT<int, typename decltype(x)::a>>>* = nullptr) {};  // generic lambda
  l(W{});
}
void u() {
  A3<X> a = 0; (void)a; s1(W{});        // s1(W{}) must fail
  Z<Box> zb; zb.m(X{}); zb.n(X{});
  Z<First> zf; zf.m(W{}); zf.n(W{});    // both must fail
  lam<First>();                        // lam<First>() must fail
}
