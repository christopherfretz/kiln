// [expr.new]/9, [temp.inst]/4, spec/ast.md §5.8 "Position" (WP-6073):
// use-array-new-unbuilt-run.cpp for initializers that are instantiated.
//@ expect: run
//@ std: c++20
//@ stdout: full never 12 2 2
//@ stdout: full never member 12 2 2
//@ stdout: full never argument 12 2 2
//@ stdout: full never local 12 2 2
//@ stdout: full 12 2 2
//@ stdout: full argument 12 2 2
//@ stdout: part 1255 4 4
//@ stdout: part argument 1255 4 4
#include "Inputs/use-array-new-unbuilt.h"
extern "C" int printf(const char *, ...);
template <class T> struct Uses {
  T *list = NEW(T, {1, 2});
  static T *member(T *p = NEW(T, {1, 2})) { return p; }
};
template <class T> T *use(T *p = NEW(T, {1, 2})) { return p; }
static void row(const char *name, int v) {
  printf("%s %d %d %d\n", name, v, built, gone);
  built = gone = 0;
}
#line 500
template <class T> T *local() {
  struct Local { T *list = NEW(T, {1, 2}); };
  return Local{}.list;
}
#line 1000
int main() {
  row("full never", two(Uses<Never>{}.list));
  row("full never member", two(Uses<Never>::member()));
  row("full never argument", two(use<Never>()));
  row("full never local", two(local<Never>()));
  row("full", two(Uses<Some>{}.list));
  row("full argument", two(use<Some>()));
#line 2000
  row("part", four(Uses<Some>{}.list));
  row("part argument", four(use<Some>()));
}
