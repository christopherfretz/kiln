// A key formed in a variable template's initializer during a discarded trial
// (spec/ast.md §18.14.13 limit 1): the initializer is live, so its keys are
// unmarked; pinned so that lifting the limit shows here.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-var-template.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class T> constexpr bool conv_v = is_convertible<T, Meta>::value;
template <class T, class = enable_if_t<conv_v<T>>> void h(T) {}
void h(...) {}
void use() { h(Str("a")); }
