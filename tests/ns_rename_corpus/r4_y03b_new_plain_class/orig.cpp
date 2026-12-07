// RENAME llvm -> mason
namespace mason { int m; }
namespace llvm { struct Z { int c; }; void f() { delete new Z; } }
