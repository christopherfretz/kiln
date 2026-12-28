// arg-list-span-two-inclusions.cpp with one inclusion in a PCH (WP-6375,
// spec/ast.md §18.19 "Verify"): the names a snapshot carries lie at the
// same bytes of the header as the list the unit writes.
//@ pch: Inputs/arg_list_span_pch.h
//@ written-refs: arg-list-span-pch.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
#include "Inputs/arg_list_span_twice.h"
