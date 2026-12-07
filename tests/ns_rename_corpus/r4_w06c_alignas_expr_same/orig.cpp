// RENAME llvm -> mason
namespace mason { alignas(alignof(double)) extern int x; }
namespace llvm { alignas(alignof(double)) int x; }
