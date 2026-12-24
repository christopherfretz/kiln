// GNU `noreturn` written only on the definition of a class template's member
// function is not the instantiation's: it is part of the function type, which
// comes from the declaration in the class (clang; WP-4505). One in the class
// is, with or without the definition's.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 16:36 warning "non-void function does not return a value"
template <class T> struct N {
  static void on_definition();
  __attribute__((noreturn)) static void in_class();
  __attribute__((noreturn)) static void both();
};
template <class T> __attribute__((noreturn)) void N<T>::on_definition() { for (;;) {} }
template <class T> void N<T>::in_class() { for (;;) {} }
template <class T> __attribute__((noreturn)) void N<T>::both() { for (;;) {} }
int a() { N<int>::on_definition(); }
int b() { N<int>::in_class(); }
int c() { N<int>::both(); }
