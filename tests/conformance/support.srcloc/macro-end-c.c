// spec/ast.md §5.8 "Position" (WP-5556): __builtin_COLUMN() and
// __builtin_LINE() in a macro invocation have the position of its `)` in C.
//@ expect: compile-ok
//@ std: c17
#define ID(c) c
#define OBJ __builtin_COLUMN()
int a[ID(1 * __builtin_COLUMN())];
_Static_assert(sizeof(a) / sizeof(int) == 32, "");
_Static_assert(OBJ == 16, "");
_Static_assert(ID(
  __builtin_LINE()
  ) == 12, "");
