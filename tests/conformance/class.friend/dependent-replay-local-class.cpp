// [class.access]/6, [temp.friend]/1, [class.local]/1: a class befriends one
// specialization of a member function template. The uses of its private members
// in the member functions of a local class are checked in each instantiation:
// `f<int>` is a friend, `f<long>` is not (WP-6009).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 29:14 error "'q' is a private member of 'L'"
//@ diag: 28:10 note "in instantiation of member function 'M::f(long)::X::X' requested here"
//@ diag: 36:28 note "in instantiation of function template specialization 'M::f<long>' requested here"
//@ diag: 24:14 note "implicitly declared private here"
//@ diag: 30:25 error "'p' is a private member of 'L'"
//@ diag: 28:10 note "in instantiation of member function 'M::f(long)::X::f' requested here"
//@ diag: 36:28 note "in instantiation of function template specialization 'M::f<long>' requested here"
//@ diag: 23:24 note "implicitly declared private here"
//@ diag: 31:53 error "'p' is a private member of 'L'"
//@ diag: 31:29 note "in instantiation of member function 'M::f(long)::X::g()::Y::h' requested here"
//@ diag: 28:10 note "in instantiation of member function 'M::f(long)::X::g' requested here"
//@ diag: 36:28 note "in instantiation of function template specialization 'M::f<long>' requested here"
//@ diag: 23:24 note "implicitly declared private here"
struct M { template<class U> int f(U); };
class L {
  static constexpr int p = 5;
  static int q;
  friend int M::f<int>(int);
};
template<class U> int M::f(U) {
  struct X {
    X() { L::q = 1; }
    int f() { return L::p; }
    static int g() { struct Y { int h() { return L::p; } }; return Y().h(); }
  };
  return X().f() + X::g();
}
int befriended(M& m) { return m.f(1); }
int other(M& m) { return m.f(1L); }
