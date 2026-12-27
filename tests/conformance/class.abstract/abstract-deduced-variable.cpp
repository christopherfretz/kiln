// [class.abstract]/3, [dcl.spec.auto.general]: a variable whose deduced type
// is an abstract class is rejected as one whose type is written, a range-based
// for statement's and a structured binding's included. References and pointers
// deduce no such object. kiln made the object (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 32:6 error "variable type 'A' is an abstract class"
//@ diag: 24:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 33:12 error "variable type 'const A' is an abstract class"
//@ diag: 35:8 error "variable type 'A' is an abstract class"
//@ diag: 36:15 error "variable type 'A' is an abstract class"
//@ diag: 37:8 error "variable type 'A' is an abstract class"
//@ diag: 38:13 error "variable type 'A' is an abstract class"
//@ diag: 29:6 note "selected 'begin' function with iterator type 'A *'"
//@ diag: 40:12 error "variable type 'A' is an abstract class"
//@ diag: 43:48 error "variable type 'A' is an abstract class"
//@ diag: 44:15 note "in instantiation of function template specialization 'dependent<A>' requested here"
//@ diag: 46:22 error "variable type 'A' is an abstract class"
struct A {
  int m;
  A();
  A(const A &);
  virtual void f() = 0;
};
A &lvalue();
A prvalue();
struct Range {
  A *begin();
  A *end();
};
auto namespace_scope = lvalue();
const auto constant = prvalue();
void u() {
  auto local = lvalue();
  static auto local_static = lvalue();
  auto [binding] = lvalue();
  for (auto element : Range()) {
  }
  if (auto init = lvalue(); true) {
  }
}
template <class T> void dependent(T &t) { auto copy = t; }
template void dependent(A &);
struct S {
  static inline auto member = lvalue();
};
auto &reference = lvalue();
auto *address = &lvalue();
void ok() {
  auto &[binding] = lvalue();
  for (auto &element : Range()) {
  }
}
