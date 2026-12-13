template<class A, class B> using First = A;
template<class> constexpr bool T1 = false;
template<bool> struct Sel {};
struct X { using a = int; };
template<template<class...> class TT> struct Z {
  template<class T, class = Sel<T1<TT<int, typename T::a>>>> void d(T) {}
};
template<class U> struct Q {
  template<class T, class = Sel<T1<typename U::template Mem<int, typename T::a>>>> void d(T) {}
};
struct Y { template<class A, class B> using Mem = A; };
void u() { Z<First> z; z.d(X{}); Q<Y> q; q.d(X{}); }
