// RENAME llvm -> mason
constexpr int hh = 1;
namespace mason { constexpr int hh = 2; }
namespace llvm { struct X { static constexpr int get() { return hh; } }; }
static_assert(llvm::X::get() == 1);
