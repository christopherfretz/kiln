// Reach through late-bound names, chains and template template arguments.
template<class A, class B> using First = A;
template<class...> struct Box {};
template<class> constexpr bool T1 = false;
template<bool> struct Sel {};
struct X { using a = int; };
struct W {};
struct Y { template<class V> using MA = typename V::a; };
template<class T> using A5 = typename T::a;
template<class U> using A8 = Box<A5<U>>;
template<class T> using A9 = typename T::a;
template<template<class> class TT, class T> using Ap1 = TT<T>;
template<class U> struct Q {
  template<class T, class = Sel<T1<First<int, typename U::template MA<T>>>>> void d(T) {}
};
template<class V> void r1(V) noexcept(T1<First<int, A8<V>>>) {}
template<class V> void r2(V) noexcept(T1<First<int, Ap1<A9, V>>>) {}
void u() { Q<Y> q; q.d(X{}); r1(X{}); r2(X{}); }
