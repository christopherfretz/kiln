// The implicit guide of a constructor with a requires-clause, in a member
// class template, names that clause where it is a failed candidate, as the
// guide of a class template at namespace scope does (WP-5676).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ expect: compile-fail
//@ written-refs: member-guide-clause-candidate.refs
struct Y { static constexpr bool v = true; };
struct Z { static constexpr bool v = false; };
template <class T> concept V = T::v;
template <class O> struct M {
  template <class T> struct G {
    G(T, O) requires V<O> {}
    G(T, T, int);
  };
};
M<Z>::G g{Y{}, Z{}};
