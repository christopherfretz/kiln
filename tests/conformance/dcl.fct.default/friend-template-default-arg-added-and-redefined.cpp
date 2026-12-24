// [dcl.fct.default]/4: a friend that redefines one default argument and adds
// another is invalid, as one that only redefines: the next specialization's
// friend is no "redefinition" of its function. The two errors in one friend
// need an earlier declaration that is an error itself.
//
// kiln repeats "missing default argument on parameter" at the instantiated
// friend, which clang does not; hence `0+`.
//@ expect: compile-ok
//@ verify
// expected-error@+3 {{missing default argument on parameter}}
// expected-note@+2 2 {{previous definition is here}}
// expected-note@+1 2 {{previous template declaration is here}}
template <class U> int probe(U, int = 5, int);
// expected-error@+3 2 {{redefinition of default argument}}
// expected-error@+2 2 {{default arguments cannot be added to a function template that has already been declared}}
// expected-error@+1 0+ {{missing default argument on parameter}}
template <class T> struct A { template <class U> friend int probe(U, int = 1, int = 2) { return 1; } };
A<int> a; // expected-note {{in instantiation of template class 'A<int>' requested here}}
A<long> b; // expected-note {{in instantiation of template class 'A<long>' requested here}}
