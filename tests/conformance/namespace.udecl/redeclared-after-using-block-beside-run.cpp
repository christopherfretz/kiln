// Open (WP-5967): a block with a using-declaration of a function and its own
// declaration of the same function. Both name one function, and the
// using-declaration brings the default argument. With the using-declaration
// first, clang 22 and 19 and GCC 13, 14 and 16.1 call f(int, int) and give 7;
// kiln calls f(long). In the other order kiln and clang give 7, GCC gives 2
// (WP-5941 pins it).
//@ expect: run
//@ stdout: 2 7
//@ skip(clang): clang calls f(int, int)
// clang-format off
extern "C" int printf(const char *, ...);
int f(int, int = 7);
int f(long);
int before() {
  using ::f;
  int f(int, int);
  return f(0);
}
int after() {
  int f(int, int);
  using ::f;
  return f(0);
}
int f(int, int b) { return b; }
int f(long) { return 2; }
int main() { printf("%d %d\n", before(), after()); }
