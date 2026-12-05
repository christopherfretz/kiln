// The default key accounts against the original member template's parameter.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-member-delegated-default.refs
template<class T> struct O {
  template<class U, class W = typename T::template R<typename U::X>>
  struct I { using type = W; };
};
struct A {
  template<class> using R = void;
};
struct B { using X = int; };

// A consuming partial match.
template<class T, class = void> struct P { static constexpr int v = 0; };
template<class T> struct P<T, typename O<T>::template I<B>::type> {
  static constexpr int v = 1;
};
static_assert(P<A>::v == 1);
