// [temp.explicit]/10-12: valid combinations of enclosing class template and
// member explicit instantiations (controls for
// duplicate-member-after-class-inst.cpp; WP-3954).
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags

// 1. Explicit instantiation declaration (extern) followed by definition.
template <class T>
struct A {
  static int c;
  void f() {}
  struct Inner {};
};
template <class T> int A<T>::c = 0;
extern template struct A<int>;
template int A<int>::c;
template void A<int>::f();
template struct A<int>::Inner;

// 2. Member extern followed by enclosing class definition.
template <class T>
struct B {
  static int c;
  void f() {}
  struct Inner {};
};
template <class T> int B<T>::c = 0;
extern template int B<int>::c;
extern template void B<int>::f();
extern template struct B<int>::Inner;
template struct B<int>;

// 3. Extern class followed by def class.
template <class T>
struct C {
  static int c;
  void f() {}
};
template <class T> int C<T>::c = 0;
extern template struct C<int>;
template struct C<int>;

// 4. Member templates are NOT instantiated by enclosing class explicit inst.
template <class T>
struct D {
  template <class U> void mf() {}
  template <class U> struct MT {};
};
template struct D<int>;
template void D<int>::mf<double>();
template struct D<int>::MT<double>;

// 5. Members defined AFTER the enclosing class explicit instantiation are not
// instantiated by it, so explicit instantiation afterwards is valid.
template <class T>
struct E {
  static int c;
  void f();
};
template struct E<int>;
template <class T> int E<T>::c = 0;
template <class T> void E<T>::f() {}
template int E<int>::c;
template void E<int>::f();

// 6. Explicitly specialized members are skipped by enclosing class explicit inst.
template <class T>
struct F {
  static int c;
  void f() {}
};
template <class T> int F<T>::c = 0;
template <> int F<int>::c = 1;
template <> void F<int>::f() {}
template struct F<int>;

// 7. exclude_from_explicit_instantiation members are skipped.
template <class T>
struct G {
  __attribute__((exclude_from_explicit_instantiation)) void f() {}
};
template struct G<int>;
template void G<int>::f();

// 8. Implicitly instantiated member class is not upgraded by enclosing class.
template <class T>
struct H {
  struct Inner {};
};
H<int>::Inner h_inner;
template struct H<int>;
template struct H<int>::Inner;

// 9. Undefined static member after class explicit inst may still get extern.
template <class T>
struct I {
  static int c;
};
template struct I<int>;
extern template int I<int>::c;

// 10. Non-inline static const member with in-class initializer is only a
// declaration ([class.static.data]/3), not a definition; an out-of-line
// definition and explicit instantiation after the enclosing class's explicit
// instantiation are valid.
template <class T>
struct J {
  static const int ci = 3;
};
template struct J<int>;
template <class T> const int J<T>::ci;
template const int J<int>::ci;
