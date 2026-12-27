// [temp.inst], [expr.prim.lambda.closure] (WP-6759). Instantiating w<int>
// while parsing the outer lambda's exception specification would be ill-formed.
//@ expect: compile-ok
//@ std: c++20
//@ skip(gcc): GCC 14 and 16 instantiate w<int> in the concept
template <class T> int w = T::none;
template <int *P> struct A { int x = 1; };
template <class T> concept C = sizeof([](int)
    noexcept(sizeof([](int i = A<&w<int>>{}.x) { return i; }) > 0) { return 1; }) > 0;
int main() {}
