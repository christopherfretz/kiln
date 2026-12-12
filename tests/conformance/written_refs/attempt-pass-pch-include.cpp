// attempt-pass-pch.cpp's prefix included as text (WP-5001, spec/ast.md
// §18.14.12): the same golden (the two files keep their code on the same
// lines).
//
//
//
//
//@ written-refs: attempt-pass-pch.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++17
#include "Inputs/attempt_pass_pch.h"
namespace n { int toJSON(const K &); int toJSON(const J &, unsigned); }
static_assert(fwd<n::K>(0), "second");
static_assert(!rev<n::J>(0), "second");
