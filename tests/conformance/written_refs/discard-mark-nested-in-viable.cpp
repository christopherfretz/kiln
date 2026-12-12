// A discarded trial inside a viable one (spec/ast.md §18.14.13): `q(Holder)`
// is viable; converting its argument tries `Holder`'s constructor template,
// which is discarded. The root is the inner candidate.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-nested-in-viable.refs
#include "Inputs/discard_mark.h"
using namespace dm;
struct Holder {
  template <class C, class = enable_if_t<is_convertible<C, Meta>::value>> Holder(C) {}
  Holder(Str) {}
};

void q(Holder) {}
void use() { q(Str("x")); }
