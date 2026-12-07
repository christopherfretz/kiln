// RENAME llvm -> mason
namespace mason { struct S {}; }
namespace mason { constexpr int k(mason::S&) { return 2; } }
constexpr int k(const mason::S&) { return 1; }
constexpr int probe() { mason::S s; return k(s); }
static_assert(probe() == 1);
