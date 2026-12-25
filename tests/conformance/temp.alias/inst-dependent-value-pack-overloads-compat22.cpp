// The pairs of inst-dependent-value-pack-overloads-clang19.cpp at clang compat
// 22, where the symbol has the expression of the argument, which does not show
// the part that differs. Both overloads get one symbol and each pair prints
// 11, also before WP-5845; clang 22 mangles the value (WP-6605). `outside` of
// `Complex` is left out: kiln finds no declaration for its definitions here.
//@ expect: run
//@ requires: clang>=22
//@ std: c++20
//@ xfail(kiln): two functions share one symbol (WP-6605)
//@ stdout: 12 12 12 12 12 12
//@ stdout: 12 12 12 12 12
extern "C" int printf(const char *, ...);
#define COMPLEX_IN_CLASS
#include "Inputs/inst_dependent_value_pack_overloads.h"
#define PAIR(name, function) (name<A>::function<long *>((long *)0) * 10 + name<A>::function<long *>('a'))
int main() {
  printf("%d %d %d ", PAIR(StringSubscript, in_class), PAIR(StringArgument, in_class), PAIR(LiteralOperator, in_class));
  printf("%d %d %d\n", PAIR(TwoLiterals, in_class), PAIR(Complex, in_class), PAIR(TraitAndString, in_class));
  printf("%d %d %d ", PAIR(StringSubscript, outside), PAIR(StringArgument, outside), PAIR(LiteralOperator, outside));
  printf("%d %d\n", PAIR(TwoLiterals, outside), PAIR(TraitAndString, outside));
}
