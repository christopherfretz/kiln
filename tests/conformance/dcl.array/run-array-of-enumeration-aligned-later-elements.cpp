// [dcl.array]/1, [expr.alignof]: arrays of an opaque enumeration written before a
// later declaration aligns it (WP-6345). An array type of them is still an element
// type after a definition with `aligned` (`x`). With the attribute on a redeclaration,
// the alignment of an element is 1, in a constant and in emitted code.
//@ std: c++20
//@ expect: run
//@ stdout: array 6 2, alignment 1 1
extern "C" int printf(const char *, ...);
enum E : char;
typedef E B[2];
enum __attribute__((aligned(8))) E : char { X };
B x[3];

enum F : char;
F b[3];
enum __attribute__((aligned(8))) F : char;
enum F : char { Y };
constexpr int constant = alignof(b[0]);
int emitted() { return alignof(b[0]); }
int main() {
  printf("array %d %d, alignment %d %d\n", (int)sizeof(x), (int)((char *)&x[1] - (char *)&x[0]), constant, emitted());
}
