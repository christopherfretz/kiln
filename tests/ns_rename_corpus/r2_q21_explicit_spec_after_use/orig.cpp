// RENAME llvm -> mason
namespace mason { template<class T> constexpr int h(T) { return 1; } constexpr int use = h(0); }
namespace llvm { template<class T> int h(T); }
