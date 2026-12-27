// [expr.cond], GNU `x ?: y` (the middle operand omitted) on a complex
// operand that is a call: valid, and clang 19/22 give no diagnostic
// under -Wunreachable-code-aggressive. kiln's unreachable-code walk
// folds the condition (clang `EvaluateAsBooleanCondition`), whose opaque
// complex operand is the call's. Reduced from
// complex-binary-conditional-ir.cpp in this directory.
//@ args: -Wunreachable-code-aggressive
//@ strict-diags
_Complex double g();
_Complex double k(_Complex double y) { return g() ?: y; }
