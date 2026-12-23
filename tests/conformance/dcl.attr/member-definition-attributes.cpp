// Attributes that diagnose a use, written only on the out-of-class
// definition of a class template's member (WP-4505; clang
// `InstantiateAttrs`).
//@ expect: compile-fail
//@ strict-diags
//@ args: -Wunused-result -Wformat
//@ diag: 35:5 warning "'dep' is deprecated: old"
//@ diag: 28:35 note "'dep' has been explicitly marked deprecated here"
//@ diag: 36:5 error "'gone' is unavailable"
//@ diag: 22:15 note "'gone' has been explicitly marked unavailable here"
//@ diag: 37:3 warning "ignoring return value of function declared with 'nodiscard' attribute"
//@ diag: 38:17 warning "format specifies type 'char *' but the argument has type 'int'"
//@ diag: 39:5 warning "size"
//@ diag: 32:35 note "from 'diagnose_if' attribute on 'when':"
//@ diag: 41:5 warning "'both' is deprecated: on the definition"
//@ diag: 33:35 note "'both' has been explicitly marked deprecated here"
//@ diag: 58:12 warning "'dep' is deprecated: old"
//@ diag: 28:35 note "'dep' has been explicitly marked deprecated here"
//@ diag: 59:3 warning "ignoring return value of function declared with 'nodiscard' attribute"
template <class T> struct K {
  static void dep();
  static void gone();
  static int ignored();
  void print(const char*, ...);
  static void when();
  __attribute__((deprecated("in the class"))) static void both();
};
template <class T> __attribute__((deprecated("old"))) void K<T>::dep() {}
template <class T> __attribute__((unavailable)) void K<T>::gone() {}
template <class T> [[nodiscard]] int K<T>::ignored() { return 1; }
template <class T> __attribute__((format(printf, 2, 3))) void K<T>::print(const char*, ...) {}
template <class T> __attribute__((diagnose_if(sizeof(T) == 4, "size", "warning"))) void K<T>::when() {}
template <class T> __attribute__((deprecated("on the definition"))) void K<T>::both() {}
void use(K<int>& k) {
  k.dep();
  k.gone();
  k.ignored();
  k.print("%s", 1);
  k.when();
  K<char>::when();
  k.both();
}

// Instantiated before the definition: it adds nothing.
template <class T> struct L { static void f(); static int g(); };
L<int> before;
template <class T> __attribute__((deprecated)) void L<T>::f() {}
template <class T> [[nodiscard]] int L<T>::g() { return 1; }
void late() {
  L<int>::f();
  L<int>::g();
}

// An explicit specialization takes the member's.
template <> void K<char>::dep() {}
template <> int K<char>::ignored() { return 2; }
void spec() {
  K<char>::dep();
  K<char>::ignored();
}
