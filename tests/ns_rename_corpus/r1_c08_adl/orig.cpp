// RENAME llvm -> mason
namespace llvm { struct T {}; }
namespace mason { template<class U> constexpr int g(U&) { return 2; } }
constexpr int g(const llvm::T&) { return 1; }
constexpr int probe() { llvm::T x; return g(x); }
static_assert(probe() == 1);
