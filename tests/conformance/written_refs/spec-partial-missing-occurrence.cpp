// P's match gives the head a keyed row and the body a specialization row.
// F's failed match reports a head lookup miss and never instantiates the body.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: spec-partial-missing-occurrence.refs
template<class...> using Void = void;
template<class T, class = void> struct P {};
template<class T> struct P<T, Void<typename T::type>> {
  using alias = typename T::type;
};
struct A { using type = int; };
P<A> p;

template<class T, class = void> struct F {};
template<class T> struct F<T, Void<typename T::type, typename T::missing>> {
  using alias = typename T::type;
};
F<A> f;
