// [temp.point]/7, [module.context]/1: an instantiation that a module's unit
// requires has the unit's declarations as candidates, not those of an importer,
// before or after the import, or of a module that only the importer imports,
// although the importer makes the instantiation again (WP-6408). A module that the
// unit imports through another one counts as its own. What the importer requires
// itself finds the importer's functions.
//@ expect: run
//@ std: c++20
//@ module: aocb=Inputs/adl-own-context-base.cppm
//@ module: aocm=Inputs/adl-own-context-between.cppm
//@ module: aoc=Inputs/adl-own-context.cppm
//@ module: aoc2=Inputs/adl-own-context-second.cppm
struct First { template <class T> First(T &) {} };
inline int g(First, int = 0) { return 6; }
import aoc;
import aoc2;

static int operator+(E &, int) { return 5; }
static void swap(E &a, E &) { a.v = 5; }
static int g(Other &) { return 5; }
static int operator+(Other &, int) { return 5; }
static void swap(Other &a, Other &) { a.v = 5; }

int main() {
  if (!in()) return 1;
  Other o;
  if (call(o) != 5 || add(o) != 5 || swapped(o) != 5) return 2;
  if (nested(o) != 5 || by_vtable(o) != 5) return 3;
  E e;
  return g(e) == 7 ? 0 : 4;
}
