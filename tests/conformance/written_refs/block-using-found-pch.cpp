// block-using-found.cpp's templates in a PCH prefix, instantiated after it
// (WP-6763, spec/ast.md §8.8): the same golden (the two files keep their
// code on the same lines).
//
//
//
//
//
//@ pch: Inputs/block_using_found.h
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: block-using-found.refs
static_assert(plain(1) == 3 && both(1) == 5 && beside(1) == 3);
static_assert(nested(1) == 4 && lambda(1) == 1 && generic(1) == 3);
static_assert(constrained(1) && branch(1) == 1 && branch('c') == 2);
static_assert(enumerators(1) == 2 && directive(1) == 2);
static_assert(local(1) == 1 && C<int>().m(1) == 1);
