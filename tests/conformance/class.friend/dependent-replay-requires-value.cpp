// [expr.prim.req], [temp.res]: a requires-expression with a private constructor
// has the value true in the pattern. What the pattern forms once keeps it, as in
// clang: an array bound, a template argument, an alignment. An expression that
// each instantiation builds again has the value of that instantiation.
//@ expect: compile-ok
//@ std: c++20

template <int N> struct V { static constexpr int v = N; };
template <class Z> struct R;
class C {
  constexpr C(int) {}
  friend struct R<int>;
};
template <class Z> struct R {
  char arr[requires { C(1); } ? 4 : -1];
  using A = char[requires { C(1); } ? 4 : -1];
  using T = V<(requires { C(1); } ? 4 : 0)>;
  struct N { alignas(requires { C(1); } ? 16 : -1) char a; };
  static constexpr int val = requires { C(1); } ? 4 : 0;
  static const int out;
  enum { e = requires { C(1); } ? 4 : 0 };
  static constexpr int fn() {
    char a[requires { C(1); } ? 4 : -1] = {};
    return sizeof(a) + (requires { C(1); } ? 10 : 0);
  }
};
template <class Z> constexpr int R<Z>::out = requires { C(1); } ? 4 : 0;
static_assert(sizeof(R<int>::arr) == 4 && sizeof(R<long>::arr) == 4);
static_assert(sizeof(R<int>::A) == 4 && sizeof(R<long>::A) == 4);
static_assert(R<int>::T::v == 4 && R<long>::T::v == 4);
static_assert(alignof(R<int>::N) == 16 && alignof(R<long>::N) == 16);
static_assert(R<int>::val == 4 && R<long>::val == 0);
static_assert(R<int>::out == 4 && R<long>::out == 0);
static_assert(R<int>::e == 4 && R<long>::e == 0);
static_assert(R<int>::fn() == 14 && R<long>::fn() == 4);
