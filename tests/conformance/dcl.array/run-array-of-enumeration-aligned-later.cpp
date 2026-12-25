// [dcl.array]/1: an array type written while its element enumeration was opaque
// keeps its size when the definition raises the alignment above the size, in
// emitted code as in constants: `sizeof(E[n][2])` was 24 for `n` = 3, and the
// difference of two `Pair *` that are 3 apart was 0 (WP-6345). An array in a
// template: dcl.array/array-of-enumeration-aligned-later-in-template-errors.cpp.
//@ std: c++20
//@ expect: run
//@ stdout: arrays of arrays 6 6 2
//@ stdout: extern 2
//@ stdout: one size 2 2 3 2 2 24
//@ stdout: arrays of arrays apart 8
extern "C" int printf(const char *, ...);
enum E : char;
typedef E Pair[2];
extern Pair pair;
int rows(int n) { return sizeof(E[n][2]); }
inline int rows_inline(int n) { E a[n][2]; return sizeof(a); }
int step(Pair *p) { return (char *)(p + 1) - (char *)p; }
struct Rows { Pair rows[4]; };
char storage[48];
typedef E Table[2][3];
int tables_apart(Table *p, int n) { Table *q = p + n; return q - p; }
enum __attribute__((aligned(8))) E : char { X };
int main() {
  printf("arrays of arrays %d %d %d\n", rows(3), rows_inline(3), step((Pair *)storage));
  printf("extern %d\n", (int)sizeof(pair));
  printf("one size %d %d %d %d %d %d\n", (int)sizeof(Pair), step((Pair *)storage), (int)((Pair *)(storage + 6) - (Pair *)storage),
         (int)__builtin_offsetof(Rows, rows[1]), (int)((char *)&((Rows *)storage)->rows[1] - storage), (int)((Pair *)(storage + 48) - (Pair *)storage));
  printf("arrays of arrays apart %d\n", tables_apart((Table *)storage, 8));
}
