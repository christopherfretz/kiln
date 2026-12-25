// C17 6.5.3.4/3: `_Alignof` of a variable length array type is the element
// type's alignment, also of an array of unknown bound of such arrays (an
// extension of clang's: GCC rejects that incomplete type).
//@ std: c17
//@ expect: run
//@ stdout: 4 8 32 32 | 8 32
int printf(const char *, ...);
struct A { _Alignas(32) char c; };
int unbounded(int n) { return _Alignof(double[][n]); }
int param(int n, struct A a[n][n]) { return _Alignof(__typeof__(*a)); }
int main(void) {
  int n = 2;
  struct A a[2][2];
  printf("%d %d %d %d | ", (int)_Alignof(int[n]), (int)_Alignof(double[n][3]),
         (int)_Alignof(struct A[n]), (int)_Alignof(struct A[2][n]));
  printf("%d %d\n", unbounded(n), param(n, a));
  return 0;
}
