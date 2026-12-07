// RENAME llvm -> mason
namespace llvm { struct T { int v; }; }
namespace mason { template<class U> constexpr int operator+(U&, U&) { return 2; } }
constexpr int operator+(const llvm::T&, const llvm::T&) { return 1; }
constexpr int probe() { llvm::T x{0}, y{0}; return x + y; }
static_assert(probe() == 1);
