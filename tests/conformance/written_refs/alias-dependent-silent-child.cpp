//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-dependent-silent-child.refs

#ifndef PROOF
#define PROOF 0
#endif
template<int> struct Box {};
struct True { static constexpr bool value = true; };
struct Fixed {
  using type = int;
#if PROOF
  template<class> using W = True;
#else
  template<class> struct W { static constexpr bool value = true; };
#endif
};
template<class A, class B> using Child = Box<B::template W<A>::value>;
template<class A, class B> using Parent = Child<A, typename B::type*>;
template<class A, class B> using Parent2 = Box<sizeof(typename B::type)>*(*)(Child<A, B>);
template<class T> void g(Parent2<T, Fixed>) {}
template<class T> void g(Box<sizeof(int)>*(*)(Box<1>)) {}
