// RENAME llvm -> mason
constexpr int operator""_k(unsigned long long) { return 1; }
namespace mason { constexpr int operator""_k(unsigned long long) { return 2; } }
namespace mason { constexpr int f() { return 5_k; } }
static_assert(mason::f() == 1);
