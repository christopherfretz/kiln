// [temp.inst], [expr.prim.lambda.closure] (WP-6759). The inner lambda's
// default argument names v only as a template argument. Once the outer
// lambda's parameters end, its call operator is the context.
//@ expect: run
//@ std: c++20
//@ skip(gcc): GCC 14 and 16 start v<0> in the concept
int started[19];
int start(int i) {
  ++started[i];
  return i;
}
template <int N> int v = start(N);
template <int *> struct A { int x = 1; };

// 0-10. The outer lambda opens inside a template.
template <class T> concept C = sizeof([](int)
    noexcept(sizeof([](int i = A<&v<0>>{}.x) { return i; }) > 0) { return 1; }) > 0;
template <class T> concept D = sizeof([](int)
    -> decltype([](int i = A<&v<1>>{}.x) { return i; }()) { return 1; }) > 0;
template <class T, int N = sizeof([](int)
    noexcept(sizeof([](int i = A<&v<2>>{}.x) { return i; }) > 0) { return 1; })>
struct Value {};
template <class T, class U = decltype([](int)
    -> decltype(sizeof([](auto, int i = A<&v<3>>{}.x) { return i; }), 1) { return 1; })>
struct Type {};
template <class T> int val = sizeof([](int)
    -> decltype(sizeof([](int i = A<&v<4>>{}.x) { return i; }), 1) { return 1; });
template <class T> requires(sizeof([](int)
    noexcept(sizeof([](int i = A<&v<5>>{}.x) { return i; }) > 0) { return 1; }) > 0)
void before(T);
template <class T> void after(T) requires(sizeof([](int)
    -> decltype([](int i = A<&v<6>>{}.x) { return i; }()) { return 1; }) > 0);
template <class T> void spec(T) noexcept(sizeof([](int)
    -> decltype(sizeof([](int i = A<&v<7>>{}.x) { return i; }), 1) { return 1; }) > 0);
struct M {
  template <class T> void param(T, int = sizeof([](int)
      noexcept(sizeof([](int i = A<&v<8>>{}.x) { return i; }) > 0) { return 1; }));
  template <class T, int N = sizeof([](int)
      -> decltype(sizeof([](int i = A<&v<9>>{}.x) { return i; }), 1) { return 1; })>
  void head(T);
};
template <class T> auto deep(T) -> decltype(sizeof([](int) noexcept(sizeof([](int)
    -> decltype(sizeof([](int i = A<&v<10>>{}.x) { return i; }), 1) { return 1; }) > 0)
    { return 1; }));

// 11. A template head alone does not defer the start.
template <class T> concept Direct = sizeof([](int i = A<&v<11>>{}.x) { return i; }) > 0;

// 12-16. Only the inner lambda is a template. Its head opens too late.
int a = sizeof([](int)
    noexcept(sizeof([](auto, int i = A<&v<12>>{}.x) { return i; }) > 0) { return 1; });
int b = sizeof([](int) -> decltype(sizeof(
    []<class U>(U, int i = A<&v<13>>{}.x) { return i; }), 1) { return 1; });
void plain() {
  (void)sizeof([](int)
      -> decltype(sizeof([](auto, int i = A<&v<14>>{}.x) { return i; }), 1) { return 1; });
}
struct N {
  void one(int = sizeof([](int) noexcept(sizeof(
      []<class U>(U, int i = A<&v<15>>{}.x) { return i; }) > 0) { return 1; }));
  void two(int = sizeof([](int) noexcept(sizeof([](int)
      -> decltype(sizeof([](auto, int i = A<&v<16>>{}.x) { return i; }), 1) { return 1; }) > 0)
      { return 1; }));
};

// 17-18. Only an invented head surrounds the outer lambda.
void abbreviated(auto, int = sizeof([](int)
    noexcept(sizeof([](int i = A<&v<17>>{}.x) { return i; }) > 0) { return 1; }));
void exception(auto) noexcept(sizeof([](int) -> decltype(sizeof(
    []<class U>(U, int i = A<&v<18>>{}.x) { return i; }), 1) { return 1; }) > 0);

int main() {
  for (int i = 0; i < 19; ++i) {
    int expected = i >= 11;
#if __clang_major__ < 22
    expected = expected && i < 17;
#endif
    if (started[i] != expected)
      return i + 1;
  }
}
