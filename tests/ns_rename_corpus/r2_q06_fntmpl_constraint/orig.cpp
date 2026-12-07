// RENAME llvm -> mason
namespace mason { template<class T> requires (sizeof(T) > 1) constexpr int h(T) { return 1; } }
namespace llvm { template<class T> constexpr int h(T) { return 2; } }
