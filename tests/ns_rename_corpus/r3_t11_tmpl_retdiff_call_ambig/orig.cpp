// RENAME llvm -> mason
namespace mason { template<class T> constexpr int h(T) { return 1; } }
namespace llvm { template<class T> constexpr long h(T) { return 2; } }
static_assert(mason::h(1) == 1);
