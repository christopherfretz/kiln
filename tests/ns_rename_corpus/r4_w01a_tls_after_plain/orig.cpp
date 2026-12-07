// RENAME llvm -> mason
namespace mason { extern int x; }
namespace llvm { thread_local int x = 0; }
