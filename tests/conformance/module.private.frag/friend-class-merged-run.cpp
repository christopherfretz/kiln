// [module.reach]/3, [basic.link]/10: the class of the global module that a
// header defines in the private module fragment of `mm` is defined in the global
// module fragment of `mr` too, and that definition is reachable (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: mm=Inputs/friend-class-merged.cppm
//@ module: mr=Inputs/friend-class-merged-user.cppm
//@ skip(clang): clang 19 and 22 do not find `g` through the definition in the global module fragment
import mm;
import mr;

int main() { return g(make()) + one() - 2; }
