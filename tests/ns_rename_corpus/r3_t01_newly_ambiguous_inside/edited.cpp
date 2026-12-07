// RENAME llvm -> mason
namespace mason { constexpr int f(long) { return 1; } }
namespace mason { constexpr int f(unsigned) { return 2; } constexpr int g() { return f(1); } }
static_assert(mason::g() == 2);
