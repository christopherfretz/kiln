// A failed `Deduction` key committed in a PCH prefix, repeated in the main
// file after a redeclaration of the function template its lookup finds
// (WP-4985, spec/ast.md §18.14.12): the snapshot carries the first run's
// rows unchanged and the repeat compares the route to the definition with
// the prefix's route to the declaration modulo redeclaration identity, so
// the key is not diverged. attempt-redecl-repeat-pch-include.cpp includes the
// prefix as text and has the same golden (§18.14.14 marks off).
//@ pch: Inputs/attempt_redecl_pch.h
//@ written-refs: attempt-redecl-repeat-pch.refs
//@ args: -fkiln-written-ref-keys -fkiln-discard-marks=off
//@ std: c++17
namespace n { template <class T> int toJSON(const O<T> &) { return 0; } }
bool a2 = probe<n::K>(0);
