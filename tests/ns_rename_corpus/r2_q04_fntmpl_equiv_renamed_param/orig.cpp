// RENAME llvm -> mason
namespace mason { template<class T> constexpr int h(T) { return 1; } }
namespace llvm { template<class U> constexpr int h(U) { return 2; } }
