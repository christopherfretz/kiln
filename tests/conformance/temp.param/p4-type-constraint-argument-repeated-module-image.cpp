// [temp.param]/4: a placeholder that a declaration image holds is
// checked with the arguments it is written with, and not with those of an
// earlier one that are equal; one of this file likewise, of which the
// image holds an equal one. The line of __builtin_LINE() tells
// (WP-6030).
//@ std: c++20
//@ expect: compile-ok
//@ module: route=Inputs/p4-type-constraint-argument-repeated-route.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
import route;
template <class Z> int instantiated = sizeof(returned(Z())) + sizeof(trailing(Z())) + local(Z()) +
                                      allocated(Z());
int all = instantiated<int>;
Since<__builtin_LINE()> auto variable = 1;
Since<__builtin_LINE()> auto function() { return 2; }
auto trailing() -> Since<__builtin_LINE()> auto { return 3; }
auto *pointer = new Since<__builtin_LINE()> auto(4);
