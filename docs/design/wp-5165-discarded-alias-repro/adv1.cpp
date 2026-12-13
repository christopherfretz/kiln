// Aliases that name every parameter yet drop an argument on expansion.
template<bool> struct Sel {};
template<class> constexpr bool T1 = false;
template<class A, class B> using First = A;
struct X { using a = int; };
// (1) member alias chosen by a non-dependent argument
template<bool> struct Cond { template<class I, class E> using type = I; };
template<> struct Cond<false> { template<class I, class E> using type = E; };
template<bool C, class I, class E> using CondT = typename Cond<C>::template type<I, E>;
template<class T> void c1(T) noexcept(T1<CondT<true, int, typename T::a*>>) {}
// (2) sizeof... reads only the arity
template<class... Ts> using Count = Sel<sizeof...(Ts) == 0>;
template<class T> void c2(T) noexcept(T1<Count<int, typename T::a*>>) {}
// (3) template template parameter bound to a discarding alias
template<template<class...> class TT, class... Ts> using Ap = TT<Ts...>;
template<class T> void c3(T) noexcept(T1<Ap<First, int, typename T::a*>>) {}
// (4) operand that is not type-dependent
template<class T> using Sz = decltype(sizeof(T));
template<class T> void c4(T) noexcept(T1<Sz<typename T::a*>>) {}
template<int N> using SzN = Sel<sizeof(N) == 0>;
template<class T> void c5(T) noexcept(T1<SzN<sizeof(typename T::a)>>) {}
// (5) alias of alias
template<class A, class B> using Fwd = First<A, B>;
template<class T> void c6(T) noexcept(T1<Fwd<int, typename T::a*>>) {}
void u() { c1(X{}); c2(X{}); c3(X{}); c4(X{}); c5(X{}); c6(X{}); }
