// [class.abstract]/3, [expr.cond]/7: an lvalue operand that the conditional
// operator copies into its prvalue result makes an object of an abstract
// class. Two lvalues of the class, or an lvalue and a throw-expression, give
// an lvalue: no copy. kiln made the copy (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 26:14 error "allocating an object of abstract class type 'A'"
//@ diag: 19:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 27:26 error "allocating an object of abstract class type 'A'"
//@ diag: 28:14 error "allocating an object of abstract class type 'const A'"
//@ diag: 29:14 error "allocating an object of abstract class type 'const A'"
//@ diag: 30:20 error "allocating an object of abstract class type 'A'"
//@ diag: 35:62 error "allocating an object of abstract class type 'A'"
//@ diag: 36:15 note "in instantiation of function template specialization 'dependent<A>' requested here"
struct A {
  A();
  A(const A &);
  virtual void f() = 0;
};
struct D : A {
  void f();
};
A prvalue();
void u(bool b, A &a, const A &c, D &d) {
  (void)(b ? a : prvalue());
  (void)(b ? prvalue() : a);
  (void)(b ? c : prvalue());
  (void)(b ? static_cast<A &&>(a) : c);
  (void)sizeof(b ? a : prvalue());
  (void)(b ? a : c);
  (void)(b ? a : d);
  (void)(b ? a : throw 1);
}
template <class T> void dependent(bool b, T &t) { (void)(b ? t : prvalue()); }
template void dependent(bool, A &);
template <class T> void dependent_ok(bool b, T &t, const T &c) {
  (void)(b ? t : c);
  (void)(b ? t : throw 1);
  (void)sizeof(b ? c : c);
}
template void dependent_ok(bool, A &, const A &);
