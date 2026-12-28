// [dcl.array], [expr.add]. The enumeration definition supplies a later alignment.
//@ expect: run
//@ std: c++20
//@ xfail(kiln): WP-6345 F25 follow-up, offset and pointer difference use the unrounded array size
//@ stdout: 8 60
//@ skip(gcc): GCC rejects these aligned arrays
extern "C" int printf(const char *, ...);
enum E : char;
typedef E T1[3] __attribute__((aligned(4)));
enum __attribute__((aligned(8))) E : char { X };
struct M { T1 m[4][2]; };
constexpr int k = __builtin_offsetof(M, m[1]);
long apart(char *p) { return (T1(*)[2])(p + 480) - (T1(*)[2])p; }
alignas(16) char b[512];
int main() { printf("%d %ld\n", k, apart(b)); }
