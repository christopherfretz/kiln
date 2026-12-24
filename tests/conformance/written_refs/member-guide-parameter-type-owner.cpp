// A name in the type of a constant template parameter of a constructor
// template, substituted when an alias template guide is formed, belongs to
// the guide (WP-5676).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: member-guide-parameter-type-owner.refs
struct Y { using x = int; char c[1]; };
struct Z { using x = int; char c[2]; };
template <bool B> struct Select { using type = int; };
template <bool B> using Sel = typename Select<B>::type;
template <class O> struct M {
  template <class T> struct G {
    template <class U, Sel<requires(T u) { u.c; requires sizeof(u) == 1; typename O::x; }> K = 0>
    G(U, T) {}
  };
  template <class Q> using A = G<Q>;
};
template <class O, class T> auto pick(int) -> decltype(typename M<O>::A(1, T{}), 1);
int i = sizeof(pick<Y, Y>(0));
