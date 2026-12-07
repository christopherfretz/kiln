// RENAME llvm -> mason
namespace mason { extern const int q; }
namespace llvm { inline int f() { extern int q; return q; } }
