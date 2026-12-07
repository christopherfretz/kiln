// RENAME llvm -> mason
constexpr int hz(long) { return 1; }
namespace mason { constexpr int hz(int) { return 2; } }
namespace llvm { template<class T> constexpr int tf(T) { return hz(0); } }
static_assert(llvm::tf(0) == 1);
