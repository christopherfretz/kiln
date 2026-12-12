// A reference argument is checked in the template definition.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 10:5 error "value of type 'long' is not implicitly convertible to 'int &'"

template <int &> struct R {};

template <class T> void f() {
  static long s;
  R<s> value;
}
