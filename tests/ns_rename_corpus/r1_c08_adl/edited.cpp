// RENAME llvm -> mason
namespace mason { struct T {}; }
namespace mason { template<class U> constexpr int g(U&) { return 2; } }
constexpr int g(const mason::T&) { return 1; }
constexpr int probe() { mason::T x; return g(x); }
static_assert(probe() == 1);
