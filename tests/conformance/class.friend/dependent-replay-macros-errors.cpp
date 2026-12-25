// [class.friend]: a private constructor in the type of a data member is an error
// of the class, also where a macro makes the expression and a member function
// follows. One in a member function's return type is an error of its definition,
// also where a macro makes the specifiers in front of it.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 35:12 error "calling a private constructor of class 'C'"
//@ diag: 22:18 note "expanded from macro 'ONE'"
//@ diag: 39:9 note "in instantiation of template class 'R<long>' requested here"
//@ diag: 25:3 note "implicitly declared private here"
//@ diag: 42:31 error "calling a private constructor of class 'C'"
//@ diag: 22:18 note "expanded from macro 'ONE'"
//@ diag: 46:18 note "in instantiation of member function 'S<long>::f' requested here"
//@ diag: 25:3 note "implicitly declared private here"
//@ diag: 57:19 error "calling a private constructor of class 'D'"
//@ diag: 59:26 note "in instantiation of template class 'E<long>' requested here"
//@ diag: 50:3 note "implicitly declared private here"
template <class Z> struct R;
template <class Z> struct S;
template <class Z> struct E;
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

// An explicit-specifier belongs to the class, not to the constructor.
class D {
  D(int) {}
  friend struct E<int>;

public:
  D();
};
template <class Z> struct E {
  explicit(sizeof(D(1)) > 0) E(int);
};
int z = sizeof(E<int>) + sizeof(E<long>);
