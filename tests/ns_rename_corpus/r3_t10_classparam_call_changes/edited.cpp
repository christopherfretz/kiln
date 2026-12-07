// RENAME llvm -> mason
namespace mason { struct R {}; constexpr int f(const R&) { return 1; } }
namespace mason { constexpr int f(mason::R&) { return 2; } }
constexpr int probe() { mason::R r; return mason::f(r); }
static_assert(probe() == 1);
