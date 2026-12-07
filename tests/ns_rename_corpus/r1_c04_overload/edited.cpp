// RENAME llvm -> mason
namespace mason { constexpr int g(long) { return 1; } }
namespace mason { constexpr int g(int) { return 2; } constexpr int inner2 = g(0L); }
constexpr int outer = mason::g(0);
using mason::g;
constexpr int viaUsing = g(0);
static_assert(outer == 1);
static_assert(viaUsing == 1);
static_assert(mason::inner2 == 2);
