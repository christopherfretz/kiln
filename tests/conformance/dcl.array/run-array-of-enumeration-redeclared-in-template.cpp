// [dcl.array]/1: an array of an opaque enumeration in a template, valid where it is
// written, stays valid when a later opaque redeclaration, before the definition, raises
// the enumeration's alignment above its size (WP-6345). With the attribute on the
// definition itself it is an error, a known deviation (WP-6641;
// dcl.array/array-of-enumeration-aligned-later-in-template-errors.cpp).
//@ std: c++20
//@ expect: run
//@ stdout: variable 3 1
//@ stdout: dependent 3 4
//@ stdout: local 3 3
//@ stdout: new 3 4 6
//@ stdout: typedef 1 3
//@ stdout: arrays of arrays 6 6
//@ stdout: deduced 2
extern "C" int printf(const char *, ...);
void *operator new[](decltype(sizeof(0)) n, unsigned long &size) { size = n; return nullptr; }
unsigned long bytes;
enum E : char;
typedef E Pair[2];
template <class T> int variable(int n) { return sizeof(E[n]); }
template <class T> int variable_align(int n) { return alignof(E[n]); }
template <int N> int dependent() { return sizeof(E[N]); }
template <class T> using Alias = E[sizeof(T)];
template <int N> int local() { E a[N]; return sizeof(a); }
template <class T> int variable_local(int n) { E a[n]; return sizeof(a); }
template <int N> int new_value() { new (bytes) E[N]; return bytes; }
template <class T> int new_type() { new (bytes) E[sizeof(T)]; return bytes; }
template <class T> int new_rows(int n) { new (bytes) E[n][2]; return bytes; }
template <int N> struct Unused { typedef E A[N]; };
template <int N> struct Static { static E a[N]; };
template <int N> int nested() { return sizeof(E[N][2]); }
template <class T> int nested_variable(int n) { return sizeof(E[n][2]); }
template <int N> int deduced(E (*)[N]) { return N; }
enum __attribute__((aligned(8))) E : char;
enum E : char { X };
int main() {
  printf("variable %d %d\n", variable<int>(3), variable_align<int>(3));
  printf("dependent %d %d\n", dependent<3>(), (int)sizeof(Alias<int>));
  printf("local %d %d\n", local<3>(), variable_local<int>(3));
  printf("new %d %d %d\n", new_value<3>(), new_type<int>(), new_rows<int>(3));
  printf("typedef %d %d\n", (int)sizeof(Unused<3>), (int)sizeof(Static<3>::a));
  printf("arrays of arrays %d %d\n", nested<3>(), nested_variable<int>(3));
  printf("deduced %d\n", deduced((Pair *)nullptr));
}
