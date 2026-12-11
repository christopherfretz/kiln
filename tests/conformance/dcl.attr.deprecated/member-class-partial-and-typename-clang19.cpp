// [dcl.attr.deprecated]/4, [temp.inst], [class.friend] (WP-4982):
// Under clang < 22, dependent `typename T::N` / `T::N` friend declarations do
// not diagnose deprecation on `N`, and a `[[deprecated]]` attribute introduced
// only by a partial specialization or out-of-line member class template
// definition is diagnosed on subsequent uses rather than at the point of
// instantiation. See member-class-partial-and-typename-clang22.cpp for clang 22.
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang<22
//@ diag: 31:9 warning "'IPart<int *>' is deprecated: ipart"
//@ diag: 17:30 note "'IPart<int *>' has been explicitly marked deprecated here"
//@ diag: 34:9 warning "'IOol<char>' is deprecated: iool"
//@ diag: 20:46 note "'IOol<char>' has been explicitly marked deprecated here"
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
