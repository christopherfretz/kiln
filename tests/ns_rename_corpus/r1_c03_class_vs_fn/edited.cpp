// RENAME llvm -> mason
namespace mason { struct K { int k; }; }
namespace mason { constexpr int K(int) { return 7; } }
mason::K obj{1};
constexpr int viaLlvm = mason::K(0);
