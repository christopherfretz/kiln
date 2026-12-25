// [dcl.link]/5, [basic.lookup.unqual]: out-of-line-lookup-reopened-namespace-run.cpp
// with the block that first opens `N` in an imported header unit (WP-5997).
//@ expect: run
//@ std: c++20
//@ header-unit: "Inputs/linkage-block-namespace.h"
import "Inputs/linkage-block-namespace.h";
namespace util { inline int g(double) { return 2; } }
using namespace util;
namespace N {
struct Outside { int f(); };
int function();
extern int variable;
}
int S::f() { return g(1.5); }
int N::InBlock::f() { return g(1.5); }
int N::Outside::f() { return g(1.5); }
int N::function() { return g(1.5); }
int N::variable = g(1.5);
int main() {
  int n = 0;
  int r[] = {S().f(), N::InBlock().f(), N::Outside().f(), N::function(), N::variable};
  for (int x : r) {
    ++n;
    if (x != 2) return n;
  }
  return 0;
}
