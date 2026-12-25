// The argument-list span check compares names and lists of one inclusion
// of a file (WP-6375, spec/ast.md §18.19 "Verify"): a header without a
// guard that is included twice with the same macros, and once more with
// others, has three lists at the same bytes, each with its own names. A
// name of one inclusion was compared with the list of another, and the
// dump run stopped.
//@ written-refs: arg-list-span-two-inclusions.refs
//@ std: c++20
template <class> struct B;
#define NAME f
#define QUAL
#include "Inputs/arg_list_span_twice.h"
#include "Inputs/arg_list_span_twice.h"
#undef NAME
#undef QUAL
#define NAME g
#define QUAL &
#include "Inputs/arg_list_span_twice.h"
