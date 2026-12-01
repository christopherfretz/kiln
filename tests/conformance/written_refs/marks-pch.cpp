// Lookup-time marks carried in a precompiled header's snapshot (spec/ast.md
// §18.16.5, WP-3918): the dump is the one a compile that includes the
// header as text gives (marks-pch-include.cpp): the prefix's entries keep
// their marks, and the file's own continue the prefix's declarations.
//
//@ pch: Inputs/marks_pch.h
//@ written-refs: marks-pch.refs
//@ args: -fkiln-written-ref-marks
int use() { return mp::call(1) + mp::S().get(); }
