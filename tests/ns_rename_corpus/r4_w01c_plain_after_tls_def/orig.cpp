// RENAME llvm -> mason
namespace mason { thread_local int x = 0; }
namespace llvm { extern int x; }
