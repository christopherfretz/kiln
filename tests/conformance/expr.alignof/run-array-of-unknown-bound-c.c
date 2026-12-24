// C17 6.5.3.4/3: `_Alignof` of an array type is the element type's
// alignment. Clang takes an array of unknown bound too (an extension: GCC
// rejects the incomplete type).
//@ std: gnu17
//@ expect: run
//@ stdout: 4 8 8 32 | 4 16 2
int printf(const char *, ...);
struct A { _Alignas(32) char c; };
struct F { int n; double d[]; };
typedef short Low[] __attribute__((aligned(16)));
_Static_assert(_Alignof(int[]) == 4 && _Alignof(struct A[]) == 32, "");
_Static_assert(_Alignof(Low) == 16, "");
int size[_Alignof(double[])];
_Alignas(short[]) char c;
int main(void) {
  struct F *f = 0;
  int (*p)[] = 0;
  printf("%d %d %d %d | ", (int)_Alignof(int[]), (int)_Alignof(double[][2]),
         (int)__alignof__(f->d), (int)_Alignof(struct A[]));
  printf("%d %d %d\n", (int)__alignof__(*p), (int)_Alignof(Low), (int)__alignof__(c));
  return sizeof(size) != 8 * sizeof(int);
}
