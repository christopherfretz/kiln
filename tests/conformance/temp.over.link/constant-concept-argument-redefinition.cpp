// [temp.over.link]/6, [basic.def.odr]/1: two templates whose constraints
// give a concept the same constant are one template, so a second definition
// is an error, and a definition outside the class with another constant is
// no redeclaration of the class's head. Another constant is another
// template (`other`). clang 19 and 22 and GCC 13 and 16 agree (WP-6030).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 24:41 error "redefinition of 'head'"
//@ diag: 23:41 note "previous definition is here"
//@ diag: 27:45 error "redefinition of 'equal'"
//@ diag: 26:41 note "previous definition is here"
//@ diag: 30:23 error "redefinition of 'parameter'"
//@ diag: 29:23 note "previous definition is here"
//@ diag: 33:5 error "redefinition of 'abbreviated'"
//@ diag: 32:5 note "previous definition is here"
//@ diag: 36:29 error "requires clause differs in template redeclaration"
//@ diag: 35:29 note "previous template declaration is here"
//@ diag: 42:11 error "type constraint differs in template redeclaration"
//@ diag: 41:11 note "previous template declaration is here"
template <class T, int N> concept C = sizeof(T) >= N;

template <class T> requires C<T, 1> int head(T) { return 1; }
template <class T> requires C<T, 1> int head(T) { return 2; }

template <class T> requires C<T, 3> int equal(T) { return 1; }
template <class T> requires C<T, 2 + 1> int equal(T) { return 2; }

template <C<1> T> int parameter(T) { return 1; }
template <C<1> T> int parameter(T) { return 2; }

int abbreviated(C<1> auto) { return 1; }
int abbreviated(C<1> auto) { return 2; }

template <class T> requires C<T, 1> struct A { void m(); };
template <class T> requires C<T, 2> void A<T>::m() {}

template <class T> requires C<T, 1> int other(T) { return 1; }
template <class T> requires C<T, 2> int other(T) { return 2; }

template <C<1> auto V> struct Value;
template <C<2> auto V> struct Value {};
