// [except.spec]/4: a friend declaration that names a function template
// specialization, by a template-id or by deduction, has the exception
// specification of the specialization, in an ordinary class and in each
// specialization of a class template (clang 19/22 reject each; GCC
// 13/14/16 the first three, and GCC 13 those of Dep). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 40:17 error "exception specification in declaration does not match previous declaration"
//@ diag: 40:17 note "previous declaration is here"
//@ diag: 42:17 error "'n<int>' is missing exception specification 'noexcept'"
//@ diag: 42:17 note "previous declaration is here"
//@ diag: 43:17 error "'o<char>' is missing exception specification 'noexcept(sizeof(char) == 1)'"
//@ diag: 43:17 note "previous declaration is here"
//@ diag: 41:27 error "exception specification in declaration does not match previous declaration"
//@ diag: 41:27 note "previous declaration is here"
//@ diag: 49:17 error "exception specification in declaration does not match previous declaration"
//@ diag: 54:12 note "in instantiation of template class 'Dep<short>' requested here"
//@ diag: 49:17 note "previous declaration is here"
//@ diag: 50:17 error "'n<short>' is missing exception specification 'noexcept'"
//@ diag: 50:17 note "previous declaration is here"
//@ diag: 51:17 error "exception specification in declaration does not match previous declaration"
//@ diag: 51:17 note "previous declaration is here"
//@ diag: 56:17 error "exception specification in declaration does not match previous declaration"
//@ diag: 56:17 note "previous declaration is here"
//@ diag: 58:17 error "'n<float>' is missing exception specification 'noexcept'"
//@ diag: 58:17 note "previous declaration is here"
//@ diag: 59:17 error "exception specification in declaration does not match previous declaration"
//@ diag: 59:17 note "previous declaration is here"
//@ diag: 60:17 error "exception specification in declaration does not match previous declaration"
//@ diag: 60:17 note "previous declaration is here"
//@ diag: 57:17 error "exception specification in declaration does not match previous declaration"
//@ diag: 57:17 note "previous declaration is here"
struct B {
  template <class T> constexpr int m(T);
  template <class T> constexpr int n(T) noexcept;
  template <class T> int o(T) noexcept(sizeof(T) == 1);
};
struct A {
  friend int B::m(int) noexcept;
  friend constexpr int B::m(long) noexcept(sizeof(int) == 4);
  friend int B::n(int);
  friend int B::o(char);
  friend int B::m(char) noexcept(false); // the same: potentially throwing
  friend int B::n(char) noexcept(true);
  friend int B::o(int);
};
template <class T> struct Dep {
  friend int B::m(T) noexcept;
  friend int B::n(T);
  friend int B::o(T) noexcept(sizeof(T) == 2);
  friend int B::n(T *) noexcept(sizeof(T *) > 1);
};
Dep<short> dep;
template <class T> struct NonDep { // at the definition
  friend int B::m(float) noexcept;
  friend int B::m(double) noexcept(sizeof(int) == 4);
  friend int B::n(float);
  friend int B::o(float) noexcept;
  friend int B::m<bool>(bool) noexcept;
  friend int B::o(bool) noexcept;
};
