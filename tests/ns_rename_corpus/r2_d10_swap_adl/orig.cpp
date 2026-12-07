// RENAME llvm -> mason
namespace stdx { template<class T> constexpr int swap(T&, T&) { return 1; } }
namespace mason { struct S {}; }
namespace llvm { constexpr int swap(mason::S&, mason::S&) { return 2; } }
constexpr int probe() { mason::S a, b; using stdx::swap; return swap(a, b); }
static_assert(probe() == 1);
