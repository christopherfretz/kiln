// [dcl.fct.default]/4: the friends that other specializations of the class
// template made from the same pattern are not the earlier declaration,
// however many there are: each error's note names the declaration at
// namespace scope.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 21:74 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 22:8 note "in instantiation of template class 'A<int>' requested here"
//@ diag: 20:24 note "previous template declaration is here"
//@ diag: 21:74 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 23:9 note "in instantiation of template class 'A<long>' requested here"
//@ diag: 20:24 note "previous template declaration is here"
//@ diag: 21:61 error "redefinition of 'probe'"
//@ diag: 21:61 note "previous definition is here"
//@ diag: 21:74 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 24:9 note "in instantiation of template class 'A<char>' requested here"
//@ diag: 20:24 note "previous template declaration is here"
//@ diag: 21:61 error "redefinition of 'probe'"
//@ diag: 21:61 note "previous definition is here"
template <class U> int probe(U, int);
template <class T> struct A { template <class U> friend int probe(U, int = 1) { return 1; } };
A<int> a;
A<long> b;
A<char> c;
