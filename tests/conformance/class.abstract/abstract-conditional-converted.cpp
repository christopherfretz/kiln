// [class.abstract]/3, [expr.cond]/4: an operand of the conditional operator
// that is converted to the abstract class of the other one makes an object of
// it. Two calls that return the class need no conversion, and two lvalues,
// one of a derived class, give an lvalue. kiln checked only a copied lvalue
// (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 32:14 error "allocating an object of abstract class type 'A'"
//@ diag: 22:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 33:26 error "allocating an object of abstract class type 'A'"
//@ diag: 34:26 error "allocating an object of abstract class type 'A'"
//@ diag: 35:32 error "allocating an object of abstract class type 'const A'"
//@ diag: 36:19 error "allocating an object of abstract class type 'A'"
//@ diag: 41:83 error "allocating an object of abstract class type 'A'"
//@ diag: 42:15 note "in instantiation of function template specialization 'dependent<A, D>' requested here"
struct A {
  A();
  A(int);
  A(const A &);
  int i;
  virtual void f() = 0;
};
struct D : A {
  void f();
};
A prvalue();
const A const_prvalue();
D derived_prvalue();
void reference(const A &);
void u(bool b, A &a, D &d) {
  (void)(b ? 1 : prvalue());
  (void)(b ? prvalue() : d);
  (void)(b ? prvalue() : derived_prvalue());
  (void)(b ? const_prvalue() : a);
  (void)(b ? (b ? 1 : prvalue()) : prvalue());
  (void)(b ? static_cast<A &>(d) : a);
  (void)(b ? d : derived_prvalue());
  (void)(b ? &a : &d);
}
template <class T, class U> void dependent(bool b, U &u) { (void)(b ? prvalue() : u); }
template void dependent<A>(bool, D &);
