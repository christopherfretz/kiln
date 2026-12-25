// The first name `N` of `a->N::Q::m()` is found at the definition and has no `Q`. An
// instantiation can find another `N` only if the class of the array's elements can
// change; `K` cannot, so this is an error at the definition. The same with an array of
// `C` is left to the instantiation: p3-member-qualifier-array-object-dependent-base.cpp
// (WP-5792).
//@ expect: compile-fail
//@ diag: 12 error "no member named 'Q' in namespace 'N'"
struct B1 { int m(); };
namespace N { using B = B1; }
struct K : B1 {};
template <class T> struct C : T {
  int f() { K a[1]; return a->N::Q::m(); }
};
