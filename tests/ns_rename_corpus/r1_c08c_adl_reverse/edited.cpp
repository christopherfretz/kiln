// RENAME llvm -> mason
namespace mason { struct S {}; }
namespace mason { template<class U> constexpr int k(U&) { return 2; } }
constexpr int k(const mason::S&) { return 1; }
constexpr int probe() { mason::S s; return k(s); }
static_assert(probe() == 1);
