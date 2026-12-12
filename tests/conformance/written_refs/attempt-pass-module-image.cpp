// A `Deduction` key and a passed step in a module unit, contradicted by
// the importer (WP-5001, spec/ast.md §18.14.12): `fwd<pm::K>` fails in the
// unit and passes in the importer after a new overload, so the key the
// declaration image carries is marked diverged; `rev<pm::J>` passes in the
// unit and fails in the importer after an overload that makes its call
// ambiguous, so the importer's key is marked by the pass the image
// carries (attempt-pass-module-replay.cpp has the same golden).
//@ module: attempt_pass_mod=Inputs/attempt_pass_mod.cppm
//@ two-step
//@ written-refs: attempt-pass-module.refs
//@ args: -fkiln-written-ref-keys -fkiln-bmi-image
//@ std: c++20
import attempt_pass_mod;
namespace pm { int toJSON(const K &); int toJSON(const J &, unsigned); }
static_assert(fwd<pm::K>(0), "second");
static_assert(!rev<pm::J>(0), "second");
