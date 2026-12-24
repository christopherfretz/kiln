// [expr.new]/9, [temp.inst]/4 (WP-6073): use-array-new-unbuilt-run.cpp with
// parenthesized initializers.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 22 rejects a parenthesized initializer here; clang 19 gives these values
//@ stdout: full never 12 2 2
//@ stdout: full never argument 12 2 2
//@ stdout: full 12 2 2
//@ stdout: part 1255 4 4
#include "Inputs/use-array-new-unbuilt.h"
extern "C" int printf(const char *, ...);
struct NeverParen { Never *list = NEW(Never, (1, 2)); };
struct SomeParen { Some *list = NEW(Some, (1, 2)); };
static Never *argument(Never *p = NEW(Never, (1, 2))) { return p; }
static void row(const char *name, int v) {
  printf("%s %d %d %d\n", name, v, built, gone);
  built = gone = 0;
}
#line 1000
int main() {
  row("full never", two(NeverParen{}.list));
  row("full never argument", two(argument()));
  row("full", two(SomeParen{}.list));
#line 2000
  row("part", four(SomeParen{}.list));
}
