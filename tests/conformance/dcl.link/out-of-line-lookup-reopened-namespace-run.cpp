// [dcl.link]/5, [namespace.def]/3, [basic.lookup.unqual]: a namespace first
// opened inside a linkage specification and opened again outside it. A
// definition outside the namespace of a member of either part looks past the
// block (WP-5997: the block was searched first, also for a class or function
// declared only outside it). A definition inside the namespace, a namespace
// first opened outside the block, and overloads that are the namespace's own
// members are the controls.
//@ expect: run
//@ std: c++20
namespace First {}
extern "C++" {
namespace N {
struct InBlock { int f(); int inside(); };
inline int own(int) { return 1; }
}
namespace First { struct InBlock { int f(); }; }
inline int g(int) { return 1; }
}
namespace util { inline int g(double) { return 2; } }
using namespace util;
namespace N {
struct Outside { int f(); };
int function();
extern int variable;
inline int own(double) { return 2; }
int InBlock::inside() { return ::g(1) + own(1); }
}
int N::InBlock::f() { return g(1.5); }
int N::Outside::f() { return g(1.5); }
int N::function() { return ::g(1) == 1 ? g(1.5) + own(1.5) - 2 : 0; }
int N::variable = g(1.5);
int First::InBlock::f() { return g(1.5); }

int main() {
  int n = 0;
  int r[] = {N::InBlock().f(), N::Outside().f(), N::function(), N::variable,
             N::InBlock().inside(), First::InBlock().f()};
  for (int x : r) {
    ++n;
    if (x != 2) return n;
  }
  return 0;
}
