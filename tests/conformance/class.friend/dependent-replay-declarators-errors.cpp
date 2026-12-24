// [class.friend]: a constructor in the trailing return type of a function is
// checked with the function's definition, that of a data member with the class.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 35:12 error "calling a private constructor of class 'D'"
//@ diag: 38:9 note "in instantiation of template class 'S<long>' requested here"
//@ diag: 28:3 note "implicitly declared private here"
//@ diag: 21:26 error "calling a private constructor of class 'C'"
//@ diag: 24:31 note "in instantiation of member function 'R<long>::ret' requested here"
//@ diag: 14:3 note "implicitly declared private here"
template <class Z> struct R;
class C {
  C(int) {}
  friend struct R<int>;

public:
  C();
};
template <class Z> struct R {
  auto ret() -> decltype(C(1), 1) { return 1; }
};
int u1(R<int> &r) { return r.ret(); }
int u2(R<long> &r) { return r.ret(); }

template <class Z> struct S;
class D {
  D(int) {}
  friend struct S<int>;

public:
  D();
};
template <class Z> struct S {
  decltype(D(1), 1) field;
};
S<int> s1;
S<long> s2;
