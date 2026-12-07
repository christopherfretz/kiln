// RENAME llvm -> mason
constexpr int ff(long) { return 1; }
namespace mason {}
namespace mason { constexpr int ff(int) { return 2; } }
using namespace mason;
constexpr int rx = ff(0);
static_assert(rx == 1);
