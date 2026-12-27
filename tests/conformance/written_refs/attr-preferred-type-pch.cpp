// attr-preferred-type.cpp with its declarations in a PCH prefix (WP-6602,
// spec/ast.md §18.10.1): the snapshot carries the entries of the
// attributes' arguments, and the golden is the same (the two files keep
// their code on the same lines).
//
//
//
//@ args: -fkiln-written-refs
//@ pch: Inputs/attr_preferred_type.h
//@ written-refs: attr-preferred-type.refs
//
sys::holder h;
sys::Pattern<sys::Box<int>> p;
