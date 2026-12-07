// RENAME llvm -> mason
namespace mason { struct K { int k; }; }
namespace llvm { constexpr int K(int) { return 7; } }
mason::K obj{1};
constexpr int viaLlvm = llvm::K(0);
