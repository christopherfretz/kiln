// Transitive and deduplicated `using namespace` directive chains fail closed
// (`routes=incomplete`, `ROUTES_COMPLETE` clear), while single-hop direct
// using-directives stay complete (spec/ast.md §18.16.4, WP-3885).
//@ std: c++20
//@ written-refs: udir-chains.refs
namespace C {
int f(int);
} // namespace C
namespace A {
using namespace C;
} // namespace A
namespace B {
using namespace C;
} // namespace B

int t3() {
  using namespace A;
  return f(3);
}

namespace D {
using namespace A;
int g() { return f(3); }
} // namespace D

int two_roots() {
  using namespace A;
  using namespace B;
  return f(3);
}

int direct_plus_trans() {
  using namespace C;
  using namespace A;
  return f(3);
}

int direct_block() {
  using namespace C;
  return f(3);
}

namespace DirectNs {
using namespace C;
int h() { return f(3); }
} // namespace DirectNs
