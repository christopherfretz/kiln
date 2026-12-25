// [class.abstract]/3, [expr.call]/7: a by-value parameter of an abstract class
// that a constructor initializes from the argument (a conversion, a braced
// list, a derived object) is an object of that class, for every kind of call
// and in an unevaluated operand too. kiln made the object when the argument
// was not of the class itself (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 49:5 error "allocating an object of abstract class type 'A'"
//@ diag: 33:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 50:5 error "allocating an object of abstract class type 'A'"
//@ diag: 51:5 error "allocating an object of abstract class type 'A'"
//@ diag: 52:5 error "allocating an object of abstract class type 'A'"
//@ diag: 53:5 error "allocating an object of abstract class type 'A'"
//@ diag: 54:7 error "allocating an object of abstract class type 'A'"
//@ diag: 55:10 error "allocating an object of abstract class type 'A'"
//@ diag: 56:7 error "allocating an object of abstract class type 'A'"
//@ diag: 57:5 error "allocating an object of abstract class type 'A'"
//@ diag: 58:7 error "allocating an object of abstract class type 'A'"
//@ diag: 59:7 error "allocating an object of abstract class type 'A'"
//@ diag: 60:5 error "allocating an object of abstract class type 'A'"
//@ diag: 61:11 error "allocating an object of abstract class type 'A'"
//@ diag: 62:20 error "allocating an object of abstract class type 'A'"
//@ diag: 63:9 error "allocating an object of abstract class type 'A'"
//@ diag: 64:20 error "allocating an object of abstract class type 'A'"
//@ diag: 65:20 error "allocating an object of abstract class type 'A'"
//@ diag: 67:44 error "allocating an object of abstract class type 'A'"
//@ diag: 68:15 note "in instantiation of function template specialization 'dependent<int>' requested here"
struct A {
  A();
  A(int);
  A(const A &);
  virtual void f() = 0;
};
struct D : A {
  D();
  void f();
};
struct Q {
  Q(A);
  void m(A);
  void operator()(A);
  Q &operator=(A);
};
void operator+(Q, A);
void h(A);
template <class T> void explicit_type(T);
void u(Q q, D d, void (*p)(A), void (Q::*pm)(A)) {
  h(1);
  h({});
  h({1});
  h({d});
  h(D());
  Q a(1);
  Q b = {1};
  q.m(1);
  q(1);
  q = 1;
  q + 1;
  p(1);
  (q.*pm)(1);
  explicit_type<A>(1);
  new Q(1);
  (void)sizeof(q = 1);
  (void)noexcept(h({}));
}
template <class T> void dependent(T t) { h(t); }
template void dependent(int);
