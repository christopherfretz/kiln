// A header that includes itself between `<` and `>` (WP-6375, spec/ast.md
// §18.19 "Verify"): both angles are in one file, `<` at the smaller offset,
// but in two inclusions of it. The list has no range of locations, so the
// argument-list span check leaves it out. The name in `g` is between the
// angles by offset and by location, and outside the list.
//@ written-refs: arg-list-span-self-include.refs
//@ std: c++20
template <class...> struct B;
#include "Inputs/arg_list_span_self.h"
