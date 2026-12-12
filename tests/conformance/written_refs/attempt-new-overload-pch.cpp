// A failed `Deduction` key committed in a PCH prefix, repeated in the main
// file after a new overload that the call discards by arity (WP-4997,
// spec/ast.md §18.14.12): the snapshot carries the first run's rows, the
// repeat notes its own call's argument count, and the extra route names
// `g(const K &, int)`, which one argument cannot call, so the key is not
// diverged. attempt-new-overload-pch-include.cpp includes the prefix as text
// and has the same golden (§18.14.13 marks off).
//@ pch: Inputs/attempt_new_overload_pch.h
//@ written-refs: attempt-new-overload-pch.refs
//@ args: -fkiln-written-ref-keys -fkiln-discard-marks=off
//@ std: c++17
namespace n { int g(const K &, int); }
bool a2 = probe<n::K>(0);
