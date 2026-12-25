// [class.abstract]/3: the value of a GNU statement expression is an object of
// its own, copied from an lvalue that ends it, so that may not be of an
// abstract class. A discarded statement and a pointer are fine. kiln made the
// copy (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ args: -w
//@ diag: 19:12 error "allocating an object of abstract class type 'A'"
//@ diag: 16:16 note "unimplemented pure virtual method 'f' in 'A'"
//@ diag: 20:15 error "allocating an object of abstract class type 'A'"
//@ diag: 24:58 error "allocating an object of abstract class type 'A'"
//@ diag: 25:15 note "in instantiation of function template specialization 'dependent<A>' requested here"
struct A {
  A(const A &);
  virtual void f() = 0;
};
void u(A &a) {
  (void)({ a; });
  (void)({ 1; a; });
  ({ a; 1; });
  ({ &a; });
}
template <class T> void dependent(const T &t) { (void)({ t; }); }
template void dependent(const A &);
