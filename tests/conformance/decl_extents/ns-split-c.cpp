// The declaration-extent table (spec/ast.md §19.4, WP-3875): multi-file
// namespace-definition repro (`c.cpp` variant). With `ALT`, `other` is a
// namespace whose `namespace` keyword and `}` lie in `ns_split_b.h` while
// `other` and `{` lie in `ns_split_n1.h`; `legacy` is a struct, not a
// namespace. Raw token locations are never repaired into another file.
//@ decl-extents: ns-split-c.extents
//@ std: c++20
#define ALT
#include "Inputs/ns_split_b.h"
static_assert(other::legacy::g() == 2);
