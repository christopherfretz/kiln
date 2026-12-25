// [class.abstract]/3: a lambda's parameter of an abstract class whose default
// argument would make an object of the class is one error, at the argument:
// the parameter is invalid by then, and is not reported again (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:19 error "allocating an object of abstract class type 'A'"
//@ diag: 12:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 15:15 error "allocating an object of abstract class type 'A'"
struct A {
  A(int);
  virtual void f() = 0;
};
auto named = [](A x = 1) {};
auto l = [](A = 1) {};
