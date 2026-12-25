// The written-reference table (spec/ast.md §18.15.1): a placeholder that a
// declaration image holds, and one of this file with an argument
// equal to one there, each have the conversion's token-less row at their
// own argument (WP-6030).
//@ module: type_constraint_argument_repeated_mod=Inputs/type_constraint_argument_repeated_mod.cppm
//@ two-step
//@ written-refs: type-constraint-argument-repeated-module.refs
//@ args: -fkiln-written-ref-keys -fkiln-bmi-image
//@ std: c++20
import type_constraint_argument_repeated_mod;
C<K{}> auto variable1 = 1;
C<K{}> auto variable2 = 1;
C<K{}> auto function() { return 1; }
auto trailing() -> C<K{}> auto { return 1; }
auto *allocated = new C<K{}> auto(1);
int use = returned(1) + trailing(1);
