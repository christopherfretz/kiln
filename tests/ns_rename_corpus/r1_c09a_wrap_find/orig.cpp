// RENAME llvm -> mason::llvm
constexpr int w = 1;
namespace mason { constexpr int w = 2; }
namespace llvm { constexpr int useW = w; }
static_assert(llvm::useW == 1);
