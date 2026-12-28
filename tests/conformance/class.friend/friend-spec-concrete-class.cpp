// [class.friend]/9, [except.spec]/4: in a class template, a friend that names
// a specialization of a member template of a class depending on no template
// parameter (`O<int>`) is checked for access and for its exception
// specification in each specialization, though its type depends on one (clang
// 19/22 and GCC 13 reject each; GCC 14/16.1 accept). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 25:22 error "friend function 'm' is a private member of 'O<int>'"
//@ diag: 29:8 note "in instantiation of template class 'A<int>' requested here"
//@ diag: 25:22 note "declared private here"
//@ diag: 26:22 error "exception specification in declaration does not match previous declaration"
//@ diag: 26:22 note "previous declaration is here"
//@ diag: 27:25 error "exception specification in declaration does not match previous declaration"
//@ diag: 27:25 note "previous declaration is here"
template <class U> struct O {
  template <class V> int n(V);
  struct I {
    template <class V> int n(V);
  };
private:
  template <class V> int m(V);
};
template <class T> struct A {
  friend int O<int>::m(T);
  friend int O<int>::n(T) noexcept;
  friend int O<int>::I::n(T) noexcept;
};
A<int> a;
