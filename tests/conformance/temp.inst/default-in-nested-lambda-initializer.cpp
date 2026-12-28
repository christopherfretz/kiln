// [temp.inst], [expr.prim.lambda.closure]. The outer call operator is dependent.
//@ expect: compile-ok
//@ std: c++20
//@ xfail(kiln): WP-6464 F16 follow-up, w<int> is instantiated while parsing the outer lambda
//@ skip(gcc): GCC also instantiates w<int>
template <class T> int w = T::none;
template <int *P> struct A { int x = 1; };
template <class T> concept C = sizeof([](int) noexcept(sizeof([](int i = A<&w<int>>{}.x) { return i; }) > 0) { return 1; }) > 0;
int main() {}
