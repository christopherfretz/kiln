// [namespace.udecl]/11, WP-3978: a variable named by a using-declaration conflicts with a
// block function from the innermost namespace, which is its target scope.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 16:7 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 19:15 note "in instantiation of function template specialization 'B::f<X>' requested here"
//@ diag: 11:19 note "target of using declaration"
//@ diag: 14:10 note "using declaration"
//@ diag: 17:5 error "no member named 'nope' in 'X'"
namespace A { int v; }
struct X {};
namespace B {
using A::v;
template<class T> void f(T x) {
  int v(T);
  x.nope();
}
template void f<X>(X);
}
