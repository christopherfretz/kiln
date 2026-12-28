// [temp.inst], [expr.prim.lambda.closure]. The outer call operator is dependent.
//@ expect: run
//@ std: c++20
//@ xfail(kiln): WP-6464 F16 follow-up, v<4> starts while parsing the outer lambda
//@ skip(gcc): GCC also starts v<4>
//@ stdout: 0
extern "C" int printf(const char *, ...);
int n; int start(int i) { ++n; return i; }
template <int N> int v = start(N);
template <int *P> struct A { static constexpr bool k = true; int x = 1; };
template <class T> concept C = sizeof([](int) noexcept(sizeof([](int i = A<&v<4>>{}.x) { return i; }) > 0) { return 1; }) > 0;
int main() { printf("%d\n", n); }
