// [dcl.fct.default]/4, [temp.inst]/3: an instantiated body has the blocks of
// its template, and each block its own default arguments, also when the
// declaration's type is dependent. Two instantiations give the same answers.
//@ expect: run
//@ stdout: 3 50 13 21 22 7 1 2 | 3 50 13 21 22 7 8 2 |
extern "C" int printf(const char *, ...);
int pick(int, int b) { return b; }
int pick(long) { return 50; }
int g(int x) { return x; }
int g(long, long = 5) { return 50; }

template <int N, class T> void blocks() {
  { int pick(T, T = 3); printf("%d ", pick(T(0))); }
  { int pick(T, T); int pick(long); printf("%d ", pick(T(0))); }
  { int pick(T, T = 13); printf("%d ", pick(T(0))); }
  // The wrong default would be passed silently.
  { int g(T x = 21); printf("%d ", g()); }
  { int g(T x = 22); printf("%d ", g()); }
  // The other overload is the only one that takes no argument.
  { int g(T x); int g(); printf("%d ", g()); }
  // A default that depends on a template parameter.
  { int g(T x = N); printf("%d ", g()); }
  { int g(T x = 2); printf("%d ", g()); }
  printf("|");
}
int g() { return 7; }

int main() {
  blocks<1, int>();
  printf(" ");
  blocks<8, int>();
  printf("\n");
}
