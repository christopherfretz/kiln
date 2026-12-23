// [over.match.class.deduct]/1.1, [temp.constr.atomic]/3: a constructor's
// constraint `O::nope || T::v`, with `O::nope` invalid, is satisfied by
// `T::v`, whether the class's arguments are deduced or written, and whether
// `O` is a parameter of the class template or of the enclosing one.
//@ std: c++20
//@ expect: run
struct Y { static constexpr bool v = true; };
struct Z { static constexpr bool v = false; };

template <class O> struct M {
  template <class T> struct Trailing {
    Trailing(T, O) requires(O::nope || T::v) {}
  };
  template <class T> struct Head {
    template <class U> requires(O::nope || T::v) Head(T, U, O * = 0) {}
  };
  template <class T> struct Template {
    template <class U> Template(T, U, O * = 0) requires(T::v || O::nope) {}
  };
};
template <class T, class O> struct Trailing {
  Trailing(T, O) requires(O::nope || T::v) {}
};
template <class T, class O> struct Head {
  template <class U> requires(O::nope || T::v) Head(T, O, U) {}
};

// The arguments written.
M<Z>::Trailing<Y> w1{Y(), Z()};
M<Z>::Head<Y> w2{Y(), Z()};
M<Z>::Template<Y> w3{Y(), Z()};
// Both parameters of one class template.
Trailing o1{Y(), Z()};
Head o2{Y(), Z(), 1};
// Deduced, the enclosing argument given.
M<Z>::Trailing d1{Y(), Z()};
M<Z>::Head d2{Y(), Z()};
M<Z>::Template d3{Y(), Z()};

template <class T> constexpr auto a(int) -> decltype(M<Z>::Trailing(T(), Z()), 1) { return 1; }
template <class T> constexpr int a(long) { return 2; }
template <class T> constexpr auto b(int) -> decltype(M<Z>::Head(T(), Z()), 1) { return 1; }
template <class T> constexpr int b(long) { return 2; }
template <class T> constexpr auto c(int) -> decltype(M<Z>::Template(T(), Z()), 1) { return 1; }
template <class T> constexpr int c(long) { return 2; }
template <class T> constexpr auto d(int) -> decltype(Trailing(T(), Z()), 1) { return 1; }
template <class T> constexpr int d(long) { return 2; }
static_assert(a<Y>(0) == 1 && a<Z>(0) == 2);
static_assert(b<Y>(0) == 1 && b<Z>(0) == 2);
static_assert(c<Y>(0) == 1 && c<Z>(0) == 2);
static_assert(d<Y>(0) == 1 && d<Z>(0) == 2);
int main() {
  if (a<Y>(0) != 1 || a<Z>(0) != 2) return 1;
  if (b<Y>(0) != 1 || b<Z>(0) != 2) return 2;
  if (c<Y>(0) != 1 || c<Z>(0) != 2) return 3;
  if (d<Y>(0) != 1 || d<Z>(0) != 2) return 4;
}
