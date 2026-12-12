// A variable's initialization follows each construction into its constexpr
// constructor's ctor-initializers, and so into the default member
// initializers the constructor uses (WP-5115, spec/ast.md §18.14.11). A
// `noexcept` operator in a default member initializer charges the
// variable, whatever its type: a class template's default member
// initializer is resolved once at its definition, and after `pre` has
// computed `W<long>`'s exception specification no read scope or
// declaration extent sees the `noexcept` again. So an `int` variable
// template (`E1`) charges like one of type `T` (`T1`) and like the same
// construction read by a key directly (`K1`), and so do the same
// initializer through a base class (`E2`) or a member subobject (`E3`)
// of a class template, a static data member (`E4`) and an aggregate's
// default member initializer (`E5`). The twin over a clean exception
// specification (`WN`) charges too (conservative, `CE1`: the rule proves
// no exception specification); a default member initializer that reads
// nothing (`CE2`) or a clean constant (`CE3`) stays complete.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-nsdmi.refs

template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <class T, T V> struct IC { static constexpr T value = V; };
// `pre` computes `W<long>`'s exception specification first.
constexpr bool pre = noexcept(W<long>());

template <class U> struct Dk {
  int v = noexcept(W<long>()) ? 1 : 2;
  constexpr Dk() {}
};

// 1. Charged (`unaccounted=1`).
template <class T> constexpr int w1 = Dk<int>().v;
template <class T> using E1 = IC<int, w1<T>>;
using e1 = E1<int>;
template <class T> constexpr T t1 = Dk<int>().v;
template <class T> using T1 = IC<T, t1<T>>;
using tt1 = T1<int>;
template <class T> using K1 = IC<int, Dk<int>().v + 0 * sizeof(T)>;
using k1 = K1<int>;
template <class U> struct Db : Dk<int> { constexpr Db() {} };
template <class T> constexpr int w2 = Db<int>().v;
template <class T> using E2 = IC<int, w2<T>>;
using e2 = E2<int>;
template <class U> struct Dm { Dk<int> m; constexpr Dm() {} };
template <class T> constexpr int w3 = Dm<int>().m.v;
template <class T> using E3 = IC<int, w3<T>>;
using e3 = E3<int>;
template <class T> struct Sm { static constexpr int k = Dk<int>().v; };
template <class T> using E4 = IC<int, Sm<T>::k>;
using e4 = E4<int>;
template <class U> struct Da { int v = noexcept(W<long>()) ? 1 : 2; };
template <class T> constexpr int w5 = Da<int>{}.v;
template <class T> using E5 = IC<int, w5<T>>;
using e5 = E5<int>;

// 2. Clean twins: a `noexcept` over a clean exception specification
// charges too (conservative); the others stay complete.
struct WN { WN() noexcept; };
template <class U> struct Dc {
  int v = noexcept(WN()) ? 1 : 2;
  constexpr Dc() {}
};
template <class T> constexpr int cw1 = Dc<int>().v;
template <class T> using CE1 = IC<int, cw1<T>>;
using ce1 = CE1<int>;
template <class U> struct Dn {
  int v = 1;
  constexpr Dn() {}
};
template <class T> constexpr int cw2 = Dn<int>().v;
template <class T> using CE2 = IC<int, cw2<T>>;
using ce2 = CE2<int>;
constexpr int one = 1;
template <class U> struct Do {
  int v = one;
  constexpr Do() {}
};
template <class T> constexpr int cw3 = Do<int>().v;
template <class T> using CE3 = IC<int, cw3<T>>;
using ce3 = CE3<int>;
