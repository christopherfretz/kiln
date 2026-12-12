// A `Deduction` key and a passed step in a PCH prefix, contradicted after
// it (WP-5001, spec/ast.md §18.14.12): `fwd<n::K>` fails in the prefix and
// passes after a new overload, so the key the snapshot carries is marked
// diverged; `rev<n::J>` passes in the prefix and fails after an overload
// that makes its call ambiguous, so the key committed after it is marked
// by the pass the snapshot carries. attempt-pass-pch-include.cpp includes
// the prefix as text and has the same golden (§18.14.13 marks off).
//@ pch: Inputs/attempt_pass_pch.h
//@ written-refs: attempt-pass-pch.refs
//@ args: -fkiln-written-ref-keys -fkiln-discard-marks=off
//@ std: c++17
namespace n { int toJSON(const K &); int toJSON(const J &, unsigned); }
static_assert(fwd<n::K>(0), "second");
static_assert(!rev<n::J>(0), "second");
