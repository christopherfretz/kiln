// [over.match.class.deduct]/4.3, [temp.constr.atomic]/3: through an alias
// template, a constructor's trailing requires-clause `O::nope || T::v` with
// `O::nope` invalid is satisfied by `T::v`.
//@ std: c++20
//@ expect: run
struct Y { static constexpr bool v = true; };
struct Z { static constexpr bool v = false; };
template <class O> struct M {
  template <class T> struct G {
    G(T, O) requires(O::nope || T::v) {}
  };
  template <class T> using A = G<T>;
  template <class T> struct H {
    template <class U> H(T, U, O * = 0) requires(T::v || O::nope) {}
  };
  template <class T> using B = H<T>;
};
M<Z>::A a{Y(), Z()};
M<Z>::B b{Y(), Z()};
template <class T> constexpr auto f(int) -> decltype(M<Z>::A(T(), Z()), 1) { return 1; }
template <class T> constexpr int f(long) { return 2; }
template <class T> constexpr auto g(int) -> decltype(M<Z>::B(T(), Z()), 1) { return 1; }
template <class T> constexpr int g(long) { return 2; }
static_assert(f<Y>(0) == 1 && f<Z>(0) == 2);
static_assert(g<Y>(0) == 1 && g<Z>(0) == 2);
int main() {
  if (f<Y>(0) != 1 || f<Z>(0) != 2) return 1;
  if (g<Y>(0) != 1 || g<Z>(0) != 2) return 2;
}
