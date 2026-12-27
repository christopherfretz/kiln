//@ expect: run
//@ std: c++14
//@ stdout: 7
//@ skip(clang): clang 19/22 instantiate the definition at a later reference only: `A<int>::a` is undefined at the link
// WP-6004: before C++17 a `static constexpr auto` member is not inline: its
// initializer in the class gives the type, and the definition outside the class,
// seen after the use, is still made for that use at the end of the unit
// ([temp.point]/7), as with g++.
extern "C" int printf(const char *, ...);
template <class T> struct A { static constexpr auto a = 7; };
const int *p() { return &A<int>::a; }
template <class T> constexpr int A<T>::a;
int main() { printf("%d\n", *p()); }
