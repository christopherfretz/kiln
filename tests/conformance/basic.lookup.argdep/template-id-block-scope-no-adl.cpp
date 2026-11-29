//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang's P0846 lookup clears block-scope function declarations and still runs ADL
//@ diag: 19:10 error "use of undeclared identifier 'f'"
//@ diag: 23:10 error "use of undeclared identifier 'g'"
// [basic.lookup.argdep]/3.2, [temp.names]/3 (spec/sema-overload.md §2.2,
// WP-3785): a block-scope function declaration that is not a
// using-declaration suppresses argument-dependent lookup, including for an
// unqualified template-id callee (`f<int>(t)`): no template can be found
// (neither in non-dependent nor in dependent calls).
namespace n {
struct A {};
template <class T> int f(A) { return 1; }
template <class T> int g(A) { return 2; }
} // namespace n
int nondep(n::A a) {
  int f(int);
  return f<int>(a);
}
template <class T> int dep(T t) {
  int g(int);
  return g<int>(t);
}
int use() { return dep(n::A{}); }
