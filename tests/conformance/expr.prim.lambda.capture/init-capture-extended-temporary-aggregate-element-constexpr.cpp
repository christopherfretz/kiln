// [class.temporary]/6, [expr.const]: a closure that is an element of the
// variable's braced aggregate prvalue extends what its reference
// init-capture binds during constant evaluation too: `z` can be read, and
// the temporary is destroyed after what was declared later. GCC 16.1
// agrees (docs/status/deviations.md).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 and 22 destroy the temporary at the end of the initializer
struct Q {
  int v;
  int *p;
  constexpr Q(int v, int *p = nullptr) : v(v), p(p) {}
  constexpr ~Q() {
    if (p) *p = *p * 10 + v;
    v = -1;
  }
};
constexpr Q mk(int i, int *p) { return Q(i, p); }
template <class T> struct G { T m; int k; };
template <class T> G(T, int) -> G<T>;
constexpr int element() {
  int o = 1;
  {
    auto g = G{[&z = static_cast<const Q &>(mk(3, &o))] { return z.v; }, 1};
    Q b(4, &o);
    o = o * 10 + g.m();
  }
  return o;
}
static_assert(element() == 1343);
constexpr int argument() {
  int o = 1;
  int k = G{[&z = static_cast<const Q &>(mk(3, &o))] { return z.v; }, 1}.k;
  return o * 10 + k;
}
static_assert(argument() == 131);
constexpr auto s = G{[&z = static_cast<const int &>(3)] { return z; }, 1};
static_assert(s.m() == 3);
