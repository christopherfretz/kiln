// block-using-found.cpp's templates in a module unit, instantiated by the
// importer from the unit's declaration image (WP-6763, spec/ast.md §8.8),
// without `beside`: no image carries a template with a block-scope function.
//@ module: block_using_found_mod=Inputs/block_using_found_mod.cppm
//@ two-step
//@ std: c++20
//@ args: -fkiln-written-ref-keys -fkiln-bmi-image
//@ written-refs: block-using-found-module.refs
import block_using_found_mod;
static_assert(plain(1) == 3 && both(1) == 5);
static_assert(nested(1) == 4 && lambda(1) == 1 && generic(1) == 3);
static_assert(constrained(1) && branch(1) == 1 && branch('c') == 2);
static_assert(enumerators(1) == 2 && directive(1) == 2);
static_assert(local(1) == 1 && C<int>().m(1) == 1);
