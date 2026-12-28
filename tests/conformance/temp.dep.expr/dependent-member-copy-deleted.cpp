// [temp.inst], [dcl.init.general]: diagnose the deleted copy when
// the member function is instantiated.
//@ std: c++17
//@ expect: compile-fail
//@ diag: 12:16 error "call to deleted constructor of 'S'"
//@ diag: 14:22 note "in instantiation of member function 'X<int>::f' requested here"
//@ diag: 9:27 note "'S' has been explicitly marked deleted here"
template<class T> struct D {};
struct S { S() = default; S(const S&) = delete; };
struct B { S m; };
template<class T> struct X : B, D<T> {
  void f() { S t(m); }
};
void g(X<int> x) { x.f(); }
