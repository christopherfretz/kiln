// The using-directive paths of a module unit's `Ordinary` routes
// (spec/ast.md §18.16.4, WP-3961), directive chains included, are
// carried in its declaration image; the importer's dump is the one a
// replay of the unit gives (udir-paths-module-replay.cpp has the same
// golden).
//@ module: udir_paths_mod=Inputs/udir_paths_mod.cppm
//@ two-step
//@ written-refs: udir-paths-module.refs
//@ args: -fkiln-written-refs -fkiln-bmi-image
//@ std: c++20
import udir_paths_mod;
int run() {
  return two() + dep::use::callt(1) + dep::use::callt(dep::impl::W{}) +
         dep::use::C<long>{}.run(2L) + dep::blkt(3) + ch::b::H{}.v;
}
