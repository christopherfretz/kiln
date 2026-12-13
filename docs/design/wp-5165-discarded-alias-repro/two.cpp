// Two-stage substitution: the head becomes a discarding alias only after
// the enclosing class template is instantiated.
template<class A, class B> using First = A;
template<class> constexpr bool T1 = false;
template<bool> struct Sel {};
struct X { using a = int; };
struct Y { template<class A, class B> using Mem = A; };
template<template<class...> class TT> struct Z {
  template<class T> void f(T) noexcept(T1<TT<int, typename T::a>>) {}
  template<class T> TT<int, typename T::a> g(T) { return 0; }
  template<class T> void h(T) { static_assert(!T1<TT<int, typename T::a>>); }
  template<class T> static constexpr bool v = T1<TT<int, typename T::a>>;
  template<class T, class = Sel<T1<TT<int, typename T::a>>>> void d(T) {}
};
template<class U> struct Q {
  template<class T> void f(T) noexcept(T1<typename U::template Mem<int, typename T::a>>) {}
  template<class T> void h(T) { static_assert(!T1<typename U::template Mem<int, typename T::a>>); }
};
void u() {
  Z<First> z; z.f(X{}); z.g(X{}); z.h(X{}); (void)Z<First>::v<X>; z.d(X{});
  Q<Y> q; q.f(X{}); q.h(X{});
}
