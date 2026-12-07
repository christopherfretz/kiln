// RENAME llvm -> mason
namespace mason { constexpr int f(long) { return 1; } }
namespace mason { constexpr int f(int) { return 2; } }
static_assert(mason::f(1) == 1);
