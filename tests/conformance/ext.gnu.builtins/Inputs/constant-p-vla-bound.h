// WP-5909: the bound of a variable length array declared in a statement
// expression, as operand of `__builtin_constant_p`. NAME is the declared name,
// with or without parentheses round it.
extern "C" int printf(const char *, ...);
int calls;
int f(int i) { ++calls; return i; }
int size(int a) { return __builtin_constant_p(({ int NAME(v)[f(a)]; sizeof(v); })); }
int value(int a) { return __builtin_constant_p(({ int NAME(v)[f(a)]; a; })); }
int inner(int a) { return __builtin_constant_p(({ int NAME(v[2])[f(a)]; a; })); }
int type(int a) { return __builtin_constant_p(({ typedef int NAME(V)[f(a)]; a; })); }
int main() {
  int answers = size(3) + value(3) + inner(3) + type(3);
  printf("%d %d\n", answers, calls);
}
