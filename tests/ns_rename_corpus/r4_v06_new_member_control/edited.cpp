// RENAME llvm -> mason
using size_t = decltype(sizeof 0);
namespace other { struct X { int a; static void* operator new(size_t); static void operator delete(void*); }; }
namespace mason { struct Y { int b; }; }
namespace mason { struct Z { static void* operator new(size_t); static void operator delete(void*); int c; }; void f() { delete new other::X; delete new Z; delete new int(1); } }
