// A friend of a class template that repeats a default argument of the
// earlier declaration redefines it ([dcl.fct.default]/4).
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 24:54 error "redefinition of default argument"
//@ diag: 25:8 note "in instantiation of template class 'A<int>' requested here"
//@ diag: 23:19 note "previous definition is here"
//@ diag: 27:64 error "redefinition of default argument"
//@ diag: 28:8 note "in instantiation of template class 'B<int>' requested here"
//@ diag: 26:25 note "previous definition is here"
//@ diag: 30:73 error "redefinition of default argument"
//@ diag: 31:8 note "in instantiation of template class 'C<int>' requested here"
//@ diag: 29:36 note "previous definition is here"
//@ diag: 30:73 error "redefinition of default argument"
//@ diag: 32:9 note "in instantiation of template class 'C<long>' requested here"
//@ diag: 29:36 note "previous definition is here"
//@ diag: 34:76 error "redefinition of default argument"
//@ diag: 35:8 note "in instantiation of template class 'D<int>' requested here"
//@ diag: 33:39 note "previous definition is here"
//@ diag: 34:61 error "redefinition of 'defined'"
//@ diag: 33:24 note "previous definition is here"
int same(int, int = 1);
template <class T> struct A { friend int same(T, int = 1) { return 1; } };
A<int> a;
int other(int, int, int = 5);
template <class T> struct B { friend int other(T, int = 1, int = 2) { return 1; } };
B<int> b;
template <class U> int form(U, int = 1);
template <class T> struct C { template <class U> friend int form(U, int = 1) { return 1; } };
C<int> c;
C<long> cl;
template <class U> int defined(U, int = 1) { return 2; }
template <class T> struct D { template <class U> friend int defined(U, int = 1) { return 1; } };
D<int> d;
