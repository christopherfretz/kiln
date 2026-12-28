// [class.abstract]/3, [expr.call]/11: an lvalue passed through an ellipsis is
// copied, so it may not be of an abstract class. That is the only error: kiln
// also said that the class is not trivial, as it did for a class with a
// deleted copy constructor (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 22:12 error "allocating an object of abstract class type 'A'"
//@ diag: 14:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 23:12 error "call to deleted constructor of 'NoCopy'"
//@ diag: 18:3 note "'NoCopy' has been explicitly marked deleted here"
struct A {
  A(const A &);
  virtual void f() = 0;
};
struct NoCopy {
  NoCopy();
  NoCopy(const NoCopy &) = delete;
};
void variadic(...);
void u(A &a, NoCopy &n) {
  variadic(a);
  variadic(n);
  variadic(&a);
}
