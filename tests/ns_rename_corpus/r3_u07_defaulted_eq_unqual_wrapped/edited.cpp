// RENAME llvm -> mason::llvm
namespace other { struct E { int v; constexpr operator int() const { return v; } }; }
namespace mason { constexpr bool operator==(other::E, other::E) { return false; } }
namespace mason::llvm { struct W { other::E m; constexpr bool operator==(const W&) const = default; }; }
static_assert(mason::llvm::W{{1}}.operator==(mason::llvm::W{{1}}));
