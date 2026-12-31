// [temp.arg.template], [class.access]
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang>=22

struct Public { template<class> static constexpr int V = 1; };
template<template<class> auto X = Public::V> struct Default {};

struct Base { protected: template<class> static constexpr int V = 2; };
struct Derived : Base { using Base::V; };
template<template<class> auto X = Derived::V> struct Exposed {};

class C {
  template<class> static constexpr int V = 3;
  friend struct Friend;
  template<template<class> auto X = V> struct Own {};
  struct Nested { template<template<class> auto X = C::V> struct Inner {}; };
};
struct Friend { template<template<class> auto X = C::V> struct Allowed {}; };

template<class T> struct TB { template<class> static constexpr int V = 4; };
template<template<class> auto X> struct Use {};
template<class T> struct Dependent { Use<TB<T>::template V> member; };
Dependent<int> instance;
