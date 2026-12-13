// [expr.const]/19: an instantiated non-constexpr out-of-line defaulted special
// member of a class template is rejected when its body contains a non-constant
// call to a consteval function, whether used after or before the definition
// (WP-4977).
//@ expect: compile-fail
//@ std: c++23
//@ skip(clang): clang accepts non-constant calls to an out-of-line defaulted template constructor
//@ strict-diags
//@ diag: 28:11 error "call to consteval function 'sq' is not a constant expression"
//@ diag: 31:26 note "in defaulted default constructor for 'A<int>' first required here"
//@ diag: 32:8 note "in instantiation of member function 'A<int>::A' requested here"
//@ diag: 31:26 note "in the default initializer of 'x'"
//@ diag: 28:3 note "declared here"
//@ diag: 28:14 note "read of non-const variable 'g' is not allowed in a constant expression"
//@ diag: 25:5 note "declared here"
//@ diag: 35:11 error "call to consteval function 'sq' is not a constant expression"
//@ diag: 39:26 note "in defaulted default constructor for 'B<int>' first required here"
//@ diag: 38:8 note "in instantiation of member function 'B<int>::B' requested here"
//@ diag: 39:26 note "in the default initializer of 'x'"
//@ diag: 35:3 note "declared here"
//@ diag: 35:14 note "read of non-const variable 'g' is not allowed in a constant expression"
//@ diag: 25:5 note "declared here"

consteval int sq(int x) { return x * x; }
int g;

template <class T> struct A {
  int x = sq(g);
  A();
};
template <class T> A<T>::A() = default;
A<int> a;

template <class T> struct B {
  int x = sq(g);
  B();
};
B<int> b;
template <class T> B<T>::B() = default;
