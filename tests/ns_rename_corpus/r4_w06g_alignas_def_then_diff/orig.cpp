// RENAME llvm -> mason
namespace mason { alignas(16) int x; }
namespace llvm { alignas(32) extern int x; }
