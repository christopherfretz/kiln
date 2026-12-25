// [except.spec]/4: a friend of a class template that depends on a template
// parameter only in its exception specification names one specialization, or
// one constructor, and is compared with it in each specialization of the
// class. A `noexcept` equal to the member's in one of them is accepted there
// (GCC 14/16 compare none, GCC 13 some; clang 19/22 reject each at the definition,
// `Ok` too). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ skip(clang): clang rejects a dependent specification at the definition, whatever its value, and misses those of Ptr that depend on T
//@ skip(gcc): GCC 14/16 do not compare the exception specification of a friend of a class template
//@ diag: 46:17 error "exception specification in declaration does not match previous declaration"
//@ diag: 46:17 note "previous declaration is here"
//@ diag: 47:13 error "exception specification in declaration does not match previous declaration"
//@ diag: 33:22 note "previous declaration is here"
//@ diag: 38:17 error "exception specification in declaration does not match previous declaration"
//@ diag: 50:8 note "in instantiation of template class 'A<int>' requested here"
//@ diag: 38:17 note "previous declaration is here"
//@ diag: 39:17 error "exception specification in declaration does not match previous declaration"
//@ diag: 39:17 note "previous declaration is here"
//@ diag: 40:13 error "exception specification in declaration does not match previous declaration"
//@ diag: 33:22 note "previous declaration is here"
//@ diag: 41:13 error "exception specification in declaration does not match previous declaration"
//@ diag: 34:3 note "previous declaration is here"
//@ diag: 44:17 error "exception specification in declaration does not match previous declaration"
//@ diag: 51:10 note "in instantiation of template class 'Ptr<int>' requested here"
//@ diag: 44:17 note "previous declaration is here"
//@ diag: 45:17 error "exception specification in declaration does not match previous declaration"
//@ diag: 45:17 note "previous declaration is here"
struct B {
  template <class T> int m(T);
  template <class T> int p(T);
  template <class T> B(T);
  B(int *);
};
template <> int B::p(int) { return 1; }
template <class T> struct A {
  friend int B::m(int) noexcept(sizeof(T) == 4);
  friend int B::m<long>(long) noexcept(sizeof(T) == 4);
  friend B::B(int) noexcept(sizeof(T) == 4);
  friend B::B(int *) noexcept(sizeof(T) == 4);
};
template <class T> struct Ptr {
  friend int B::m(T *) noexcept(sizeof(T) == 4);
  friend int B::m<T **>(T **) noexcept(sizeof(T) == 4);
  friend int B::p(int) noexcept;
  friend B::B(char) noexcept(sizeof(int) == 4);
};
A<char> ok;
A<int> bad;
Ptr<int> ptr;
template <class T> struct Ok {
  friend B::B(T) noexcept(sizeof(T) == 1);
};
Ok<long> ok2;
