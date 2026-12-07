// RENAME llvm -> mason
using size_t = decltype(sizeof 0);
namespace other { struct X { int a; static void* operator new(size_t); static void operator delete(void*); }; }
namespace mason { int m; }
namespace mason { void f() { delete new other::X; } }
