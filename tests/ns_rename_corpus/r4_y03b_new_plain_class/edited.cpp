// RENAME llvm -> mason
namespace mason { int m; }
namespace mason { struct Z { int c; }; void f() { delete new Z; } }
