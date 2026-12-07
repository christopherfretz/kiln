// RENAME llvm -> mason
namespace mason { alignas(8) extern int x; }
namespace llvm { alignas(16) int x; }
