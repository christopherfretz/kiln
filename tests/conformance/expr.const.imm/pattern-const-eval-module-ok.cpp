// [expr.const]/22, [module.reach]: `ImmState::pattern_const_eval_calls`
// persisted across C++20 module BMIs (including `COLD_PATTERN_CONST_EVAL` in
// declaration images for `pce`) prevents shared unselected `consteval` and
// escalated calls inside imported template patterns from being rechecked as
// immediate invocations in the importing translation unit (WP-4927).
//@ expect: compile-ok
//@ std: c++20
//@ module: pce=Inputs/pattern-const-eval.cppm
//@ module: pce_loop=Inputs/pattern-const-eval-loop.cppm
//@ skip(clang): clang does not enter ConstantEvaluated for loop-hint pragmas or constexpr-if condition declarations
//@ strict-diags
import pce;
import pce_loop;

int main() {
  LoopHints<int> lh;
  return if_constexpr_decl<int>() + lh.f(3) + lh.g(3) - 9;
}
