// [meta.reflection.member.queries]/5, [dcl.type.elab]/3: a class first
// declared by an elaborated-type-specifier in a class body is a member of
// the enclosing namespace, not of the class: members_of the class does not
// yield it, members_of the namespace does, at its point of declaration
// (WP-5596).
//@ args: -freflection -I tests/support
//@ skip(clang): clang does not implement P2996 reflection
//@ expect: compile-ok
//@ strict-diags
//@ oracle: gcc
#ifdef __KILN__
#include "kiln_meta_queries.h"
#else
#include <meta>
#endif
using namespace std::meta;

constexpr auto cx = access_context::unchecked();

consteval int types(info c) {
  int k = 0;
  for (info m : members_of(c, cx))
    if (is_type(m)) ++k;
  return k;
}

struct N { int a; struct Y *p; };
static_assert(types(^^N) == 0);

namespace n {
struct M {
  struct Z *q;
  void f(struct W * = (struct W *)(struct D *)0);
  struct I { struct J *j; };
};
int last;
}
static_assert(types(^^n::M) == 1);
static_assert(types(^^n::M::I) == 0);
static_assert(members_of(^^n, cx).size() == 6);
static_assert(members_of(^^n, cx)[0] == ^^n::M);
static_assert(members_of(^^n, cx)[1] == ^^n::Z);
static_assert(members_of(^^n, cx)[2] == ^^n::W);
static_assert(members_of(^^n, cx)[3] == ^^n::J);
static_assert(members_of(^^n, cx)[4] == ^^n::D);
static_assert(members_of(^^n, cx)[5] == ^^n::last);
