// [temp.dep.type]/5.4 leaves a name that is found nowhere to the instantiation only for
// an object of the current instantiation (or of a dependent type). `K` is an ordinary
// class, so the missing `A` of `a->A::m()` is an error at the definition, although the
// enclosing class has a dependent base. The same with an array of `C`:
// p3-member-qualifier-array-object-dependent-base.cpp (WP-5792).
//@ expect: compile-fail
//@ diag: 10 error "use of undeclared identifier 'A'"
struct K { int m(); };
template <class T> struct C : T {
  int f() { K a[1]; return a->A::m(); }
};
