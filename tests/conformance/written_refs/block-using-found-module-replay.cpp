// block-using-found-module-image.cpp's unit replayed by the importer
// (WP-6763, spec/ast.md §8.8): the same golden (the two files keep their
// code on the same lines).
//@ module: block_using_found_mod=Inputs/block_using_found_mod.cppm
//
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: block-using-found-module.refs
import block_using_found_mod;
static_assert(plain(1) == 3 && both(1) == 5);
static_assert(nested(1) == 4 && lambda(1) == 1 && generic(1) == 3);
static_assert(constrained(1) && branch(1) == 1 && branch('c') == 2);
static_assert(enumerators(1) == 2 && directive(1) == 2);
static_assert(local(1) == 1 && C<int>().m(1) == 1);
