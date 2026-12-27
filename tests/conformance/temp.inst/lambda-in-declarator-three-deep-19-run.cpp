// [temp.inst], [expr.prim.lambda.closure]. At level 19 kiln keeps the
// earlier result in these two three-deep forms. Clang 19 starts both.
//@ std: c++20
//@ expect: run
//@ requires: clang<22
//@ skip(clang): Clang 19 starts both variable templates
//@ skip(gcc): this test records kiln's level 19 behavior
//@ stdout: 0
extern "C" int printf(const char *, ...);
int n;
int start(int i) { ++n; return i; }
template <int N> int v = start(N);
template <int *P> struct A { int x = 1; };

void f(auto, int q = sizeof([](int q = sizeof([](int) noexcept(sizeof([](int i = A<&v<4>>{}.x) { return i; }) > 0) { return 1; })) { return q; })) {}
auto gl = [](auto, int q = sizeof([](int q = sizeof([](int) noexcept(sizeof([](int i = A<&v<5>>{}.x) { return i; }) > 0) { return 1; })) { return q; })) { return q; };
int main() { printf("%d\n", n); }
