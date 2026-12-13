// A row from one instantiation does not show that another substituted the site.
template<class A, class B> using First = A;
template<class...> struct Box {};
template<class> constexpr bool T1 = false;
template<bool> struct Sel {};
struct X { using a = int; };
struct W {};
template<template<class...> class TT> struct Z {
  template<class T, class = Sel<T1<TT<int, typename T::a>>>> void d(T) {}
};
template<bool> struct Cond { template<class I, class E> using type = I; };
template<> struct Cond<false> { template<class I, class E> using type = E; };
template<bool C, class I, class E> using CondT = typename Cond<C>::template type<I, E>;
template<bool B> struct K {
  template<class T, class = Sel<T1<CondT<B, int, typename T::a*>>>> void d(T) {}
};
void u() {
  Z<Box> zb; zb.d(X{});   // substitutes T::a
  Z<First> zf; zf.d(W{}); // must fail: W has no a
  K<false> kf; kf.d(X{}); // substitutes T::a
  K<true> kt; kt.d(W{});  // must fail: W has no a
}
