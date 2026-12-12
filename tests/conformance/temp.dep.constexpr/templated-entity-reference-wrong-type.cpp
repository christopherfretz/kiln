// A reference argument is checked in the template definition.
//@ std: c++20
//@ expect: compile-fail

template <int &> struct R {};

template <class T> void f() {
  static long s;
  R<s> value;
}
