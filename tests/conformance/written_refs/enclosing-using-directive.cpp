// The written-reference table (spec/ast.md §18.3, WP-3901): a
// using-directive ([namespace.udir]/1) holds the names it writes, the
// nominated namespace and its qualifier's components, as a namespace
// alias holds its target: each `using-directive` and `nns` entry of a
// directive has `enclosing` = the directive's own declaration (printed
// `using-directive@<line>:<col>` of its `using`), at namespace scope, at
// block scope and when a macro writes the directive. The names a later
// lookup finds through the directive are held by their own declarations
// and point at the directive through `udir=` (§18.7.5).
//@ written-refs: enclosing-using-directive.refs
namespace legacy {
namespace inner {
struct I {};
} // namespace inner
namespace al = inner;
#define M(n)                                                                   \
  using namespace al;                                                          \
  struct n {};
M(A)
} // namespace legacy

namespace outer {
namespace deep {
int value;
}
} // namespace outer

using namespace outer::deep;
using namespace ::legacy;

int read() {
  using namespace outer;
  return value + deep::value;
}

#define USE_DEEP using namespace outer::deep
void block() {
  USE_DEEP;
  I i;
  (void)i;
}
