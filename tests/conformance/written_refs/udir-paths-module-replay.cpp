// udir-paths-module-image.cpp's unit replayed by the importer
// (spec/ast.md §18.16.4, WP-3961): the importer records the unit's names,
// with their routes, by parsing them; the same golden (the two files
// keep their code on the same lines).
//
//@ module: udir_paths_mod=Inputs/udir_paths_mod.cppm
//@ written-refs: udir-paths-module.refs
//@ args: -fkiln-written-refs
//@ std: c++20
//
import udir_paths_mod;
int run() {
  return two() + dep::use::callt(1) + dep::use::callt(dep::impl::W{}) +
         dep::use::C<long>{}.run(2L) + dep::blkt(3) + ch::b::H{}.v;
}
