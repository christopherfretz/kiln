// A friend whose default argument is reported where it is written
// ([dcl.fct.default]/4) is not reported again when its class is
// instantiated.
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 11:45 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 10:16 note "previous declaration is here"
//@ diag: 14:42 error "friend declaration specifying a default argument must be a definition"
struct A { int m(int); };
template <class T> struct K { friend int A::m(int = 3); };
K<int> k;
int undefined(int, int);
template <class T> struct L { friend int undefined(T, int = 1); };
L<int> l;
