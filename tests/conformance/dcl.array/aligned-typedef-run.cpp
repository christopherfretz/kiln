// [dcl.array], [expr.add]. The enumeration definition supplies a later alignment.
//@ expect: run
//@ std: c++20
//@ xfail(kiln): WP-6345 F24 follow-up, the size ignores the alignment of the inner array typedef
//@ stdout: 48 30 16
//@ skip(gcc): GCC rejects these aligned arrays
extern "C" int printf(const char *, ...);
enum E : char;
typedef E T1[5] __attribute__((aligned(8)));
enum __attribute__((aligned(8))) E : char { X };
struct M { T1 m[4][2]; } m;
int rows(int n) { return sizeof(T1[n][2]); }
long apart(char *p) { return (T1(*)[2])(p + 480) - (T1(*)[2])p; }
constexpr int k = __builtin_offsetof(M, m[1]);
alignas(16) char b[512];
int main() { printf("%d %ld %d\n", rows(3), apart(b), k); }
