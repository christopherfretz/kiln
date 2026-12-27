// A header that is the body of a class template and is included once per
// class name, as libstdc++'s ext/pb_ds does (WP-6375, spec/ast.md §18.19
// "Verify"): the base-clause of each member class has a list at the same
// bytes, and the dump run stopped.
//@ written-refs: arg-list-span-class-twice.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
template <class M> struct base {};
#define NAME one
#include "Inputs/arg_list_span_class.h"
#undef NAME
#define NAME two
#include "Inputs/arg_list_span_class.h"
struct Q {
  using metadata_type = int;
};
one<Q> a;
two<Q> b;
