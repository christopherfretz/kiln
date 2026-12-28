// [dcl.array], [expr.add]. The enumeration definition supplies a later alignment.
//@ expect: run
//@ std: c++20
//@ xfail(kiln): WP-6345 F27 follow-up, the function template uses a stride of 3 instead of 8 at level 22
//@ stdout: 60
//@ requires: clang>=22
//@ skip(gcc): GCC uses a stride of 3 like Clang 19
extern "C" int printf(const char *, ...);
enum E : char;
typedef E A[3];
template <class T> long apart(T *p, T *q) { return q - p; }
enum __attribute__((aligned(8))) E : char { X };
alignas(8) char b[480];
int main() { printf("%ld\n", apart((A *)b, (A *)(b + 480))); }
