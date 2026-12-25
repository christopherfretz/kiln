// [class.abstract]/3, [expr.type.conv]/1: `auto(x)` makes an object of the
// decayed type of x, so x may not be of an abstract class (WP-5869).
//@ std: c++23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 18:9 error "allocating an object of abstract class type 'A'"
//@ diag: 14:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 19:9 error "allocating an object of abstract class type 'A'"
//@ diag: 20:9 error "allocating an object of abstract class type 'A'"
struct A {
  A();
  A(const A &);
  void g();
  virtual void f() = 0;
};
A prvalue();
void u(A &a, A *p) {
  (void)auto(prvalue());
  (void)auto(a);
  (void)auto{a};
  (void)auto(p);
  (void)auto(&a);
}
