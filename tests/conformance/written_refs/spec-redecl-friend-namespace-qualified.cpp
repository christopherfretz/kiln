// [class.friend], spec/ast.md §18.9.1: the namespace-qualified friend
// contributes the same specialization rows as the unqualified form.
//@ std: c++20
//@ strict-diags
//@ args: -fkiln-written-ref-keys
//@ written-refs: spec-redecl-friend-namespace-qualified.refs
#include "Inputs/spec-redecl-friend-namespace.h"

namespace acme {
class Mine {
  int secret = 1;
  template <class T> friend constexpr auto legacy::peek(const T &t) -> decltype(t.secret);
};
}

static_assert(legacy::peek<acme::Mine>(acme::Mine{}) == 1);
static_assert(legacy::peek(acme::Mine{}) == 1);
static_assert(legacy::peek(legacy::NoAccess{}) == 0);
