// RENAME llvm -> mason::llvm
inline namespace mason { int a; }
namespace mason::llvm { int b; }
namespace mason { int c; }
inline namespace mason { int d; }
