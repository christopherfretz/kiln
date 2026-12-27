// The known limit of holding an error of an exception specification
// (nothrow-trait-held-error.cpp): an error inside a further instantiation
// the `noexcept` names (here a class like the library's trait, over a type
// that is not complete yet) cannot be undone and is diagnosed at the template's
// definition, as clang 22 and 19 do. g++ 14 and 16.1 accept the program: no
// diagnostic is required while `f` has no instantiation
// ([temp.res.general]/6; docs/status/deviations.md, WP-5832).
//@ std: c++20
//@ expect: compile-fail
//@ skip(gcc): g++ accepts, see above
//@ strict-diags
//@ diag: 19:33 error "incomplete type 'Later' used in type trait expression"
//@ diag: 23:55 note "in instantiation of static data member 'is_nothrow_default_constructible<Later>::value' requested here"
//@ diag: 25:23 note "in instantiation of exception specification for 'Ptr' requested here"
//@ diag: 26:37 note "in evaluation of exception specification for 'Z::Z' needed here"
//@ diag: 17:8 note "forward declaration of 'Later'"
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
int main() {}
