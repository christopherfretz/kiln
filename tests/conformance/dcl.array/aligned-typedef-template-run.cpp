// [dcl.array], [expr.add]. The enumeration definition supplies a later alignment.
//@ expect: run
//@ std: c++20
//@ xfail(kiln): WP-6345 F24 follow-up, the size ignores the alignment of the inner array typedef
//@ stdout: 30
//@ skip(gcc): GCC rejects these aligned arrays
extern "C" int printf(const char *, ...);
enum E : char;
template <class T> struct W { typedef T V[3] __attribute__((aligned(16))); typedef V A[2]; };
typedef W<E>::A A;
struct Q { A e[2]; };
long apart(A *p, A *q) { return q - p; }
enum __attribute__((aligned(8))) E : char { X };
static_assert(__builtin_offsetof(Q, e[1]) == 16);
alignas(16) char b[512];
int main() { printf("%ld\n", apart((A *)b, (A *)(b + 480))); }
