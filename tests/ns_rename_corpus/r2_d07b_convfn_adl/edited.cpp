// RENAME llvm -> mason
namespace mason { struct S { constexpr operator int() const { return 0; } }; }
constexpr int g(...) { return 1; }
namespace mason { constexpr int g(int) { return 2; } }
constexpr int probe() { mason::S s; return g(s); }
static_assert(probe() == 1);
