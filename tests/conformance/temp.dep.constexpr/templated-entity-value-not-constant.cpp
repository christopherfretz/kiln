// A by-value argument still needs a constant in the template definition.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 10:5 error "non-type template argument is not a constant expression"

template <int> struct V {};

template <class T> void f() {
  static int s;
  V<s> value;
}
