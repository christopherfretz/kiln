// [dcl.fct.default]/4, [stmt.pre]: a declaration in the init-statement of an
// `if`, `for` or `switch` and one in the block under it are in two scopes, so
// each has its own default arguments. They declare one function, so they do
// not conflict ([basic.scope.scope]/3). clang treats the two scopes as one
// here and reports a redefinition; GCC agrees with kiln.
//@ expect: run
//@ oracle: gcc
//@ skip(clang): clang 19 and 22 merge the default arguments of the two scopes
//@ stdout: 2 3 4 5 6 7 50
extern "C" int printf(const char *, ...);
int pick(int, int b) { return b; }
int pick(long) { return 50; }

int main() {
  int n = 1;
  if (int pick(int, int = 2); n) { printf("%d ", pick(0)); int pick(int, int = 3); printf("%d ", pick(0)); }
  for (int pick(int, int = 4); n; n = 0) { printf("%d ", pick(0)); int pick(int, int = 5); printf("%d ", pick(0)); }
  switch (int pick(int, int = 6); n) { default: printf("%d ", pick(0)); int pick(int, int = 7); printf("%d ", pick(0)); }
  if (int pick(int, int = 8); !n) { int pick(int, int); int pick(long); printf("%d\n", pick(0)); }
}
