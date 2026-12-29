// [temp.dep.expr], [dcl.init.ref]: deferral must preserve the unused
// reference warning in an instantiated member function.
//@ std: c++17
//@ args: -Wunused-variable
//@ strict-diags
//@ diag: 11:23 warning "unused variable 'r'"
template<class T> struct D {};
struct S { S(int); };
struct B { int m; };
template<class T> struct X : B, D<T> {
  void f() { const S &r(m); }
};
void g(X<int> x) { x.f(); }
