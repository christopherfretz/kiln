// One template level: which parts are substituted in more than one stage?
template<class A, class B> using First = A;
template<class...> struct Box {};
template<class> constexpr bool T1 = false;
template<bool> struct Sel {};
struct X { using a = int; };
struct W {};
// explicit template arguments, then deduction
template<template<class...> class TT, class T> void g3(T, Sel<T1<TT<int, typename T::a>>>* = nullptr) {}
template<template<class...> class TT, class T> Sel<T1<TT<int, typename T::a>>> g4(T) { return {}; }
// default template argument of a class template named with dependent arguments
template<class T, class = Sel<T1<First<int, typename T::a>>>> struct D {};
template<class U> void p1(U) noexcept(T1<D<U>>) {}
// alias type-id reached with dependent arguments
template<class T> using A1 = Sel<T1<First<int, typename T::a>>>;
template<class U> void p2(U) noexcept(T1<A1<U>>) {}
template<class T> using A2 = typename T::a;
template<class U> void p3(U) noexcept(T1<First<int, A2<U>>>) {}
void u() {
  g3<Box>(X{}); g3<First>(W{});   // second must fail
  g4<Box>(X{}); g4<First>(W{});   // second must fail
  D<X> d; (void)d; p1(W{});       // p1(W{}) must fail
  A1<X> a; (void)a; p2(W{});      // p2(W{}) must fail
  A2<X> b = 0; (void)b; p3(W{});  // p3(W{}) must fail
}
