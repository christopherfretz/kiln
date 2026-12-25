// [class.abstract]/3, [class.copy]/31 of C++14: before C++17 a call's result
// is copied into a parameter, a returned object, the result of a conditional
// operator, a cast and the value of a statement expression, even where the
// copy may be elided, so the object of the abstract class is an error. From
// C++17 on only the cast is one (abstract-call-result.cpp) (WP-5869).
//@ std: c++14
//@ expect: compile-fail
//@ args: -w
//@ strict-diags
//@ diag: 26:9 error "allocating an object of abstract class type 'A'"
//@ diag: 22:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 27:7 error "allocating an object of abstract class type 'A'"
//@ diag: 28:11 error "allocating an object of abstract class type 'A'"
//@ diag: 29:14 error "allocating an object of abstract class type 'A'"
//@ diag: 30:9 error "allocating an object of abstract class type 'A'"
//@ diag: 31:23 error "allocating an object of abstract class type 'A'"
//@ diag: 32:12 error "allocating an object of abstract class type 'A'"
//@ diag: 34:32 error "allocating an object of abstract class type 'A'"
struct A {
  A();
  A(const A &);
  virtual void f() = 0;
};
A prvalue(); void val(A); void ref(const A &); template <class T> void deduced(T);
void u(bool b) {
    val(prvalue());
  val({prvalue()});
  deduced(prvalue());
  (void)(b ? prvalue() : prvalue());
  (void)A(prvalue());
  [&]() -> A { return prvalue(); }();
  (void)({ prvalue(); });
}
auto deduced_return() { return prvalue(); }
void ok() {
  prvalue();
  ref(prvalue());
}
