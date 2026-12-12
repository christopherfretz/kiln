// attempt-new-overload-pch.cpp's prefix included as text (WP-4997,
// spec/ast.md §18.14.12): the same golden (the two files keep their code on
// the same lines).
// The discarded-only marks are off on both sides: a PCH does not carry
// the use graph yet (spec/ast.md §18.14.14); the discard-mark-pch-* tests
// pin what a prefix's keys show meanwhile.
//
//@ written-refs: attempt-new-overload-pch.refs
//@ args: -fkiln-written-ref-keys -fkiln-discard-marks=off
//@ std: c++17
#include "Inputs/attempt_new_overload_pch.h"
namespace n { int g(const K &, int); }
bool a2 = probe<n::K>(0);
