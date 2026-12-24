// [temp.constr.atomic]: a private constructor in the constraint of a member that
// is no function template leaves it unsatisfied; the class reports the clause of a
// friend, and a function its own parameters.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 38:10 error "constraints not satisfied for class template 'N' [with T = int]"
//@ diag: 28:39 note "because substituted constraint expression is ill-formed: calling a private constructor of class 'C'"
//@ diag: 39:10 error "constraints not satisfied for alias template 'A' [with T = int]"
//@ diag: 29:39 note "because substituted constraint expression is ill-formed: calling a private constructor of class 'C'"
//@ diag: 40:26 error "invalid reference to function 'plain': constraints not satisfied"
//@ diag: 30:42 note "because substituted constraint expression is ill-formed: calling a private constructor of class 'C'"
//@ diag: 53:37 error "calling a private constructor of class 'D'"
//@ diag: 56:9 note "in instantiation of template class 'S<long>' requested here"
//@ diag: 46:3 note "implicitly declared private here"
//@ diag: 31:22 error "calling a private constructor of class 'C'"
//@ diag: 41:31 note "in instantiation of member function 'R<char>::param' requested here"
//@ diag: 21:3 note "implicitly declared private here"
template <class Z> struct R;
class C {
  C(int) {}
  friend struct R<int>;

public:
  C();
};
template <class Z> struct R {
  template <class T> requires (sizeof(C(1)) > 0) struct N {};
  template <class T> requires (sizeof(C(1)) > 0) using A = int;
  static int plain(int) requires (sizeof(C(1)) > 0);
  int param(decltype(C(1), 1)) { return 1; }
};
R<int>::N<int> n1;
R<int>::A<int> a1;
int p1 = sizeof(R<int>::plain(1));
int d1(R<int> &r) { return r.param(1); }

R<long>::N<int> n2;
R<long>::A<int> a2;
int p2 = sizeof(R<long>::plain(1));
int d3(R<char> &r) { return r.param(1); }

// A friend's constraint is checked with the class.
template <class Z> struct S;
class D {
  D(int) {}
  friend struct S<int>;

public:
  D();
};
template <class Z> struct S {
  friend int fr(S) requires (sizeof(D(1)) > 0) { return 1; }
};
int f1 = fr(S<int>());
S<long> s2;
