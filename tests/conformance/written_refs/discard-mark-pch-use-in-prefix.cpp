// Discarded-only marks through a PCH (spec/ast.md §18.14.14, WP-5127): the
// prefix uses `is_convertible<Str, Meta>` from live code, and the unit's
// `begin` call discards `begin(const char *, ref<Meta()>)`. The prefix's key
// stays unmarked; the keys the unit's trial forms itself are marked.
//@ pch: Inputs/discard_mark_pch_use.h
//@ written-refs: discard-mark-pch-use-in-prefix.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++17
void unit_call() { begin("x", [] { return Str("u"); }); }
