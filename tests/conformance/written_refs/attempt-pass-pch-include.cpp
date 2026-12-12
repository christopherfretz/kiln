// attempt-pass-pch.cpp's prefix included as text (WP-5001, spec/ast.md
// §18.14.12): the same golden (the two files keep their code on the same
// lines).
// The discarded-only marks are off on both sides: a PCH does not carry
// the use graph yet (spec/ast.md §18.14.14); the discard-mark-pch-* tests
// pin what a prefix's keys show meanwhile.
//
//@ written-refs: attempt-pass-pch.refs
//@ args: -fkiln-written-ref-keys -fkiln-discard-marks=off
//@ std: c++17
#include "Inputs/attempt_pass_pch.h"
namespace n { int toJSON(const K &); int toJSON(const J &, unsigned); }
static_assert(fwd<n::K>(0), "second");
static_assert(!rev<n::J>(0), "second");
