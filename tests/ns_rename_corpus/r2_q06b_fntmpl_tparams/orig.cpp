// RENAME llvm -> mason
namespace mason { template<class T> constexpr int h(T) { return 1; } }
namespace llvm { template<class T, class U = int> constexpr int h(T) { return 2; } }
