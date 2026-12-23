// [over.match.class.deduct]/3, [temp.constr.atomic]/3: `O::nope` is invalid
// for the enclosing argument, so that atomic constraint of the alias
// template's guide is not satisfied; `T::v` beside it holds.
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): clang substitutes the enclosing argument when it forms the alias template's guide, "no member named 'nope' in 'Z'"
struct Y { static constexpr bool v = true; };
struct Z { static constexpr bool v = false; };
template <class X> concept Any = true;
template <class O> struct M {
  template <class T> requires(O::nope || T::v) struct G { G(T, O) {} };
  template <class T> using A = G<T>;
  template <class T> using A2 = G<T>;
  template <class T> requires(T::v || O::nope) struct H { T t; O o; };
  template <class T> using B = H<T>;
  template <class T> struct K { K(T, O) requires(O::nope || T::v) {} };
  template <class T> using C = K<T>;
  template <class T> struct N {
    template <class U> requires(O::nope || T::v) N(T, U, O * = 0) {}
  };
  template <class T> using E = N<T>;
  template <class T> requires(Any<typename O::x> || T::v) struct L { L(T, O) {} };
  template <class T> using D = L<T>;
};
M<Z>::G g{Y(), Z()};
M<Z>::A a{Y(), Z()};
M<Z>::A2 a2 = a;
M<Z>::B b{Y(), Z()};
M<Z>::C c{Y(), Z()};
M<Z>::E e{Y(), Z()};
// The normal form of `Any<typename O::x>` is `true` ([temp.constr.normal]/1.4).
M<Z>::D d{Z(), Z()};
