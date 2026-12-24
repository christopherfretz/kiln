// [dcl.link]/2, [basic.lookup.unqual]: only the class is declared in the block.
// The overloads are declared around it: beside the block, in another block, in
// one of the other language, in a nested block; the better one comes from a
// using-directive before or inside the block or from an unnamed namespace
// (WP-5997: lookup stopped at the block with the names of the namespace around
// it).
//@ expect: run
//@ std: c++20
namespace beside {
namespace M { inline int g(double) { return 2; } }
inline int g(int) { return 1; }
extern "C++" { struct S { int f(); }; }
using namespace M;
int S::f() { return g(1.5); }
}
namespace after {
namespace M { inline int g(double) { return 2; } }
extern "C++" { struct S { int f(); }; }
inline int g(int) { return 1; }
using namespace M;
int S::f() { return g(1.5); }
}
namespace other_block {
namespace M { inline int g(double) { return 2; } }
extern "C++" { struct S { int f(); }; }
extern "C++" { inline int g(int) { return 1; } }
using namespace M;
int S::f() { return g(1.5); }
}
namespace other_language {
namespace M { inline int g_c(double) { return 2; } }
extern "C++" { struct S { int f(); }; }
extern "C" { inline int g_c(int) { return 1; } }
using namespace M;
int S::f() { return g_c(1.5); }
}
namespace nested_block {
namespace M { inline int g(double) { return 2; } }
extern "C++" { struct S { int f(); }; extern "C++" { inline int g(int) { return 1; } } }
using namespace M;
int S::f() { return g(1.5); }
}
namespace directive_in_block {
namespace M { inline int g(double) { return 2; } }
extern "C++" { struct S { int f(); }; using namespace M; }
inline int g(int) { return 1; }
int S::f() { return g(1.5); }
}
namespace directive_before {
namespace M { inline int g(double) { return 2; } }
using namespace M;
extern "C++" { struct S { int f(); }; }
inline int g(int) { return 1; }
int S::f() { return g(1.5); }
}
namespace unnamed {
extern "C++" { struct S { int f(); }; }
inline int g(int) { return 1; }
namespace { inline int g(double) { return 2; } }
int S::f() { return g(1.5); }
}
namespace declared_before {
struct S;
extern "C++" { struct S { int f(); }; }
inline int g(int) { return 1; }
namespace { inline int g(double) { return 2; } }
int S::f() { return g(1.5); }
}
namespace defined_in_block {
extern "C++" { struct S { int f(); }; }
inline int g(int) { return 1; }
namespace { inline int g(double) { return 2; } }
extern "C++" { int S::f() { return g(1.5); } }
}
// Right before WP-5997: the declarations are all the namespace's own.
namespace control {
extern "C++" { struct S { int f(); int h(); int k(); }; struct Later; inline int g(int) { return 1; } }
inline int g(double) { return 2; }
inline namespace V { inline int h(double) { return 2; } }
inline int h(int) { return 1; }
namespace M { inline int k(double) { return 2; } }
inline int k(int) { return 1; }
using M::k;
struct Later { int f(); };
int S::f() { return g(1.5); }
int S::h() { return control::h(1.5); }
int S::k() { return control::k(1.5); }
int Later::f() { return g(1.5); }
}

int main() {
  int n = 0;
  int r[] = {beside::S().f(), after::S().f(), other_block::S().f(), other_language::S().f(),
             nested_block::S().f(), directive_in_block::S().f(), directive_before::S().f(),
             unnamed::S().f(), declared_before::S().f(), defined_in_block::S().f(),
             control::S().f(), control::S().h(), control::S().k(), control::Later().f()};
  for (int x : r) {
    ++n;
    if (x != 2) return n;
  }
  return 0;
}
