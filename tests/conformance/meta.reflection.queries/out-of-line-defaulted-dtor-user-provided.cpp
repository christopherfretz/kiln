// [meta.reflection.queries], [dcl.fct.def.default]/5: an out-of-line defaulted
// destructor of a class template remains user-provided before and after its
// definition is instantiated (WP-4977).
//@ expect: compile-ok
//@ args: -freflection -I tests/support
//@ skip(clang): clang does not implement P2996 reflection
//@ strict-diags
#include "kiln_meta_queries.h"
using namespace std::meta;

template <class T> struct D {
  int x;
  constexpr ~D();
};
template <class T> constexpr D<T>::~D() = default;

consteval info dtor_of() {
  for (auto m : members_of(^^D<int>, access_context::unchecked())) {
    if (is_destructor(m)) {
      return m;
    }
  }
  return info{};
}

static_assert(is_user_provided(dtor_of()));
constexpr int f() {
  D<int> d{1};
  return d.x;
}
static_assert(f() == 1);
static_assert(is_user_provided(dtor_of()));
