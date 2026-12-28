// [class.friend]/9: a friend declaration of a class template that names a
// private member template's specialization needs access in each
// specialization of its class, whether it repeats, leaves out or adds the
// template's `constexpr` (clang 19/22 and GCC 13 reject each; GCC 14/16
// only the template-ids). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 49:17 error "friend function 'm' is a private member of 'B'"
//@ diag: 57:8 note "in instantiation of template class 'A<int>' requested here"
//@ diag: 49:17 note "implicitly declared private here"
//@ diag: 50:17 error "friend function 'm' is a private member of 'B'"
//@ diag: 50:17 note "implicitly declared private here"
//@ diag: 51:27 error "friend function 'm' is a private member of 'B'"
//@ diag: 51:27 note "implicitly declared private here"
//@ diag: 52:17 error "friend function 'n' is a private member of 'B'"
//@ diag: 52:17 note "implicitly declared private here"
//@ diag: 53:17 error "friend function 'n' is a private member of 'B'"
//@ diag: 53:17 note "implicitly declared private here"
//@ diag: 54:13 error "friend function 'B' is a private member of 'B'"
//@ diag: 54:13 note "implicitly declared private here"
//@ diag: 49:17 error "friend function 'm' is a private member of 'B'"
//@ diag: 58:9 note "in instantiation of template class 'A<char>' requested here"
//@ diag: 49:17 note "implicitly declared private here"
//@ diag: 50:17 error "friend function 'm' is a private member of 'B'"
//@ diag: 50:17 note "implicitly declared private here"
//@ diag: 51:27 error "friend function 'm' is a private member of 'B'"
//@ diag: 51:27 note "implicitly declared private here"
//@ diag: 52:17 error "friend function 'n' is a private member of 'B'"
//@ diag: 52:17 note "implicitly declared private here"
//@ diag: 53:17 error "friend function 'n' is a private member of 'B'"
//@ diag: 53:17 note "implicitly declared private here"
//@ diag: 54:13 error "friend function 'B' is a private member of 'B'"
//@ diag: 54:13 note "implicitly declared private here"
//@ diag: 60:17 error "friend function 'm' is a private member of 'B'"
//@ diag: 60:17 note "implicitly declared private here"
//@ diag: 61:17 error "friend function 'm' is a private member of 'B'"
//@ diag: 61:17 note "implicitly declared private here"
//@ diag: 62:13 error "friend function 'B' is a private member of 'B'"
//@ diag: 62:13 note "implicitly declared private here"
template <class T> struct A;
class B {
  friend struct A<long>;
  template <class T> constexpr int m(T);
  template <class T> int n(T);
  template <class T> constexpr B(T);
};
template <class T> struct A {
  friend int B::m<T>(T);
  friend int B::m(T &);
  friend constexpr int B::m(T *);
  friend int B::n<T>(T);
  friend int B::n(T *);
  friend B::B(T);
};
A<long> ok; // a friend of B
A<int> bad;
A<char> again;
template <class T> struct NonDep { // at the definition
  friend int B::m<short>(short);
  friend int B::m(float);
  friend B::B(float);
};
