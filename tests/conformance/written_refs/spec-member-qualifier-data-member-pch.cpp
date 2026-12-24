// spec-member-qualifier-data-member.cpp with the templates in a precompiled header
// (WP-6021). An instantiation in the consumer asks the header's expression again
// whether it settles the object's class: nothing about it is stored, and the rows are
// those of the program that includes the header as text. Both files keep their code on
// the same lines.
//
//
//
//@ pch: Inputs/member_qualifier_data_member.h
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ written-refs: spec-member-qualifier-data-member.refs
template struct C<Has>;
template struct C<None>;
