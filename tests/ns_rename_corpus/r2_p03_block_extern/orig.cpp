// RENAME llvm -> mason
namespace mason { double q; }
namespace llvm { inline int f() { extern int q; return q; } }
