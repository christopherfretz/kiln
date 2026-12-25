// [temp.point]/1, [module.context]/1: the private module fragment instantiates
// templates of the module with its own classes. The points of instantiation are
// in the module, from which the definitions of the classes are reachable, so
// the calls find the friends. An importer, which makes the instantiations
// again, gives the same answers. A member of such a class that only the importer
// requires is instantiated in the importer, from which the definition of `E` is
// not reachable ([module.context]/3; WP-6408).
//@ expect: run
//@ std: c++20
//@ module: pvfi=Inputs/friend-class-instantiated.cppm
import pvfi;

struct Own { template <class T> Own(T &) {} };
int g(Own) { return 9; }

int main() {
  for (int i = 0; i < 8; ++i)
    if (required_in_the_module(i) != 1) return i + 1;
  if (make().f() != 1 || member().used() != 1) return 20;
  return member().unused() == 9 ? 0 : 21;
}
