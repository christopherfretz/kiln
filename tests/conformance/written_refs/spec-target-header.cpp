// The written-reference table's ranges in an included header (spec/ast.md
// §18.2.1, WP-3866): every specialization target written in a header,
// an explicit specialization ([temp.expl.spec]), a partial specialization
// ([temp.spec.partial]), explicit instantiation definitions and
// declarations ([temp.explicit]) and an explicit specialization a macro
// expands to ([cpp.replace]), is a half-open range with lo <= hi in the
// header's inclusion. The dump checks every range before printing it
// (an inverted one is an error), and prints each span where it is
// spelled.
//@ written-refs: spec-target-header.refs
#include "Inputs/spec_target_hdr.h"
static_assert(legacy::fp<int>::v == 1);
static_assert(hs::C<int*>::v == 1 && hs::C<int>::v == 2 && hs::C<char>::v == 3);
static_assert(hs::v<int> == 1);
int use() { return hs::f(1) + hs::f(1L); }
