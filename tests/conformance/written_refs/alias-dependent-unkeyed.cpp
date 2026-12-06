// [temp.alias]/2. The dependent expansion of A binds R::type before S
// is instantiated. With -DPROOF=1 the two f definitions redeclare.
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
