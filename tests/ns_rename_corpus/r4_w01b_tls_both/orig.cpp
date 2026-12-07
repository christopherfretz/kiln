// RENAME llvm -> mason
namespace mason { extern thread_local int x; }
namespace llvm { thread_local int x = 0; }
