// [class.friend]: a private constructor in the type of a data member is an error
// of the class, also where a macro makes the expression and a member function
// follows. One in a member function's return type is an error of its definition,
// also where a macro makes the specifiers in front of it.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 31:12 error "calling a private constructor of class 'C'"
//@ diag: 18:18 note "expanded from macro 'ONE'"
//@ diag: 35:9 note "in instantiation of template class 'R<long>' requested here"
//@ diag: 21:3 note "implicitly declared private here"
//@ diag: 38:31 error "calling a private constructor of class 'C'"
//@ diag: 18:18 note "expanded from macro 'ONE'"
//@ diag: 42:18 note "in instantiation of member function 'S<long>::f' requested here"
//@ diag: 21:3 note "implicitly declared private here"
template <class Z> struct R;
template <class Z> struct S;
#define ONE(...) C(__VA_ARGS__)
#define STATIC static
class C {
  C(int) {}
  friend struct R<int>;
  friend struct S<int>;

public:
  C();
};

// The class.
template <class Z> struct R {
  decltype(ONE(1), 1) a;
  static int s(int) { return 1; }
};
R<int> ok;
R<long> bad;

template <class Z> struct S {
  STATIC auto f() -> decltype(ONE(1), 1) { return 1; }
  STATIC int g() { return 1; }
};
int x = S<int>::f() + S<long>::g();
int y = S<long>::f();
