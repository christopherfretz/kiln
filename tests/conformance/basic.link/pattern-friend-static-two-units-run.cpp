// [basic.link]/3, [temp.friend]/1 (spec/ast.md §4.4, WP-5134): the shared
// header's class template friend is the first declaration of `fresh`, but
// each unit's later `static void fresh(int)` keeps internal linkage, so the
// two definitions are distinct functions and the program links and runs.
// A friend that took the later declaration into its redeclaration group
// made both definitions external: a multiple-definition link error.
//@ expect: run
//@ args: %{test_dir}/Inputs/pattern-friend-static-other.cpp
//@ stdout: 2 3
extern "C" int printf(const char *, ...);
#include "Inputs/pattern-friend-static.h"
static int seen;
static void fresh(int x) { seen = x; }
int other();
int main() {
  int o = other();
  fresh(3);
  printf("%d %d\n", o, seen);
}
