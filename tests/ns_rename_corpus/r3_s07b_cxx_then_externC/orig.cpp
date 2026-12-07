// RENAME llvm -> mason
namespace mason { void f(int); }
namespace llvm { extern "C" void f(int); }
