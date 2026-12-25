// [dcl.array]/1, [expr.alignof]: arrays of an opaque enumeration written before a
// later declaration aligns it (WP-6345). An array type of them is still an element
// type after a definition with `aligned` (`x`). With the attribute on a redeclaration,
// the alignment of an element is 1, in a constant and in emitted code. A typedef with
// a smaller `aligned` than the definition's (`Four`) stays an element type, and its step
// is its size.
//@ std: c++20
//@ expect: run
//@ stdout: array 6 2, alignment 1 1
//@ stdout: new 6, offsetof 6 6, variable 36
extern "C" int printf(const char *, ...);
enum E : char;
typedef E B[2];
enum __attribute__((aligned(8))) E : char { X };
B x[3];

enum G : char;
typedef G Three[3];
typedef Three Four[2] __attribute__((aligned(4)));
enum __attribute__((aligned(8))) G : char { Z };
struct Member { Four m[3]; };
int step(int n) {
  auto *p = new Four[n];
  int bytes = (char *)&p[1] - (char *)&p[0];
  delete[] p;
  return bytes;
}
int variable(int n) { return sizeof(Four[n][2]); }
alignas(64) char buffer[128];

enum F : char;
F b[3];
enum __attribute__((aligned(8))) F : char;
enum F : char { Y };
constexpr int constant = alignof(b[0]);
int emitted() { return alignof(b[0]); }
int main() {
  printf("array %d %d, alignment %d %d\n", (int)sizeof(x), (int)((char *)&x[1] - (char *)&x[0]), constant, emitted());
  constexpr int offset = __builtin_offsetof(Member, m[1]);
  printf("new %d, offsetof %d %d, variable %d\n", step(3), offset,
         (int)((char *)&((Member *)buffer)->m[1] - buffer), variable(3));
}
