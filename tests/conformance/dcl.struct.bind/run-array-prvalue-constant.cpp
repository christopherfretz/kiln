// [dcl.struct.bind]/1: `auto [a, b] = x;` and `auto [a, b](x);` with an array
// prvalue `x` make the array once, in constant evaluation as at run time, also
// for a class with a trivial destructor: nothing is copied (WP-6319). clang 19
// and 22 and GCC 14 and 16.1 agree. An lvalue array is copied.
//@ expect: run
//@ std: c++20
//@ stdout: = x: 1 2, (x): 1 2, x[2][2]: 2 3, an lvalue: 101 102
//@ stdout: no copy constructor: 1 2, 1 2
extern "C" int printf(const char *, ...);
struct E {
  int v;
  constexpr E(int x) : v(x) {}
  constexpr E(const E &o) : v(o.v + 100) {}
};
struct NoCopy {
  int v;
  constexpr NoCopy(int x) : v(x) {}
  NoCopy(const NoCopy &) = delete;
};
template <class T> constexpr int copy_form() {
  typedef T Arr[2];
  auto [a, b] = Arr{1, 2};
  const auto [c, d] = (T[2]){3, 4};
  return a.v + b.v * 1000 + c.v * 1000000 + (d.v - 4);
}
template <class T> constexpr int direct_form() {
  typedef T Arr[2];
  auto [a, b](Arr{1, 2});
  const auto [c, d]((T[2]){3, 4});
  return a.v + b.v * 1000 + c.v * 1000000 + (d.v - 4);
}
constexpr int two_dimensions() {
  auto [a, b] = (E[2][2]){{1, 2}, {3, 4}};
  auto [c, d]((E[2][2]){{1, 2}, {3, 4}});
  return a[1].v == c[1].v && b[0].v == d[0].v ? a[1].v + b[0].v * 1000 : -1;
}
constexpr int lvalue() {
  E x[2] = {1, 2};
  auto [a, b] = x;
  return a.v + b.v * 1000;
}
static_assert(copy_form<E>() == 3002001);
static_assert(direct_form<E>() == 3002001);
static_assert(copy_form<NoCopy>() == 3002001);
static_assert(direct_form<NoCopy>() == 3002001);
static_assert(two_dimensions() == 3002);
static_assert(lvalue() == 102101);

int main() {
  {
    auto [a, b] = (E[2]){1, 2};
    printf("= x: %d %d", a.v, b.v);
  }
  {
    auto [a, b]((E[2]){1, 2});
    printf(", (x): %d %d", a.v, b.v);
  }
  {
    auto [a, b] = (E[2][2]){{1, 2}, {3, 4}};
    printf(", x[2][2]: %d %d", a[1].v, b[0].v);
  }
  {
    E x[2] = {1, 2};
    auto [a, b] = x;
    printf(", an lvalue: %d %d\n", a.v, b.v);
  }
  auto [a, b] = (NoCopy[2]){1, 2};
  auto [c, d]((NoCopy[2]){1, 2});
  printf("no copy constructor: %d %d, %d %d\n", a.v, b.v, c.v, d.v);
}
