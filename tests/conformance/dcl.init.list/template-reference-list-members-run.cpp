// [dcl.init.list]/3.9-10: a reference initialized from `{{q}}` binds to a temporary, since
// a list is no element of a related type. Inside a template the pattern keeps `{q}` for it,
// and instantiation must put the braces back wherever a reference is initialized: a
// variable (WP-6441), a member, base or array element of an aggregate and a `return`
// (WP-6583). kiln bound the reference to `q`. Same type and similar type (CWG2352).
//@ expect: run
//@ std: c++20
//@ args: -w
//@ stdout: 1111111111111111
//@ stdout: 1111111111111111
//@ stdout: 1111111111111111
//@ stdout: 1111111111111111
extern "C" int printf(const char *, ...);
int k;
int apart(const void *a, const void *b) { return a != b; }

#define TYPES                                                                                    \
  Elem global = first;                                                                           \
  struct Agg { Ref r; };                                                                         \
  struct Two { Ref r; int n; };                                                                  \
  struct Outer { Agg a; int n; };                                                                \
  struct Derived : Agg {};                                                                       \
  struct Array { Const (&r)[1]; };                                                               \
  struct Rvalue { Const &&r; };                                                                  \
  template <class> struct Default_t { Ref r = {{global}}; };                                     \
  struct Default_p { Ref r = {{global}}; };                                                      \
  template <class> Ref back_t(Elem &q) { return {{q}}; }                                         \
  Ref back_p(Elem &q) { return {{q}}; }                                                          \
  template <class> Agg back_member_t(Elem &q) { return {{{q}}}; }                                \
  Agg back_member_p(Elem &q) { return {{{q}}}; }

namespace similar {
using Elem = int *;
using Const = const int *const;
using Ref = Const &;
const Elem first = nullptr, later = &k;
TYPES
namespace in_template {
#define FN(f) template <class> int f()
#define HEAD(f) f##_t<int>
#include "Inputs/template-reference-list-members.h"
}
namespace outside {
#undef FN
#undef HEAD
#define FN(f) int f()
#define HEAD(f) f##_p
#include "Inputs/template-reference-list-members.h"
}
}

namespace same {
using Elem = int;
using Const = const int;
using Ref = Const &;
const Elem first = 1, later = 2;
TYPES
namespace outside {
#include "Inputs/template-reference-list-members.h"
}
namespace in_template {
#undef FN
#undef HEAD
#define FN(f) template <class> int f()
#define HEAD(f) f##_t<int>
#include "Inputs/template-reference-list-members.h"
}
}

#define PRINT(A)                                                                                 \
  printf("%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d\n", variable A(), member A(), member_copy A(),         \
         member_of_two A(), nested A(), base A(), array_member A(), array_of A(),                \
         rvalue_member A(), temporary A(), new_member A(), returned A(), returned_member A(),    \
         default_member A(), designated A(), one_level A())
int main() {
  { using namespace similar::in_template; PRINT(<int>); }
  { using namespace similar::outside; PRINT(); }
  { using namespace same::in_template; PRINT(<int>); }
  { using namespace same::outside; PRINT(); }
}
