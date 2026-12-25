// [temp.param]/4, [temp.res.general]/5: a dependent type without its
// `typename` as an argument of a type-constraint is an error where it is
// written, and the parameter is unconstrained then: a call is no second
// error. clang 22 agrees (WP-6030).
//@ expect: compile-fail
//@ skip(clang): clang 19 also reports the call
//@ std: c++20
//@ strict-diags
//@ diag: 13:23 error "template argument for template type parameter must be a type; did you forget 'typename'?"
//@ diag: 11:26 note "template parameter is declared here"
template <class T, class U> concept Ty = sizeof(U) >= 1;
template <class U> struct Member { typedef int D; };
template <class U, Ty<Member<U>::D> T> int without_typename(T);
int use = without_typename<int>(0);
