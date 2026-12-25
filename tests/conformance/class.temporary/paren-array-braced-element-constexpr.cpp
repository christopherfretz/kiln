// [class.temporary]/6, [expr.const]: what a braced element of a
// parenthesized array initializer binds lives as long as the array in
// constant evaluation too, and a constexpr array of static storage
// duration can refer to it.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(gcc): GCC 14 and 16.1 do not extend the temporaries of a parenthesized array initializer
struct Q {
  int v;
  constexpr Q(int v) : v(v) {}
  constexpr ~Q() { v = -1; }
};
struct A { const Q &r; };
constexpr int f() {
  A x[]({Q(3)}, {Q(4)});
  return x[0].r.v + x[1].r.v;
}
static_assert(f() == 7);
template <class T> constexpr int t() {
  T x[2]({Q(3)}, {Q(4)});
  return x[0].r.v + x[1].r.v;
}
static_assert(t<A>() == 7);
struct I { const int &r; };
constexpr I a[]({3}, {4});
static_assert(a[0].r + a[1].r == 7);
