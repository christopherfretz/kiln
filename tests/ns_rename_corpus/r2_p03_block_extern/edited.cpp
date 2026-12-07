// RENAME llvm -> mason
namespace mason { double q; }
namespace mason { inline int f() { extern int q; return q; } }
