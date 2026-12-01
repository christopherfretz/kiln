// An instantiated unqualified call keeps its lookup (how, the associated
// set, the routes) when its constexpr winner's definition is instantiated
// while the call is built ([basic.lookup.argdep], spec/ast.md §18.16, WP-3959).
//@ std: c++20
//@ written-refs: kd1-routes.refs
//@ args: -fkiln-written-refs
#include "Inputs/wp3959-kd1.h"
int run() {
  ext::A<int> v{{0, 1}};
  ext::B<int> w{{0, 1}};
  int s = *legacy::adl_detail::begin_impl(v) + *legacy::adl_detail::begin_impl(w);
  s += legacy::adl_detail::Holder<ext::A<int>>::first(v);
  s += legacy::adl_detail::via_lambda(v);
  s += legacy::adl_detail::last(v);
  s += plain::adl_only(v);
  return s + in_prefix();
}
int main() { return run(); }
