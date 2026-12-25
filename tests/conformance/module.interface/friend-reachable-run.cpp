// [basic.lookup.argdep]/4.2: argument-dependent lookup finds a friend of an
// associated class whose definition is reachable, also when the class is not
// defined in an `export` and the function was declared first without one:
// in the interface, in a partition of either kind, in a header unit the module
// imports; for a nested class, a base class, a template argument and a class
// template (WP-6408).
//@ expect: run
//@ std: c++20
//@ header-unit: "Inputs/friend-reachable.h"
//@ module: frre:ipart=Inputs/friend-reachable-ipart.cppm
//@ module: frre:part=Inputs/friend-reachable-part.cppm
//@ module: frre=Inputs/friend-reachable.cppm
//@ skip(clang): clang 19 and 22 do not find a friend that was declared first without `export`, unless the friend declaration stands in an `export`
import frre;

struct Any { template <class T> Any(T &) {} };
int g(Any) { return 9; }

int main() {
  int by_adl[] = {
      g(interface::make()), g(ipart::make()), g(part::make()), g(make_header()), g(nested::make()), g(base::make()),
      g(argument::make()), g(tmpl::make())};
  int n = 0;
  for (int x : by_adl) {
    ++n;
    if (x != 1) return n;
  }
  // By name: this unit's own function.
  return (g)(interface::make()) + (g)(ipart::make()) == 18 ? 0 : 20;
}
