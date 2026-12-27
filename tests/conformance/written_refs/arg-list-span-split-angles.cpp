// A template argument list whose `>` comes from an included file
// (WP-6375, spec/ast.md §18.19 "Verify"): it has no range in one inclusion,
// so the argument-list span check leaves it out. The name in `g` is after
// `<` and before `>` by location, and outside the list.
//@ written-refs: arg-list-span-split-angles.refs
//@ std: c++20
template <class> struct B;
template <class T> void f(B<typename T::type
#include "Inputs/arg_list_span_close.h"
template <class T> void g(typename T::other);
