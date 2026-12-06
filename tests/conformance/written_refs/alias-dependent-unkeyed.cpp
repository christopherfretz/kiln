// [temp.alias]/2. Dependent expansions can bind names before any
// instantiation. With -DPROOF=1 both pairs of definitions redeclare.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-dependent-unkeyed.refs

#ifndef PROOF
#define PROOF 0
#endif
struct Fixed {
#if PROOF
  using type = int;
#else
  using type = long;
#endif
};
template<class U, class R> using A = typename R::type;
template<class U> struct S {
  A<U, Fixed> x;
  template<class V> static void f(A<U, Fixed>) {}
  template<class V> static void f(int) {}
};

template<bool> struct Choice;
template<> struct Choice<false> {
#if PROOF
  template<class, class Second> using Select = Second;
#else
  template<class, class Second> using Select = long;
#endif
};
template<bool B, class First, class Second>
using Select = typename Choice<B>::template Select<First, Second>;
template<class T> void choose(Select<false, T, int>) {}
template<class T> void choose(int) {}

template<class, class> struct Pair {};
template<class T, class R> using Waiting = Pair<typename R::type, typename T::still_waiting>;
template<class T> struct W {
  Waiting<T, Fixed> first;
  Waiting<T, Fixed> second;
};
