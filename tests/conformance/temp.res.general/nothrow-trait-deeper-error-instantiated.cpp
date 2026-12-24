// nothrow-trait-deeper-error.cpp with the function instantiated where
// `Later` is complete. clang 22 and 19 reject it at the definition of `f`,
// and so does kiln; g++ 14 and 16.1 accept it and answer 1
// (docs/status/deviations.md, WP-5832).
//@ std: c++20
//@ expect: compile-fail
//@ skip(gcc): g++ accepts, see above
//@ diag: 16:23 note "in instantiation of exception specification for 'Ptr' requested here"
//@ diag: 17:37 note "in evaluation of exception specification for 'Z::Z' needed here"
#include <type_traits>
struct Later;
template <class U> struct Ptr {
  U *p = nullptr;
  Ptr() noexcept(std::is_nothrow_default_constructible<U>::value) {}
};
struct Z { Ptr<Later> x; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
struct Later { int i; };
int main() { return f<int>() - 1; }
