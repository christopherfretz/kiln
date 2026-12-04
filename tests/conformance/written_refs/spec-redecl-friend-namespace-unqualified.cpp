// [class.friend], spec/ast.md §18.9.1: the friend redeclaration in a
// reopening contributes its own trailing-return specialization row.
//@ std: c++20
//@ strict-diags
//@ written-refs: spec-redecl-friend-namespace-unqualified.refs
#include "Inputs/spec-redecl-friend-namespace.h"

namespace legacy {
class Mine {
  int secret = 1;
  template <class T> friend constexpr auto peek(const T &t) -> decltype(t.secret);
};
}

static_assert(legacy::peek(legacy::Mine{}) == 1);
static_assert(legacy::peek<legacy::Mine>(legacy::Mine{}) == 1);
static_assert(legacy::peek(legacy::NoAccess{}) == 0);
