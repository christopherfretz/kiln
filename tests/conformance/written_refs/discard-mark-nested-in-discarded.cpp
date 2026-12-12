// A trial inside a discarded one (spec/ast.md §18.14.13): `q(Holder, int *)`
// is discarded by its second argument after its first argument's conversion
// tried `Holder`'s constructors. The root is the outer candidate.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-nested-in-discarded.refs
#include "Inputs/discard_mark.h"
using namespace dm;
struct Holder {
  template <class C, class = enable_if_t<is_convertible<C, Meta>::value>> Holder(C) {}
  Holder(Str) {}
};

void q(Holder, int *) {}
void q(Str, int) {}
void use() { q(Str("x"), 1); }
