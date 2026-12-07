// RENAME llvm -> mason
using size_t = decltype(sizeof 0);
namespace mason { int m; }
namespace mason { struct Z { static void* operator new(size_t); static void operator delete(void*); int c; }; void f() { delete new Z; } }
