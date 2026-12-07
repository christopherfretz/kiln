// RENAME llvm -> mason
namespace mason { extern const int q; }
namespace mason { inline int f() { extern int q; return q; } }
