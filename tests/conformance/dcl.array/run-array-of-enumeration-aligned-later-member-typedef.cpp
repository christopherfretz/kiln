// [dcl.array]/1: a member typedef that names an array of an opaque enumeration with a
// dependent bound is valid in a class template instantiated after a definition that
// raises the enumeration's alignment above its size: as the type of a local variable,
// under `sizeof`, and unused. It was rejected ("size of array element ...", WP-6345).
//@ std: c++20
//@ expect: run
//@ stdout: local 3
//@ stdout: sizeof 5
//@ stdout: unused 4
extern "C" int printf(const char *, ...);
enum E : char;
template <int N> struct S { typedef E A[N]; int x; };
template <int N> int local() { typename S<N>::A a; return sizeof(a); }
template <int N> int size() { return sizeof(typename S<N>::A); }
enum __attribute__((aligned(8))) E : char { X };
int main() {
  printf("local %d\n", local<3>());
  printf("sizeof %d\n", size<5>());
  printf("unused %d\n", (int)sizeof(S<7>));
}
