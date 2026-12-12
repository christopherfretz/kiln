// One candidate, discarded in one call and viable in another (spec/ast.md
// §18.14.13), the discarded call first:
// the keys both trials of `p<int>` form are not marked. `p(long, long)` is no
// exact match, so clang 22 does not defer the template.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-two-calls-d-first.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class T, class = enable_if_t<is_convertible<T, long>::value>> void p(T, int *) {}
void p(long, long) {}
void discarded() { p(1, 2); }
void viable() { p(1, nullptr); }
