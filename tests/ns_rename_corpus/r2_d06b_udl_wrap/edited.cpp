// RENAME llvm -> mason::llvm
constexpr int operator""_k(unsigned long long) { return 1; }
namespace mason { constexpr int operator""_k(unsigned long long) { return 2; } }
namespace mason::llvm { constexpr int f() { return 5_k; } }
static_assert(mason::llvm::f() == 1);
