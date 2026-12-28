// [temp.dep.expr], [stmt.dcl]: the dependent initializer has not selected
// a constructor. Suppress the unused-variable warning for the class with
// a non-trivial constructor, but keep it for the scalar alongside it.
//@ std: c++23
//@ args: -Wunused-variable
//@ strict-diags
//@ diag: 15:9 warning "unused variable 'u'"
//@ diag: 22:9 warning "unused variable 'u'"
struct S { constexpr S(int) {} };
struct B { int m = 7; };
template<class T> struct D {};
template<class T> struct X : B, D<T> {
  void f() {
    S s(m);
    int u = m;
  }
};
void g(int m) {
  X<int>{}.f();
  [m](this auto const&) {
    S s(m);
    int u = m;
  }();
}
