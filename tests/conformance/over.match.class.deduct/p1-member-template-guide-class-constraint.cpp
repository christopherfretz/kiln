// [over.match.class.deduct]/1: an implicit guide of a member class template
// of a class template specialization is constrained by the class template's
// requires-clause, whose `T` is the deduced argument (it was left dependent
// and reported as an internal error).
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
struct Y {
  static constexpr bool v = true;
};
template <class O> struct M {
  template <class T> requires(T::v) struct G { G(T, O) {} };
  template <class T> requires(T::v) struct A {
    T t;
    O o;
  };
  template <class T> using B = G<T>;
};
M<Y>::G g{Y(), Y()};
M<Y>::G h(g);
M<int>::A a{Y(), 1};
M<int>::B b(Y(), 1);
static_assert(__is_same(decltype(h), M<Y>::G<Y>));
static_assert(__is_same(decltype(a), M<int>::A<Y>));
static_assert(__is_same(decltype(b), M<int>::G<Y>));
