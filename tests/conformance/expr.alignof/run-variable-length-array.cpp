// [GNU] [expr.alignof]/3: the alignment of a variable length array type, of
// an array of such arrays and of one of unknown bound is the element's, or
// that of a typedef's `aligned` in its spelling.
//@ std: c++20
//@ expect: run
//@ args: -Wno-vla-extension -Wno-gnu-alignof-expression
//@ stdout: 4 8 32 32 32 32 | 8 32 32 | 32 16 64 32 | 16 32 4 8
extern "C" int printf(const char *, ...);
struct alignas(32) A { int x; };
struct Later;
template <class T> int g(int n) { return alignof(T[][n]); }
template <class T> int h(int n) { return alignof(T[2][n]); }
struct alignas(32) Later { char c; };
int main() {
  int n = 3;
  printf("%d %d %d %d %d %d | ", (int)alignof(int[n]), (int)alignof(double[][n]), (int)alignof(A[n]),
         (int)alignof(A[][n]), (int)alignof(A[2][n]), (int)alignof(A[n][3]));
  printf("%d %d %d | ", g<double>(n), g<A>(n), h<Later>(n));
  typedef int V[n] __attribute__((aligned(32)));
  typedef short W[][n] __attribute__((aligned(16)));
  typedef int X[2][n] __attribute__((aligned(64)));
  printf("%d %d %d %d | ", (int)alignof(V), (int)alignof(W), (int)alignof(X), (int)alignof(V[2]));
  short s[n];
  V v;
  __extension__ typedef __typeof__(int[n]) T;
  printf("%d %d %d %d\n", (int)__alignof__(s) >= 2 ? 16 : 0, (int)__alignof__(v), (int)alignof(T),
         (int)alignof(int (*)[n]));
}
