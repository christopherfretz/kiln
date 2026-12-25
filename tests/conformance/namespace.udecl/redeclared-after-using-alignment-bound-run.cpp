// [dcl.array]/8, [dcl.align]/6: one redeclaration after a using-declaration
// adds an array bound and an alignment. Through the using-declaration the
// bound is seen, the alignment is not; directly both are. GCC 13, 14 and 16.1
// see both, clang 22 and 19 neither (docs/status/deviations.md; WP-5941).
//@ expect: run
//@ skip(clang): clang does not see the array bound a redeclaration adds
//@ stdout: through 12 4, direct 12 32
// clang-format off
extern "C" int printf(const char *, ...);
namespace p { extern int x[]; }
namespace q { using p::x; }
namespace p { alignas(32) extern int x[3]; }
int main() { printf("through %d %d, direct %d %d\n", (int)sizeof(q::x), (int)__alignof__(q::x), (int)sizeof(p::x), (int)__alignof__(p::x)); }
namespace p { alignas(32) int x[3]; }
