// A viable candidate that loses (spec/ast.md §18.14.13): `g(int, int)` beats
// the template by its second argument's promotion; the template was viable,
// so no key of its trial is marked. `g(int, int)` is not an exact match, so
// clang 22 does not defer the template candidate.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-viable-loser.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class T, class = enable_if_t<is_convertible<T, long>::value>> void g(T, long) {}
void g(int, int) {}
void use() { g(1, 'c'); }
