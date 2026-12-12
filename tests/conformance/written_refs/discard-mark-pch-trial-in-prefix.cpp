// Discarded-only marks through a PCH (spec/ast.md §18.14.14, WP-5127): the
// prefix's `begin` call discards `begin(const char *, ref<Meta()>)`, and no
// later code uses its keys. A PCH does not carry the use graph yet, so the
// keys formed in the prefix stay unmarked (fail closed); the unit's own
// discarded trial (`ref<Str()>` for a callable returning `Meta`) is marked.
//@ pch: Inputs/discard_mark_pch_trial.h
//@ written-refs: discard-mark-pch-trial-in-prefix.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++17
void unit_call() { begin("y", [] { return Meta{}; }); }
