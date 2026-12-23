// [over.match.class.deduct]/3, [expr.prim.req.general]/5: the guides of an
// alias template keep the constraints of the guides they come from, with the
// alias's own parameters in a requires-expression whose first requirement on
// a parameter is not the last one.
//@ std: c++20
//@ expect: run
struct Y { using x = int; char c[1]; };
struct Z { using x = int; char c[2]; };
template <bool B> struct If {};
template <> struct If<true> { using type = int; };

// From a constructor template with a requires-clause.
template <class T, class Q> struct B {
  template <class U> B(T, U, Q)
    requires requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; } {}
};
template <class T> using BInt = B<T, int>;
template <class T, class U> auto ctor(int) -> decltype(BInt(T{}, U{}, 1), 1) { return 1; }
template <class T, class U> int ctor(long) { return 2; }

// Through a second alias.
template <class T, class Q> using BSame = B<T, Q>;
template <class T> using BTwice = BSame<T, int>;
template <class T, class U> auto twice(int) -> decltype(BTwice(T{}, U{}, 1), 1) { return 1; }
template <class T, class U> int twice(long) { return 2; }

// From a written guide, the alias's parameters in the other order; the class
// takes anything, so the chosen guide shows in the type only.
struct Fallback {};
template <class T, class Q> struct C { C(...) {} };
template <class T, class U>
  requires requires(U u) { typename If<sizeof(U) == 1>::type; typename T::x; }
C(T, U) -> C<T, U>;
C(...) -> C<Fallback, Fallback>;
template <class U, class T> using CSwapped = C<T, U>;
template <class A> constexpr int which = 0;
template <class T, class U> constexpr int which<C<T, U>> = 1;
template <> constexpr int which<C<Fallback, Fallback>> = 2;
template <class T, class U> int written() { return which<decltype(CSwapped(T{}, U{}))>; }

int main() {
  if (ctor<Z, Y>(0) * 10 + ctor<Y, Z>(0) != 12) return 1;
  if (twice<Z, Y>(0) * 10 + twice<Y, Z>(0) != 12) return 2;
  if (written<Z, Y>() * 10 + written<Y, Z>() != 12) return 3;
}
