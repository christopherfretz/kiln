// A child whose written region is silent must leave its parent's edge incomplete.
// Clang 19 and 22 accept this world and reject the PROOF world without instantiation.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: default-dependent-delegation-silent.refs

#ifndef PROOF
#define PROOF 0
#endif
template<bool> struct Box {};
struct True { static constexpr bool value = true; };
struct Fixed {
#if PROOF
  template<class> using W = True;
#else
  template<class> struct W { static constexpr bool value = true; };
#endif
};
template<class A, class B, bool S = B::template W<A>::value> using Child = Box<S>;
template<class T, class D = Child<T, Fixed>> struct Parent {};
template<class T> void g(Parent<T>) {}
template<class T> void g(Parent<T, Box<true>>) {}
