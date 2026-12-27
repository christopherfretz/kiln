// [cpp.replace.general], spec/ast.md §5.8 "Position" (WP-5556): __builtin_COLUMN()
// and __builtin_LINE() in a macro invocation have the position of its `)`,
// also in C++17. The pair differs in the length of a namespace's name.
//@ expect: compile-ok
//@ std: c++17
#define ID(c) c
namespace four { inline constexpr int nd(int c) { return c; } }
namespace fives { inline constexpr int nd(int c) { return c; } }
int main_4() { int a[ID(four::nd(__builtin_COLUMN()))]; static_assert(sizeof(a) / 4 == 53); return 0; }
int main_5() { int a[ID(fives::nd(__builtin_COLUMN()))]; static_assert(sizeof(a) / 4 == 54); return 0; }
int b[ID(1 * __builtin_COLUMN())];
static_assert(sizeof(b) / sizeof(int) == 32);
static_assert(ID(
  __builtin_LINE()
  ) == 15);
