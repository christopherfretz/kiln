// RENAME llvm -> mason
namespace mason { constexpr int x = 2; }
constexpr int x = 1;
namespace llvm { constexpr int f() { int x = 3; return x; } constexpr int g() { return x; } }
static_assert(llvm::g() == 1 && llvm::f() == 3);
