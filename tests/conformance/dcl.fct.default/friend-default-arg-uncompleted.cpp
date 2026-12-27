// No specialization of the class templates is ever completed, so their
// friends declare nothing in the namespace, and a default argument that
// every instantiation would add needs no diagnostic. clang compares a friend whose type
// is not dependent with the earlier declaration in the template
// (docs/status/deviations.md); g++ reports nothing.
//@ skip(clang): checks the friend in the template definition
int f(int, int);
template <class T> struct K { friend int f(int, int = 1) { return 1; } };
int g(int, int);
template <class T> struct L { friend int g(T, int = 1) { return 1; } };
template <class U> int h(U, int);
template <class T> struct M { template <class U> friend int h(U, int = 1) { return 1; } };
