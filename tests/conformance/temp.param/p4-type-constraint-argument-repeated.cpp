// [dcl.spec.auto]/1, [temp.param]/4: the type-constraint of a placeholder
// is checked with the arguments that this placeholder is written with, also
// where an earlier placeholder has equal arguments, in a system header too:
// one error for each, at its own argument, in every place of a placeholder.
// __builtin_LINE() has the value of its own line, in both directions
// (WP-6030). clang 19 and 22 agree.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 28:3 error "non-type template argument evaluates to 301, which cannot be narrowed to type 'char'"
//@ diag: 29:3 error "non-type template argument evaluates to 301, which cannot be narrowed to type 'char'"
//@ diag: 34:3 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 35:3 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 36:3 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 37:3 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 38:23 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 39:23 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 40:20 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 41:20 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 44:1 error "deduced type 'int' does not satisfy 'Before<__builtin_LINE()>'"
//@ diag: 25:44 note "because '44 < 44' (44 < 44) evaluated to false"
//@ diag: 46:1 error "deduced type 'int' does not satisfy 'Since<__builtin_LINE()>'"
//@ diag: 26:43 note "because '46 >= 47' (46 >= 47) evaluated to false"
#include "Inputs/p4-type-constraint-argument-repeated.h"
template <class T, int N> concept Before = N < 44;
template <class T, int N> concept Since = N >= 47;

C<301> auto header1 = 1;
C<301> auto header2 = 1;

// Not instantiated: no error.
template <class Z> C<300> auto unused(Z z) { return z; }

C<300> auto variable1 = 1;
C<300> auto variable2 = 1;
C<300> auto function1() { return 1; }
C<300> auto function2() { return 1; }
auto trailing1() -> C<300> auto { return 1; }
auto trailing2() -> C<300> auto { return 1; }
auto *new1 = new C<300> auto(1);
auto *new2 = new C<300> auto(1);

Before<__builtin_LINE()> auto before1 = 1;
Before<__builtin_LINE()> auto before2 = 1;

Since<__builtin_LINE()> auto since1 = 1;
Since<__builtin_LINE()> auto since2 = 1;
