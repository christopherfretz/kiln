// Overload resolution keeps a candidate whose signature has a
// braced-init-list with an element that destroys a temporary of a class
// with a constexpr destructor (narrowing-constexpr-destructor.cpp): GCC 14.2
// and 16.1 call the first `g` as kiln does, clang 19 and 22 the second
// (docs/status/deviations.md; WP-5599).
//@ skip(clang): clang calls the second `g`
//@ expect: run
//@ std: c++20
template <class T> struct S { int x = 5; constexpr ~S() {} };
template <class T> auto g(int) -> decltype(char{S<T>{}.x}, 1) { return 1; }
template <class T> int g(long) { return 2; }
int main() { return g<int>(0) == 1 ? 0 : 1; }
