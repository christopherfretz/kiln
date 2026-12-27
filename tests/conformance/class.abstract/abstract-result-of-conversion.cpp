// [class.abstract]/3, [basic.lval]: a call of a conversion function that
// returns an abstract class by value is a prvalue of that class, which no
// expression may create: not for a reference to bind to, a parameter, a cast,
// a constructor's argument, an aggregate's member, the operand of `throw` or
// of `return`, and not in an unevaluated operand either. kiln made the object
// (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 44:7 error "allocating an object of abstract class type 'A'"
//@ diag: 30:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 45:7 error "allocating an object of abstract class type 'A'"
//@ diag: 46:7 error "allocating an object of abstract class type 'A'"
//@ diag: 47:7 error "allocating an object of abstract class type 'A'"
//@ diag: 48:9 error "allocating an object of abstract class type 'A'"
//@ diag: 49:9 error "allocating an object of abstract class type 'A'"
//@ diag: 50:13 error "allocating an object of abstract class type 'A'"
//@ diag: 51:15 error "allocating an object of abstract class type 'A'"
//@ diag: 52:15 error "allocating an object of abstract class type 'A'"
//@ diag: 53:20 error "allocating an object of abstract class type 'A'"
//@ diag: 54:22 error "allocating an object of abstract class type 'A'"
//@ diag: 55:31 error "allocating an object of abstract class type 'A'"
//@ diag: 58:25 error "allocating an object of abstract class type 'A'"
//@ diag: 59:46 error "allocating an object of abstract class type 'A'"
//@ diag: 60:43 error "allocating an object of abstract class type 'A'"
//@ diag: 61:15 note "in instantiation of function template specialization 'dependent<W>' requested here"
struct A {
  A();
  A(const A &);
  virtual void f() = 0;
};
struct W {
  operator A();
};
struct FromRef {
  FromRef(const A &);
};
struct Aggregate {
  const A &r;
};
void ref(const A &);
void val(A);
void u(A &a, W w) {
  a = W();
  ref(W());
  val(W());
  val(w);
  (void)(A)W();
  (void)A(W());
  FromRef q{W()};
  new FromRef(W());
  Aggregate g{W()};
  (void)sizeof(a = W());
  (void)noexcept(ref(W()));
  (void)alignof(decltype((ref(W()), 0)));
  throw W();
}
const A &ret() { return W(); }
template <class T> void nondependent() { ref(W()); }
template <class T> void dependent() { ref(T()); }
template void dependent<W>();
