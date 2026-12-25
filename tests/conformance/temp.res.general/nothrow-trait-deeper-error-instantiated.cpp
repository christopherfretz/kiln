// nothrow-trait-deeper-error.cpp with the function instantiated where
// `Later` is complete. clang 22 and 19 reject it at the definition of `f`,
// and so does kiln; g++ 14 and 16.1 accept it and answer 1
// (docs/status/deviations.md, WP-5832).
//@ std: c++20
//@ expect: compile-fail
//@ skip(gcc): g++ accepts, see above
//@ strict-diags
//@ diag: 16:33 error "incomplete type 'Later' used in type trait expression"
//@ diag: 20:55 note "in instantiation of static data member 'is_nothrow_default_constructible<Later>::value' requested here"
//@ diag: 22:23 note "in instantiation of exception specification for 'Ptr' requested here"
//@ diag: 23:37 note "in evaluation of exception specification for 'Z::Z' needed here"
//@ diag: 14:8 note "forward declaration of 'Later'"
struct Later;
template <class T> struct is_nothrow_default_constructible { // as the library's
  static constexpr bool value = __is_nothrow_constructible(T);
};
template <class U> struct Ptr {
  U *p = nullptr;
  Ptr() noexcept(is_nothrow_default_constructible<U>::value) {}
};
struct Z { Ptr<Later> x; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
struct Later { int i; };
int main() { return f<int>() - 1; }
