#pragma once

#ifdef WITH_UNRELATED_ALIAS
template<auto... V> struct W {};
template<class T, decltype(T{} + 0L)... Ns> using P = W<1, 2, Ns...>;
#endif

template<auto... V> struct X {};
namespace ns { template<auto... V> struct NW {}; }
template<class T, decltype(T{} + 0L)... Ns> using Q = X<Ns...>;
template<class T, decltype(T{} + 0L)... Ns> using NQ = ns::NW<Ns...>;
template<class T> int n2(Q<T, 1, 2>);
template<class T> int nq(NQ<T, 1, 2>);
