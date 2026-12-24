// GNU `noreturn` on a redeclaration of a class template's member that is
// neither the declaration in the class nor the definition: not the
// instantiation's, whose function type is the declaration's in the class
// (clang; WP-4505).
//@ expect: compile-ok
//@ strict-diags
//@ args: -Wno-out-of-line-declaration
//@ diag: 14:38 warning "non-void function does not return a value"
template <class T> struct Q { static void f(); };
template <class T> __attribute__((noreturn)) void Q<T>::f();
template <class T> void Q<T>::f() {}
template <> void Q<int>::f() {}

int g() { Q<int>::f(); Q<char>::f(); }
