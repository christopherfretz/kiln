// The using-directive paths of `Ordinary` routes (spec/ast.md §18.16.4,
// WP-3961) recorded in a precompiled prefix are carried in its snapshot,
// directive chains included: the dump is the one a compile that includes
// the header gives (udir-paths-pch-include.cpp; the two files keep their
// code on the same lines).
//
//@ pch: Inputs/udir_paths.h
//@ written-refs: udir-paths-pch.refs
//@ args: -fkiln-written-refs
//@ std: c++20
// The second of two directives to `legacy`, as a source file and the file
// it includes both write: one route per directive.
using namespace legacy;
int two() { return f(1) + (S{1} != S{2}); }
int run() {
  return dep::use::callt(1) + dep::use::callt(dep::impl::W{}) +
         dep::use::C<long>{}.run(2L) + dep::blkt(3) + ch::b::H{}.v;
}
