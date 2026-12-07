// RENAME llvm -> mason::llvm
namespace other { struct E { int v; constexpr operator int() const { return v; } }; }
namespace mason { constexpr bool operator==(other::E, other::E) { return false; } }
namespace llvm { struct W { other::E m; constexpr bool operator==(const W&) const = default; }; }
static_assert(llvm::W{{1}}.operator==(llvm::W{{1}}));
