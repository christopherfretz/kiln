// RENAME llvm -> mason
namespace mason { constexpr int ft(int) { return 1; } }
namespace mason { template<class T = int> constexpr int ft(int) { return 2; } }
constexpr int r = mason::ft(0);
static_assert(r == 1);
