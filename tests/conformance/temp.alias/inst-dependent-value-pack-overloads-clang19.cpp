// [temp.type]/1, [temp.over.link]/5, at clang compat 19: two member templates
// whose signatures differ only in the value of an alias argument over the pack
// of the class are two functions with two symbols, so each call runs its own.
// The operands differ in a part that an expression in a symbol does not show:
// the text of a string literal, or `__real__` and `__imag__`. The value in the
// symbol tells them apart (WP-6382).
//   in_class  defined in the class
//   outside   defined after it: declaration and definition agree
// 12 is right; 11 would be the first function for both calls.
//@ expect: run
//@ requires: clang<22
//@ std: c++20
//@ stdout: 12 12 12 12 12 12
//@ stdout: 12 12 12 12 12 12
extern "C" int printf(const char *, ...);
#include "Inputs/inst_dependent_value_pack_overloads.h"
int main() {
#define IN_CLASS(name) (name<A>::in_class<long *>((long *)0) * 10 + name<A>::in_class<long *>('a'))
#define OUTSIDE(name) (name<A>::outside<long *>((long *)0) * 10 + name<A>::outside<long *>('a'))
  printf("%d %d %d ", IN_CLASS(StringSubscript), IN_CLASS(StringArgument), IN_CLASS(LiteralOperator));
  printf("%d %d %d\n", IN_CLASS(TwoLiterals), IN_CLASS(Complex), IN_CLASS(TraitAndString));
  printf("%d %d %d ", OUTSIDE(StringSubscript), OUTSIDE(StringArgument), OUTSIDE(LiteralOperator));
  printf("%d %d %d\n", OUTSIDE(TwoLiterals), OUTSIDE(Complex), OUTSIDE(TraitAndString));
}
