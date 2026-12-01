// The declaration-extent table (spec/ast.md §19.4, WP-3875): multi-file
// namespace-definition repro (`a.cpp` variant). Without `ALT`, `legacy` is
// a namespace whose tokens all lie in `ns_split_b.h`.
//@ decl-extents: ns-split-a.extents
//@ std: c++20
#include "Inputs/ns_split_b.h"
static_assert(legacy::g() == 2);
