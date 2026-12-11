// [dcl.attr.deprecated]/4, [temp.inst], [class.friend] (WP-4982):
// Under clang >= 22, dependent `typename T::N` / implicit-typename `T::N`
// friend declarations diagnose deprecation on `N` (while elaborated
// `friend struct T::N` does not), and a `[[deprecated]]` attribute introduced
// by a partial specialization or out-of-line member class template definition
// is diagnosed at its point of instantiation. See
// member-class-partial-and-typename-clang19.cpp for clang < 22.
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang>=22
//@ diag: 34:22 warning "'N' is deprecated: nc"
//@ diag: 37:12 note "in instantiation of template class 'ST<O<int>>' requested here"
//@ diag: 25:12 note "'N' has been explicitly marked deprecated here"
//@ diag: 35:13 warning "'N' is deprecated: nc"
//@ diag: 25:12 note "'N' has been explicitly marked deprecated here"
//@ diag: 40:21 warning "'IPart<int *>' is deprecated: ipart"
//@ diag: 27:30 note "'IPart<int *>' has been explicitly marked deprecated here"
//@ diag: 41:9 warning "'IPart<int *>' is deprecated: ipart"
//@ diag: 27:30 note "'IPart<int *>' has been explicitly marked deprecated here"
//@ diag: 43:20 warning "'IOol<char>' is deprecated: iool"
//@ diag: 30:46 note "'IOol<char>' has been explicitly marked deprecated here"
//@ diag: 44:9 warning "'IOol<char>' is deprecated: iool"
//@ diag: 30:46 note "'IOol<char>' has been explicitly marked deprecated here"
template<class T> struct O {
  struct [[deprecated("nc")]] N {};
  template<class U> struct IPart {};
  template<class U> struct [[deprecated("ipart")]] IPart<U*> {};
  template<class U> struct IOol;
};
template<class T> template<class U> struct [[deprecated("iool")]] O<T>::IOol {};

template<class T> struct ST {
  friend struct T::N;
  friend typename T::N;
  friend T::N;
};
ST<O<int>> st;

O<int>::IPart<int*>* p1;
O<int>::IPart<int*> v1;
O<int>::IPart<int*>* p2;
O<int>::IOol<char>* q1;
O<int>::IOol<char> q2;
O<int>::IOol<char>* q3;
