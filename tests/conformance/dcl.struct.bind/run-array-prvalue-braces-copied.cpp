// [dcl.struct.bind]/1: `auto [a, b]{x};` with an array prvalue `x` initializes
// each element from the corresponding element of `x`: the elements of the
// temporary are copied, in constant evaluation as at run time (WP-6319). GCC 14
// and 16.1 do the same in one dimension. clang 22 copies nothing, clang 19
// rejects this form.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 22 makes the array once, clang 19 rejects the form
//@ stdout: literal: +1 +2 c101 c102 -2 -1 [101 102] -102 -101
//@ stdout: list: +1 +2 c101 c102 -2 -1 [101 102] -102 -101
//@ stdout: parentheses inside: +1 +2 c101 c102 -2 -1 [101 102] -102 -101
//@ stdout: template: +1 +2 c101 c102 -2 -1 [101 102] -102 -101
//@ stdout: a copy throws: +1 +2 c101 -101 -2 -1 caught
//@ stdout: explicit copy constructor: [101 102]
//@ stdout: trivial destructor: [101 102]
//@ stdout: scalars: [1 2]
//@ stdout: namespace: [103 104]
//@ stdout: two dimensions: [102 103]
extern "C" int printf(const char *, ...);
int left = -1;
struct C {
  int v;
  C(int x) : v(x) { printf(" +%d", v); }
  C(const C &o) : v(o.v + 100) {
    if (left-- == 0)
      throw 1;
    printf(" c%d", v);
  }
  ~C() { printf(" -%d", v); }
};
struct E {
  int v;
  constexpr E(int x) : v(x) {}
  constexpr E(const E &o) : v(o.v + 100) {}
};
struct Explicit {
  int v;
  constexpr Explicit(int x) : v(x) {}
  constexpr explicit Explicit(const Explicit &o) : v(o.v + 100) {}
};
typedef C Two[2];

template <class T> constexpr int sum() {
  typedef T Arr[2];
  auto [a, b]{Arr{1, 2}};
  const auto [c, d]{(T[2]){3, 4}};
  return a.v + b.v * 1000 + c.v * 1000000 + (d.v - 104);
}
constexpr int sum2() {
  auto [a, b]{(E[2][2]){{1, 2}, {3, 4}}};
  return a[1].v + b[0].v * 1000;
}
static_assert(sum<E>() == 101 + 102 * 1000 + 103 * 1000000);
static_assert(sum<Explicit>() == sum<E>());
static_assert(sum2() == 102 + 103 * 1000);

template <class T> void dependent() {
  auto [a, b]{(T[2]){1, 2}};
  printf(" [%d %d]", a.v, b.v);
}
auto [g, h]{(E[2]){3, 4}};

int main() {
  printf("literal:");
  {
    auto [a, b]{(C[2]){1, 2}};
    printf(" [%d %d]", a.v, b.v);
  }
  printf("\nlist:");
  {
    auto [a, b]{Two{1, 2}};
    printf(" [%d %d]", a.v, b.v);
  }
  printf("\nparentheses inside:");
  {
    const auto [a, b]{(Two{1, 2})};
    printf(" [%d %d]", a.v, b.v);
  }
  printf("\ntemplate:");
  dependent<C>();
  printf("\na copy throws:");
  try {
    left = 1;
    auto [a, b]{Two{1, 2}};
  } catch (int) {
    printf(" caught");
  }
  {
    auto [a, b]{(Explicit[2]){1, 2}};
    printf("\nexplicit copy constructor: [%d %d]", a.v, b.v);
  }
  {
    auto [a, b]{(E[2]){1, 2}};
    printf("\ntrivial destructor: [%d %d]", a.v, b.v);
  }
  {
    auto [a, b]{(int[2]){1, 2}};
    printf("\nscalars: [%d %d]", a, b);
  }
  printf("\nnamespace: [%d %d]", g.v, h.v);
  auto [a, b]{(E[2][2]){{1, 2}, {3, 4}}};
  printf("\ntwo dimensions: [%d %d]\n", a[1].v, b[0].v);
}
