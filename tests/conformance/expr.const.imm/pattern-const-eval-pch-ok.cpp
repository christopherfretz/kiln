// [expr.const]/22: `ImmState::pattern_const_eval_calls` persisted across a
// precompiled header snapshot prevents shared unselected `consteval` and
// escalated calls inside pattern loop-hint pragmas and constexpr-if condition
// declarations from being rechecked as immediate invocations in the consumer
// translation unit (WP-4927).
//@ expect: compile-ok
//@ std: c++20
//@ pch: Inputs/pattern-const-eval.h
//@ skip(clang): clang does not enter ConstantEvaluated for loop-hint pragmas or constexpr-if condition declarations
//@ strict-diags
int main() {
  LoopHints<int> lh;
  return lh.f(3) + lh.g(3) + lh.h(3) + if_constexpr_decl<int>() - 10;
}
