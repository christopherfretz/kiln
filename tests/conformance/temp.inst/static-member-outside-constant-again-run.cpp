//@ expect: run
//@ std: c++20
//@ stdout: 2 3
// WP-6004: var-template-constant-again-run.cpp for a constant static data member
// defined outside its class: `C<int>::c`, which starts at the end of the unit,
// reads it.
extern "C" int printf(const char *, ...);
int e(int i) { return i; }
template <class T> struct A { static int a; };
template <class T> int A<T>::a = e(1);
template <class T> struct B { static const int b; };
template <class T> const int B<T>::b = A<T>::a + 1;
template <class T> struct C { static int c; };
template <class T> int C<T>::c = B<T>::b + 1;
int p() { return B<int>::b; }
int q() { return C<int>::c; }
int main() { printf("%d %d\n", p(), q()); }
