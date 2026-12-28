// [dcl.fct.default]/4: "If a friend declaration D specifies a default
// argument expression, that declaration shall be a definition and there
// shall be no other declaration of the function or function template which
// is reachable from D or from which D is reachable".
// A friend function template of a class template redeclares an earlier
// function template only once the class is instantiated, so the error comes
// with each class that is completed, at the friend's parameter.
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 50:75 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 51:8 note "in instantiation of template class 'A<int>' requested here"
//@ diag: 49:24 note "previous template declaration is here"
//@ diag: 50:75 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 52:9 note "in instantiation of template class 'A<long>' requested here"
//@ diag: 49:24 note "previous template declaration is here"
//@ diag: 50:61 error "redefinition of 'before'"
//@ diag: 50:61 note "previous definition is here"
//@ diag: 53:76 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 55:8 note "in instantiation of template class 'B<int>' requested here"
//@ diag: 54:24 note "previous template declaration is here"
//@ diag: 58:24 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 56:61 note "previous declaration is here"
//@ diag: 61:61 error "friend declaration specifying a default argument must be a definition"
//@ diag: 61:78 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 62:8 note "in instantiation of template class 'D<int>' requested here"
//@ diag: 60:24 note "previous template declaration is here"
//@ diag: 65:72 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 66:8 note "in instantiation of template class 'E<int>' requested here"
//@ diag: 64:24 note "previous template declaration is here"
//@ diag: 65:81 error "redefinition of default argument"
//@ diag: 64:40 note "previous definition is here"
//@ diag: 73:50 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 76:11 note "in instantiation of template class 'n::F<int>' requested here"
//@ diag: 70:24 note "previous template declaration is here"
//@ diag: 79:103 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 80:8 note "in instantiation of template class 'G<int>' requested here"
//@ diag: 78:36 note "previous template declaration is here"
//@ diag: 79:103 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 81:20 note "in instantiation of template class 'G<int, char, char>' requested here"
//@ diag: 78:36 note "previous template declaration is here"
//@ diag: 79:85 error "redefinition of 'pack'"
//@ diag: 79:85 note "previous definition is here"
//@ diag: 84:75 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 85:8 note "in instantiation of template class 'H<int>' requested here"
//@ diag: 83:24 note "previous template declaration is here"
//@ diag: 86:20 error "no matching function for call to 'called'"
//@ diag: 83:24 note "candidate function template not viable: requires 2 arguments, but 1 was provided"
template <class U> int before(U, int);
template <class T> struct A { template <class U> friend int before(U, int = 1) { return 1; } };
A<int> a1;
A<long> a2;
template <class T> struct B { template <class U> friend int between(U, int = 1) { return 1; } };
template <class U> int between(U, int);
B<int> b1;
template <class T> struct C { template <class U> friend int after(U, int = 1) { return 1; } };
C<int> c1;
template <class U> int after(U, int);
// Not a definition either: that is reported where it is written.
template <class U> int undefined(U, int);
template <class T> struct D { template <class U> friend int undefined(U, int = 1); };
D<int> d1;
// The parameter that has a default already, and the one that has none.
template <class U> int two(U, int, int = 5);
template <class T> struct E { template <class U> friend int two(U, int = 1, int = 2) { return 1; } };
E<int> e1;
// The friend of a class in an inline namespace's enclosing namespace.
namespace n {
inline namespace v { template <class U> int inner(U, int); }
template <class U> int inner_too(U, int);
template <class T> struct F {
  template <class U> friend int inner(U, int = 1) { return 1; }
  template <class U> friend int inner_too(U, int = 1) { return 1; }
};
}
n::F<int> f1;
template <class T, class... W> struct G;
template <class U, class... V> int pack(U, V..., int);
template <class T, class... W> struct G { template <class U, class... V> friend int pack(U, V..., int = 1) { return 1; } };
G<int> g0;
G<int, char, char> g2;
// The rejected default is not used.
template <class U> int called(U, int);
template <class T> struct H { template <class U> friend int called(U, int = 1) { return 1; } };
H<int> h1;
int use() { return called(1) + called(2, 3); }
