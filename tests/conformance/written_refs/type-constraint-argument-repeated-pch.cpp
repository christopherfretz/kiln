// The written-reference table (spec/ast.md §18.15.1): a placeholder that a
// precompiled header holds, and one of this file with an argument
// equal to one there, each have the conversion's token-less row at their
// own argument (WP-6030).
//@ pch: Inputs/type_constraint_argument_repeated.h
//@ written-refs: type-constraint-argument-repeated-pch.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
C<K{}> auto variable1 = 1;
C<K{}> auto variable2 = 1;
C<K{}> auto function() { return 1; }
auto trailing() -> C<K{}> auto { return 1; }
auto *allocated = new C<K{}> auto(1);
int use = returned(1) + trailing(1);
