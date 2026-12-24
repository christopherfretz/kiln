// [basic.lookup.elab]/1: the names of tag-beside-type-name-moved.cpp before
// the move, and beside functions and variables of the same name, find the
// class.
//@ std: c++17
//@ expect: run
//@ exit: 0
namespace a { struct S { int v; }; }
namespace b { using namespace a; namespace { int S(int); } }
namespace c { extern int S; }
using namespace a;
using namespace c;
namespace legacy { namespace v1 { struct S { int v; }; } using namespace v1; }
namespace acme { namespace { typedef int S; } }
int which(a::S *) { return 1; }
int which(legacy::v1::S *) { return 1; }
int which(void *) { return 2; }
int main() {
  struct a::S *p1 = nullptr;
  struct b::S *p2 = nullptr;
  struct ::S *p3 = nullptr;
  struct S *p4 = nullptr;
  struct legacy::S *p5 = nullptr;
  int n = which(p1) + which(p2) + which(p3) + which(p4) + which(p5);
  return n == 5 ? 0 : n;
}
