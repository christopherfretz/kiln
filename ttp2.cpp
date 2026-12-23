struct Bad { static constexpr bool v = false; }; struct Y { static constexpr bool v = true; };
template<template<class T> requires (T::v) class C> struct U { C<Bad> c; };
template<template<class T> requires (T::v) class C, class P> struct W { C<P> c; };
template<class T> struct Q {};
W<Q, Bad> w;
W<Q, Y> w2;
