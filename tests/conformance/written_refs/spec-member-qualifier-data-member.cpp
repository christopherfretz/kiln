// The written-reference table (spec/ast.md §18.9.1) of a qualified member access on an
// object of the class template itself that is reached through a data member of a member
// class (`h.p`) or a local class (`l.p`), or given by `&` (WP-6021). In the pattern `N`
// and `B` keep what the definition found and the member is `(dependent)`; `C<Has>`,
// whose base has an `N`, has rows for `HN::N`, `HN::N::B` and `B2::m`; in `C<None>` the
// definition's `N` stands. `this->` and `self->` name `B1::m` in the pattern. The -pch
// test has the templates in a precompiled header, this golden and its code on the same
// lines; the -image test has them in a module's declaration image.
//@ args: --target=x86_64-unknown-linux-gnu -fkiln-written-ref-keys
//@ written-refs: spec-member-qualifier-data-member.refs
#include "Inputs/member_qualifier_data_member.h"
template struct C<Has>;
template struct C<None>;
