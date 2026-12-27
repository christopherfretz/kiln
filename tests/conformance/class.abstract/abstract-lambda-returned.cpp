// [class.abstract]/3, [stmt.return]/2: a lambda's written return type may name
// an abstract class, but a return statement may not make the object. The one
// that passes on a call's result makes none (WP-6046). kiln checked only a
// copied lvalue (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 25:23 error "allocating an object of abstract class type 'A'"
//@ diag: 18:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 26:23 error "allocating an object of abstract class type 'A'"
//@ diag: 27:23 error "allocating an object of abstract class type 'A'"
//@ diag: 28:23 error "allocating an object of abstract class type 'A'"
//@ diag: 29:23 error "allocating an object of abstract class type 'A'"
//@ diag: 30:23 error "allocating an object of abstract class type 'A'"
struct A {
  A(int = 0);
  A(const A &);
  virtual void f() = 0;
};
struct D : A {
  void f();
};
A prvalue();
void u(A &a, D &d) {
  [&]() -> A { return 1; }();
  [&]() -> A { return {1}; }();
  [&]() -> A { return {}; }();
  [&]() -> A { return A(prvalue()); }();
  [&]() -> A { return a; }();
  [&]() -> A { return d; }();
  [&]() -> A & { return d; }();
  [&]() -> D { return d; }();
  [&]() -> A { throw 1; }();
}
