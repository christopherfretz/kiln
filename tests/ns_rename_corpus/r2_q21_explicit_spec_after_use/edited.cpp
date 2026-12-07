// RENAME llvm -> mason
namespace mason { template<class T> constexpr int h(T) { return 1; } constexpr int use = h(0); }
namespace mason { template<class T> int h(T); }
