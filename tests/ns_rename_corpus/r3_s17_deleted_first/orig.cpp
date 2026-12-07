// RENAME llvm -> mason
namespace mason { void f(int) = delete; }
namespace llvm { void f(int); }
