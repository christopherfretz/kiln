// RENAME llvm -> mason::llvm
constexpr int foo(int) { return 1; }
namespace mason { struct foo { constexpr foo(int) {} constexpr operator int() const { return 5; } }; }
namespace mason::llvm { constexpr int r = foo(0); }
static_assert(mason::llvm::r == 1);
