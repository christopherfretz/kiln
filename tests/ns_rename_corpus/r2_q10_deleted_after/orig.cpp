// RENAME llvm -> mason
namespace mason { void f(); }
namespace llvm { void f() = delete; }
