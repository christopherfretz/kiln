// RENAME llvm -> mason
namespace mason { extern "C" int x; }
namespace llvm { extern "C" { int x = 1; } }
