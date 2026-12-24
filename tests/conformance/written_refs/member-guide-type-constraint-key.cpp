// An alias template guide of a member class template keeps the type-constraint
// of a constructor template once: the key has one satisfaction root for it
// (WP-5676).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: member-guide-type-constraint-key.refs
struct Y { using x = int; char c[1]; };
struct Z { using x = int; char c[2]; };
template <class T, class O> concept Larger = sizeof(T) > sizeof(O);
template <class O> struct M {
  template <class T> struct G {
    template <Larger<O> U> G(U, T, O) {}
  };
  template <class Q> using A = G<Q>;
};
template <class O, class T> auto pick(int) -> decltype(typename M<O>::A(T{}, O{}, O{}), 1);
int i = sizeof(pick<Y, Z>(0));
