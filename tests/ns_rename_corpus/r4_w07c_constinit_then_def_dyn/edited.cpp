// RENAME llvm -> mason
int f();
namespace mason { extern constinit int x; }
namespace mason { int x = f(); }
