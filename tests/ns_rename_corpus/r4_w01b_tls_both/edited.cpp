// RENAME llvm -> mason
namespace mason { extern thread_local int x; }
namespace mason { thread_local int x = 0; }
