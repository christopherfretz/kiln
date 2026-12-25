// [basic.lookup.argdep]/4.2, [module.reach]/3, [module.context]/3: a friend is
// found through an associated class whose definition is reachable. One in the
// private module fragment is not reachable from an importer, whose calls take
// its own `g` (WP-6408). Inside the module the friends are found.
//@ expect: run
//@ std: c++20
//@ module: pvfr=Inputs/friend-class.cppm
//@ skip(clang): clang 19 and 22 do not emit the friend of a class template that the private module fragment defines
import pvfr;

struct Any { template <class T> Any(T &) {} };
int g(Any) { return 9; }

static_assert(!Calls<tmpl_hidden::E<int>>);

int main() {
  int not_reachable[] = {
      g(declared::make()), g(hidden::make()), g(nested::make()), g(base::make()), g(argument::make()),
      g(tmpl::make()), g(tmpl_hidden::make())};
  int n = 0;
  for (int x : not_reachable) {
    ++n;
    if (x != 9) return n;
  }
  if (g(inst::make()) != 1) return 20;
  return inside() == 8 ? 0 : 21;
}
