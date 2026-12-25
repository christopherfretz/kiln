//@ expect: run
//@ std: c++20
//@ stdout: s1 s2 s3 s4 main
// WP-6004: a constant static data member whose type is deduced from an
// initializer that depends on the class's argument, used only by an address in
// a declaration: it is started, once, as with clang 19/22 and g++ 16.1.
extern "C" int printf(const char *, ...);
int e(int i) { return printf("s%d ", i), i; }
template <class T, int I> struct S { static inline const auto v = T(e(I)); };
template <const int *> struct X { enum { value = 1 }; };
extern X<&S<int, 1>::v> variable;
struct Derived : X<&S<int, 2>::v> {};
enum Enumeration { enumerator = X<&S<int, 3>::v>::value };
struct Member { void function(X<&S<int, 4>::v>); };
int main() { printf("main\n"); }
