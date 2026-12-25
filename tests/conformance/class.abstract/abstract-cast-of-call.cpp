// [class.abstract]/3, [expr.static.cast]/4: a cast to an abstract class makes
// an object of it, also when its operand is a call that returns the class. A
// cast to a reference to it makes none. kiln returned the operand unchanged
// (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 27:9 error "allocating an object of abstract class type 'A'"
//@ diag: 21:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 28:9 error "allocating an object of abstract class type 'A'"
//@ diag: 29:9 error "allocating an object of abstract class type 'A'"
//@ diag: 30:9 error "allocating an object of abstract class type 'const A'"
//@ diag: 31:16 error "allocating an object of abstract class type 'A'"
//@ diag: 32:18 error "allocating an object of abstract class type 'A'"
//@ diag: 38:54 error "allocating an object of abstract class type 'A'"
//@ diag: 39:15 note "in instantiation of function template specialization 'dependent<A>' requested here"
struct A {
  A(int = 0);
  A(const A &);
  A &operator=(const A &);
  virtual void f() = 0;
};
A prvalue();
const A const_prvalue();
void reference(const A &);
void u(A &a) {
  (void)static_cast<A>(prvalue());
  (void)A(prvalue());
  (void)(A)prvalue();
  (void)static_cast<const A>(const_prvalue());
  (void)sizeof(A(prvalue()));
  (void)noexcept(A(prvalue()));
  static_cast<void>(prvalue());
  reference(static_cast<const A &>(prvalue()));
  reference(static_cast<A &&>(prvalue()));
  reference(static_cast<A &>(a));
}
template <class T> void dependent(const T &) { (void)T(prvalue()); }
template void dependent(const A &);
