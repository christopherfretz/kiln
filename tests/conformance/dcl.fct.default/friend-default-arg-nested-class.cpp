// [dcl.fct.default]/4: the friend function of a class template nested in
// a class that is still open. Its body is parsed only when the outer class
// ends, yet it is a definition when the nested class is completed earlier.
//@ skip(clang): accepts a friend function that redeclares once instantiated
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:44 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 13:10 note "in instantiation of template class 'O::K<int>' requested here"
//@ diag: 10:5 note "previous declaration is here"
int probe(int, int);
struct O {
  template <class T> struct K { friend int probe(T, int = 1) { return 1; } };
  K<int> k;
};
