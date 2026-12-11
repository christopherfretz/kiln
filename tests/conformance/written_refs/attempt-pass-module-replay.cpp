// attempt-pass-module-image.cpp's unit replayed by the importer (WP-5001,
// spec/ast.md §18.14.12): the importer records the unit's keys and passes
// by parsing it, and both keys are diverged; the same golden (the two
// files keep their code on the same lines).
//
//
//
//@ module: attempt_pass_mod=Inputs/attempt_pass_mod.cppm
//@ written-refs: attempt-pass-module.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
//
import attempt_pass_mod;
namespace pm { int toJSON(const K &); int toJSON(const J &, unsigned); }
static_assert(fwd<pm::K>(0), "second");
static_assert(!rev<pm::J>(0), "second");
