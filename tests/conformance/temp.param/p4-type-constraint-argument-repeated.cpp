// [dcl.spec.auto]/1, [temp.param]/4: the type-constraint of a placeholder
// is checked with the arguments that this placeholder is written with, also
// where an earlier placeholder has equal arguments, in a system header too:
// one error for each, at its own argument, in every place of a placeholder.
// __builtin_LINE() has the value of its own line, in both directions
// (WP-6030). clang 19 and 22 agree.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 30:3 error "non-type template argument evaluates to 301, which cannot be narrowed to type 'char'"
//@ diag: 31:3 error "non-type template argument evaluates to 301, which cannot be narrowed to type 'char'"
//@ diag: 36:3 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 37:3 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 38:3 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 39:3 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 40:23 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 41:23 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 42:20 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 43:20 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 44:36 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 45:36 error "non-type template argument evaluates to 300, which cannot be narrowed to type 'char'"
//@ diag: 48:1 error "deduced type 'int' does not satisfy 'Before<__builtin_LINE()>'"
//@ diag: 27:44 note "because '48 < 48' (48 < 48) evaluated to false"
//@ diag: 50:1 error "deduced type 'int' does not satisfy 'Since<__builtin_LINE()>'"
//@ diag: 28:43 note "because '50 >= 51' (50 >= 51) evaluated to false"
#include "Inputs/p4-type-constraint-argument-repeated.h"
template <class T, int N> concept Before = N < 48;
template <class T, int N> concept Since = N >= 51;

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
void parameter1(auto (*)(int) -> C<300> auto);
void parameter2(auto (*)(int) -> C<300> auto);

Before<__builtin_LINE()> auto before1 = 1;
Before<__builtin_LINE()> auto before2 = 1;

Since<__builtin_LINE()> auto since1 = 1;
Since<__builtin_LINE()> auto since2 = 1;
