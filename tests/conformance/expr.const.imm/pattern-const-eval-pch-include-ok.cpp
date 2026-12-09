// [expr.const]/22: `--pch-diff` (replay and snapshot with restore check)
// counterpart of `pattern-const-eval-pch-ok.cpp` exercising
// `ImmState::pattern_const_eval_calls` across a precompiled header (WP-4927).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang does not enter ConstantEvaluated for loop-hint pragmas or constexpr-if condition declarations
//@ strict-diags
#include "Inputs/pattern-const-eval.h"
int main() {
  LoopHints<int> lh;
  return lh.f(3) + lh.g(3) + lh.h(3) + if_constexpr_decl<int>() - 10;
}
