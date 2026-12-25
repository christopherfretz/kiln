// [class.abstract]/3, [stmt.return]/2: the returned object of a function or
// lambda with a deduced return type may not be of an abstract class. The error
// is at the operand. A deduced reference is fine. kiln made the object
// (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 19:25 error "allocating an object of abstract class type 'A'"
//@ diag: 16:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 20:50 error "allocating an object of abstract class type 'A'"
//@ diag: 21:16 note "in instantiation of function template specialization 'dependent<A>' requested here"
//@ diag: 22:27 error "allocating an object of abstract class type 'A'"
struct A {
  A();
  A(const A &);
  virtual void f() = 0;
};
A &lvalue();
auto deduced() { return lvalue(); }
template <class T> auto dependent(T &t) { return t; }
void u(A &a) { dependent(a); }
auto lambda = [] { return lvalue(); };
auto &reference() { return lvalue(); }
decltype(auto) decltype_auto() { return lvalue(); }
auto never_called() -> A;
