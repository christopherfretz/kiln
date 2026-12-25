// The qualifier of a member class template is parsed ahead of the name: an
// error in it is reported once, and none for what follows the name.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:14 error "use of undeclared identifier 'nope'"
//@ diag: 17:14 error "use of undeclared identifier 'nope'"
//@ diag: 18:11 error "use of undeclared identifier 'nope'"
//@ diag: 19:9 error "use of undeclared identifier 'nope'"
//@ diag: 20:9 error "too many template arguments for class template 'M'"
//@ diag: 14:27 note "template is declared here"
//@ diag: 22:47 error "use of undeclared identifier 'nope'"
struct Z {};
template <class O> struct M { template <class T> struct G { T t; G(T); }; };
template <class Q> void f(Z x) {
  auto a = M<nope>::G(x);
  auto b = M<nope>::G{x};
  (void)M<nope>::G{x};
  if (M<nope>::G{x}) {}
  (void)M<Q, Q>::G(x);
}
template <class Q> void g() requires decltype(nope)::value { int x = 0; (void)x; }
