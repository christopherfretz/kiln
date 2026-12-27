// The declaration a call finds through a block-scope using-declaration of a
// template (WP-6763, spec/ast.md §8.8, [namespace.udecl]/1): in each
// specialization `found=` is the using-declaration `routes=` leads to, for a
// function template, an overload set, a function beside a block-scope
// declaration, in a lambda, a generic lambda in another, a
// requires-expression, a branch of `if constexpr`, beside a using-enum, in a
// member of a local class and in a member template. A using-directive
// introduces no declaration: `directive` finds the function template.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: block-using-found.refs
#include "Inputs/block_using_found.h"
static_assert(plain(1) == 3 && both(1) == 5 && beside(1) == 3);
static_assert(nested(1) == 4 && lambda(1) == 1 && generic(1) == 3);
static_assert(constrained(1) && branch(1) == 1 && branch('c') == 2);
static_assert(enumerators(1) == 2 && directive(1) == 2);
static_assert(local(1) == 1 && C<int>().m(1) == 1);
