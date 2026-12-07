// [temp.param]/12 and [temp.arg.general]/9. Substitution with dependent
// prior arguments can settle a default's lookups at the point of use.
// With -DPROOF=1 the three overload pairs become redefinitions before
// any of the enclosing templates are instantiated.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: default-argument-dependent.refs

#ifndef PROOF
#define PROOF 0
#endif

struct List {
#if PROOF
  using type = int;
#else
  using type = long;
#endif
};
template<unsigned N, class L, class R = typename L::type> struct Select {};
template<unsigned N> void select(Select<N, List>) {}
template<unsigned N> void select(Select<N, List, int>) {}
template<long N> using OtherSelect = Select<N, List>;

template<class R> struct Flag;
template<> struct Flag<void> { using type = List::type; };
template<class A, class R, class B = typename Flag<R>::type> struct Impl {};
template<class A> void invoke(Impl<A, void>) {}
template<class A> void invoke(Impl<A, void, int>) {}
template<class A> using RepeatImpl = Impl<A, void>;

template<int> struct Result {};
struct Fixed { static constexpr int n = PROOF ? 4 : 8; };
template<class Rep> struct Duration {
  template<class A, class B, int N = B::n> using Divide = Result<N>;
  template<class A, class B, int N = A::n + B::n> using DivideBoth = Result<N>;
  template<class C> static void divide(Divide<Rep, Fixed>) {}
  template<class C> static void divide(Result<4>) {}
  using Waiting = DivideBoth<Rep, Fixed>;
};

template<class... Ts> struct Types {};
template<class A, class B, class C = typename B::type> struct WithPack {};
template<class... Ts> using Packed = WithPack<Types<Ts...>, List>;
using EmptyPack = WithPack<Types<>, List>;

template<class T, template<class> class TT, class R = typename T::type> struct Ttp {};
template<template<class> class TT> using Excluded = Ttp<List, TT>;
