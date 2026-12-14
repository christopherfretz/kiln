// A key formed in a member function body instantiated during a discarded
// trial (spec/ast.md §18.14.14 limit 2): the body's frame is opaque, so its
// keys are live and unmarked; pinned so that lifting the limit shows here.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-member-body.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class T> struct Maker {
  static auto make() { return integral_constant<bool, is_convertible<T, Meta>::value>{}; }
};
template <class T, class = enable_if_t<decltype(Maker<T>::make())::value>> void h(T) {}
void h(...) {}
void use() { h(Str("a")); }
