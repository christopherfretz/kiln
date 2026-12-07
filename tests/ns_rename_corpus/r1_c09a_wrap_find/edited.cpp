// RENAME llvm -> mason::llvm
constexpr int w = 1;
namespace mason { constexpr int w = 2; }
namespace mason::llvm { constexpr int useW = w; }
static_assert(mason::llvm::useW == 1);
