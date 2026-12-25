// [basic.lval], [class.abstract]/3: a call that returns an abstract class is
// ill-formed, and so is a braced cast or an init-capture made from it. kiln
// and g++ reject these; clang 22 and 19 accept them from C++17 on, where the
// call's result is the object itself, as they accept the call (WP-6046,
// abstract-call-result.cpp). In C++14 clang rejects them too (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): clang accepts all three
//@ strict-diags
//@ diag: 20:9 error "allocating an object of abstract class type 'A'"
//@ diag: 16:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 21:10 error "allocating an object of abstract class type 'A'"
//@ diag: 22:10 error "allocating an object of abstract class type 'A'"
struct A {
  A(const A &);
  virtual void f() = 0;
};
A prvalue();
void u() {
  (void)A{prvalue()};
  (void)[x = prvalue()] {};
  (void)[x{prvalue()}] {};
}
