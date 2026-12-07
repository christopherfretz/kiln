// Calls with explicit template arguments and a miss, in a precompiled
// prefix (spec/ast.md §18.9.4 "Misses", §18.10.1, WP-3919): the
// parameter types the explicit-argument step substitutes get the rows a
// compile that includes the header gives (spec-explicit-pch-include.cpp),
// for the prefix's specializations (`sx::R`) and the main file's
// (`sx::S`). `m2`'s types are written through a macro, and token expansion
// order tells its two local-variable occurrences apart: each specialization
// resolves both `p` and `q` cleanly after snapshot restore (WP-4477).
//@ pch: Inputs/spec_explicit_pch.h
//@ written-refs: spec-explicit-pch.refs
//@ args: -fkiln-written-refs
//@ std: c++20
int run() { sx::f3<sx::S>({}, {}, {}); sx::e2<sx::S>({}, {}); return sx::m2(sx::S{}); }
