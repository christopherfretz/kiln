// [dcl.fct.default]/4: "If a friend declaration D specifies a default
// argument expression, that declaration shall be a definition and there
// shall be no other declaration of the function or function template which
// is reachable from D or from which D is reachable".
// A friend function of a class template is checked when the class is
// instantiated: only then is it known whether it redeclares. clang checks
// the template form only (friend-template-default-arg-instantiated.cpp) and
// accepts these; g++ rejects them (docs/status/deviations.md).
//@ skip(clang): accepts a friend function that redeclares once instantiated
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 41:42 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 42:8 note "in instantiation of template class 'A<int>' requested here"
//@ diag: 40:5 note "previous declaration is here"
//@ diag: 44:42 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 45:8 note "in instantiation of template class 'B<int>' requested here"
//@ diag: 43:5 note "previous declaration is here"
//@ diag: 46:42 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 48:8 note "in instantiation of template class 'C<int>' requested here"
//@ diag: 47:5 note "previous declaration is here"
//@ diag: 51:42 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 53:8 note "in instantiation of template class 'D<int>' requested here"
//@ diag: 50:5 note "previous declaration is here"
//@ diag: 56:42 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 57:8 note "in instantiation of template class 'E<int>' requested here"
//@ diag: 55:5 note "previous declaration is here"
//@ diag: 58:45 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 61:15 note "in instantiation of template class 'F<char, char>' requested here"
//@ diag: 59:5 note "previous declaration is here"
//@ diag: 64:42 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 65:8 note "in instantiation of template class 'G<int>' requested here"
//@ diag: 63:5 note "previous declaration is here"
//@ diag: 67:70 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 68:8 note "in instantiation of template class 'H<int>' requested here"
//@ diag: 67:42 note "previous declaration is here"
//@ diag: 72:42 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 73:8 note "in instantiation of template class 'I<int>' requested here"
//@ diag: 71:5 note "previous declaration is here"
int nondependent(int, int);
template <class T> struct A { friend int nondependent(int, int = 1) { return 1; } };
A<int> a;
int before(int, int);
template <class T> struct B { friend int before(T, int = 1) { return 1; } };
B<int> b;
template <class T> struct C { friend int between(T, int = 1) { return 1; } };
int between(int, int);
C<int> c;
// Only the specialization that redeclares.
int one(int, int);
template <class T> struct D { friend int one(T, int = 1) { return 1; } };
D<long> d1;
D<int> d2;
// A dependent default argument, one of two parameters.
int dependent(int, int, int);
template <class T> struct E { friend int dependent(T, int, int = T()) { return 1; } };
E<int> e;
template <class... W> struct F { friend int pack(int, W..., int = 1) { return 1; } };
int pack(int, char, char, int);
F<char> f1;
F<char, char> f2;
template <class T> struct G;
int own(G<int>, int);
template <class T> struct G { friend int own(G, int = 1) { return 1; } };
G<int> g;
G<long> gl;
template <class T> struct H { friend int friends(T, int); friend int friends(T, int = 1) { return 1; } };
H<int> h;
// The rejected default is not one of the function's: a later declaration
// may add its own.
int later(int, int);
template <class T> struct I { friend int later(T, int = 1) { return 1; } };
I<int> i;
int later(int, int = 2);
int use() { return later(1); }
